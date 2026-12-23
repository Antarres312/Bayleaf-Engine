//! Editor tests driven through the accessibility tree, the way assistive technology sees it.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::Editor;

mod keyframes;
mod merge;
mod rebuild;

fn harness() -> Harness<'static, Editor> {
    // The size of a typical editor window, so panels have their real widths.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.run();
    harness
}

fn create_named(harness: &mut Harness<'static, Editor>, name: &str) {
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": name }), None);
    harness.run();
}

fn add_empty_object(harness: &mut Harness<'static, Editor>) {
    harness.get_by_label("Add Object").click();
    harness.run();
    harness.get_by_label("Empty Object").click();
    harness.run();
}

#[test]
fn add_menu_creates_a_selected_object_at_the_root() {
    let mut harness = harness();
    add_empty_object(&mut harness);
    add_empty_object(&mut harness);
    let editor = harness.state();
    assert_eq!(editor.session.scene().children(None).len(), 2, "both objects are roots, whatever was selected");
    assert_eq!(editor.selected, editor.session.scene().children(None).last().copied());
}

#[test]
fn keyboard_moves_nest_and_unnest_without_dragging_and_undo_restores() {
    let mut harness = harness();
    create_named(&mut harness, "First");
    create_named(&mut harness, "Second");
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowRight);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 1, "Alt+Right makes it a child of the previous object");
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 2, "Alt+Left moves it out again");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 1);
}

#[test]
fn dragging_a_row_onto_another_makes_it_a_child() {
    let mut harness = harness();
    create_named(&mut harness, "Parent");
    create_named(&mut harness, "Mover");
    let from = harness.get_by_label("Mover").rect().center();
    let to = harness.get_by_label("Parent").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    let scene = harness.state().session.scene();
    let roots = scene.children(None);
    assert_eq!(roots.len(), 1, "the dragged object left the root");
    assert_eq!(scene.children(roots.first().copied()).len(), 1);
}

/// Drags the hierarchy row `from` onto the middle of the row `to`.
fn drag_row(harness: &mut Harness<'static, Editor>, from: &str, to: &str) {
    let from = harness.get_by_label(from).rect().center();
    let to = harness.get_by_label(to).rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
}

#[test]
fn dragging_a_selected_row_moves_the_whole_selection_in_its_order_as_one_step() {
    let mut harness = harness();
    for name in ["Parent", "A", "B", "C"] {
        create_named(&mut harness, name);
    }
    let id = |harness: &Harness<'static, Editor>, name: &str| {
        let scene = harness.state().session.scene();
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some(name)).unwrap()
    };
    let (parent, a, b, c) = (id(&harness, "Parent"), id(&harness, "A"), id(&harness, "B"), id(&harness, "C"));
    harness.state_mut().select_only(Some(c));
    harness.state_mut().toggle_selected(a);
    harness.run();
    drag_row(&mut harness, "C", "Parent");
    let scene = harness.state().session.scene();
    assert_eq!(scene.children(Some(parent)), [a, c], "both selected objects went in, in the hierarchy's order");
    assert_eq!(scene.children(None), [parent, b], "the one not selected stayed");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None), [parent, a, b, c], "one undo step puts both back");

    // A row that is not selected moves on its own.
    drag_row(&mut harness, "B", "Parent");
    let scene = harness.state().session.scene();
    assert_eq!(scene.children(Some(parent)), [b]);
    assert_eq!(scene.children(None), [parent, a, c]);
}

#[test]
fn delete_key_removes_the_selected_object() {
    let mut harness = harness();
    add_empty_object(&mut harness);
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(harness.state().session.scene().object_count(), 0);
}

#[test]
fn inspector_shows_the_components_of_the_selection() {
    let mut harness = harness();
    add_empty_object(&mut harness);
    for label in ["Name", "Transform", "Add Component"] {
        assert!(harness.query_all_by_label(label).next().is_some(), "inspector has no {label:?}");
    }
}

#[test]
fn right_clicking_a_row_offers_moves_and_delete() {
    let mut harness = harness();
    create_named(&mut harness, "Target");
    harness.get_by_label("Target").click_secondary();
    harness.run();
    for label in ["Move Up", "Move Down", "Make Child of Previous", "Move Out of Parent", "Delete"] {
        assert!(harness.query_all_by_label(label).next().is_some(), "context menu has no {label:?}");
    }
    harness.get_by_label("Delete").click();
    harness.run();
    assert_eq!(harness.state().session.scene().object_count(), 0);
}

fn right_click_at(harness: &mut Harness<'static, Editor>, pos: egui::Pos2) {
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    harness.run();
}

#[test]
fn right_clicking_the_empty_hierarchy_adds_a_top_object_named_in_place_and_one_undo_removes_it() {
    let mut harness = harness();
    create_named(&mut harness, "Parent");
    let parent = harness.state().selected;
    let below = harness.get_by_label("Parent").rect().center() + egui::vec2(0.0, 120.0);
    right_click_at(&mut harness, below);
    let steps = harness.state().session.history().len();
    harness.get_by_label("Cube").click();
    harness.run();
    let editor = harness.state();
    let scene = editor.session.scene();
    assert_eq!(scene.children(None).len(), 2, "the new object is at the top, not inside the selected one");
    assert_ne!(editor.selected, parent, "the new object is selected");
    assert_eq!(editor.selected, scene.children(None).last().copied());
    assert_eq!(editor.session.history().len(), steps + 1, "one undo step");
    assert!(harness.get_by_label("Object name").is_focused(), "its name field takes focus");
    // Escape keeps the ready-made name and leaves the field, so the undo shortcut works again.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(harness.state().session.scene().object_count(), 1, "one undo removes it");
}

#[test]
fn a_ready_made_sphere_names_the_project_s_shape_file_and_says_when_the_engine_s_own_stands_in() {
    let mut harness = harness();
    create_named(&mut harness, "Parent");
    let below = harness.get_by_label("Parent").rect().center() + egui::vec2(0.0, 120.0);
    right_click_at(&mut harness, below);
    harness.get_by_label("Sphere").click();
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    let editor = harness.state();
    let id = editor.selected.unwrap();
    let mesh = editor.session.scene().component(id, "mesh").unwrap();
    assert_eq!(mesh["model"], "shapes/Sphere.glb", "the sphere is the project's model file: {mesh}");
    assert!(mesh.get("shape").is_none(), "a mesh has only its model: {mesh}");
    // Without a project there is no such file: the Inspector says the engine's own sphere shows.
    assert!(harness.query_all_by_label_contains("shapes/Sphere.glb is not there: the engine's own Sphere is shown").next().is_some());
}

#[test]
fn an_objects_add_menu_makes_a_child_of_it_and_names_it_in_place() {
    let mut harness = harness();
    create_named(&mut harness, "Parent");
    harness.get_by_label("Parent").click_secondary();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("Empty Object").click();
    harness.run();
    assert!(harness.query_by_label("Move Up").is_none(), "the menu closes");
    let field = harness.get_by_label("Object name");
    assert!(field.is_focused(), "the name field takes focus");
    field.type_text("Lid");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let editor = harness.state();
    let scene = editor.session.scene();
    let parent = scene.children(None)[0];
    let children = scene.children(Some(parent));
    assert_eq!(children.len(), 1, "the new object is a child of the clicked one");
    assert_eq!(editor.selected, Some(children[0]));
    assert_eq!(scene.name(children[0]), Some("Lid"));
}

#[test]
fn shift_f10_and_the_menu_key_open_the_hierarchy_menus_by_keyboard() {
    let mut harness = harness();
    create_named(&mut harness, "Target");
    harness.get_by_label("Target").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    harness.run();
    assert!(harness.query_by_label("Move Up").is_some(), "Shift+F10 opens the focused row's menu");
    assert!(harness.get_by_label("Rename").is_focused(), "its first entry takes focus");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Move Up").is_none(), "Escape closes it");
    assert!(harness.get_by_label("Target").is_focused(), "and gives focus back to the row");

    // The scene's row stands for the top level: its menu adds a top object.
    harness.get_by_label_contains("Untitled").focus();
    harness.run();
    harness.key_press(egui::Key::Menu);
    harness.run();
    assert!(harness.get_by_label("Empty Object").is_focused(), "the menu key opens the Add menu with focus on its first entry");
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 2);
    assert!(harness.get_by_label("Object name").is_focused(), "the new object is named in place");
}

#[test]
fn clicking_a_row_selects_it_even_if_the_mouse_moves_a_little() {
    let mut harness = harness();
    create_named(&mut harness, "First");
    create_named(&mut harness, "Second");
    let first = harness.state().session.scene().children(None)[0];
    assert_ne!(harness.state().selected, Some(first));
    // A real click: press, a small hand movement, release.
    let at = harness.get_by_label("First").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    harness.hover_at(at + egui::vec2(2.0, 1.0));
    harness.run();
    harness.drop_at(at + egui::vec2(2.0, 1.0));
    harness.run();
    assert_eq!(harness.state().selected, Some(first));
    assert_eq!(harness.state().session.scene().children(None).len(), 2, "a click must not move anything");
}

#[test]
fn play_and_stop_buttons_run_play_mode_and_restore_the_scene() {
    let mut harness = harness();
    create_named(&mut harness, "Actor");
    let before = harness.state().session.scene().to_doc();
    harness.get_by_label("Play scene").click();
    // Play mode repaints every frame, so step instead of waiting for the UI to settle.
    harness.run_steps(3);
    assert!(harness.state().session.is_playing());
    assert!(harness.query_by_label("Stop playing").is_some(), "the toolbar offers Stop while playing");
    // Edits during play are thrown away on stop.
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Temporary" }), None);
    harness.run_steps(2);
    harness.get_by_label("Stop playing").click();
    harness.run();
    assert!(!harness.state().session.is_playing());
    assert_eq!(harness.state().session.scene().to_doc(), before);
    assert!(!harness.state().session.console().is_empty(), "start and stop are reported in the console");
}

#[test]
fn shortcuts_and_game_keys_work_while_a_non_text_widget_has_focus() {
    let mut harness = harness();
    create_named(&mut harness, "Actor");
    // Focus a button (keyboard navigation), not a text field.
    harness.get_by_label("Play scene").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    assert!(harness.state().session.is_playing(), "Ctrl+P starts play mode with a button focused");
    harness.key_down(egui::Key::D);
    harness.run_steps(2);
    assert!(harness.state().session.held_keys().contains("D"), "held keys reach the scripts");
}

fn name_of_first(harness: &Harness<'static, Editor>) -> String {
    let scene = harness.state().session.scene();
    scene.name(scene.children(None)[0]).unwrap_or_default().to_owned()
}

#[test]
fn rename_from_the_context_menu_edits_in_place_and_enter_keeps_the_new_name() {
    // Double-click opens the same field; kittest cannot simulate a double-click, so that path was
    // checked by hand in the editor.
    let mut harness = harness();
    create_named(&mut harness, "Old");
    harness.get_by_label("Old").click_secondary();
    harness.run();
    harness.query_all_by_label_contains("Rename").next().unwrap().click();
    harness.run();
    let field = harness.get_by_label("Object name");
    assert!(field.is_focused(), "the name field takes focus");
    // The whole name is selected, so typing replaces it.
    field.type_text("Hero");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(name_of_first(&harness), "Hero");
    assert!(harness.query_by_label("Object name").is_none(), "the field closes after Enter");
}

#[test]
fn f2_renames_the_selection_and_escape_keeps_the_old_name() {
    let mut harness = harness();
    create_named(&mut harness, "Keep");
    harness.key_press(egui::Key::F2);
    harness.run();
    harness.get_by_label("Object name").type_text("Discarded");
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(name_of_first(&harness), "Keep");
    harness.key_press(egui::Key::F2);
    harness.run();
    harness.get_by_label("Object name").type_text("Renamed");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(name_of_first(&harness), "Renamed");
}

#[test]
fn ctrl_and_mouse_wheel_over_the_files_resize_the_icons() {
    let mut harness = harness();
    let before = harness.state().project.icon();
    // A point in the file area: below the Project panel's toolbar, left of its search field.
    let search = harness.get_by_label("Search project files").rect();
    let over_files = egui::pos2(search.left() - 200.0, search.bottom() + 40.0);
    harness.hover_at(over_files);
    harness.run();
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::COMMAND,
    });
    harness.run_steps(20);
    assert!(harness.state().project.icon() > before, "Ctrl + wheel up makes the icons bigger");
}

#[test]
fn each_script_is_its_own_card_named_after_its_module() {
    let mut harness = harness();
    let params = json!({ "name": "Actor", "components": { "scripts": [{ "module": "scripts/missing_thing.wasm" }, { "module": "other.wasm" }] } });
    harness.state_mut().dispatch("scene.object.create", &params, None);
    harness.run();
    assert!(harness.query_by_label("Missing Thing").is_some(), "the card is titled after the module");
    assert!(harness.query_by_label("Other").is_some());
    assert!(harness.query_all_by_label_contains("Script file not found").next().is_some(), "a missing module says so");
    assert!(harness.query_by_label("Scripts").is_none(), "there is no wrapper card");
    // Removed from the card's menu.
    harness.get_by_label("More for Missing Thing").click();
    harness.run();
    harness.get_by_label("Remove").click();
    harness.run();
    let id = harness.state().selected.unwrap();
    let scripts = harness.state().session.scene().component(id, "scripts").unwrap();
    assert_eq!(scripts.as_array().map(Vec::len), Some(1));
    assert_eq!(scripts[0]["module"], "other.wasm");
}

#[test]
fn add_component_menu_lists_components_and_scripts_in_folders_by_their_menu_paths() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-add-menu-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    // A visual script that puts itself under Light.
    let editor = harness.state_mut();
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    editor.dispatch("graph.menu.set", &json!({ "path": "Light/Flicker" }), None).unwrap();
    editor.dispatch("graph.save", &json!({ "path": dir.join("scripts").join("flicker.bscript") }), None);
    editor.project.rescan_soon();
    create_named(&mut harness, "Actor");
    harness.run_steps(2);
    harness.get_by_label("Add Component").click();
    harness.run();
    for folder in ["Rendering", "Light", "Physics 3D", "Scripts"] {
        assert!(harness.query_by_label(folder).is_some(), "the menu has the folder {folder:?}");
    }
    assert!(harness.query_by_label("Point Light").is_none(), "components sit in their folders");
    harness.get_by_label("Light").click();
    harness.run();
    assert!(harness.query_by_label("Point Light").is_some(), "Light holds Point Light");
    assert!(harness.query_by_label("Flicker").is_some(), "and the script that names Light/Flicker");
    harness.get_by_label("Flicker").click();
    harness.run();
    let actor = harness.state().selected.unwrap();
    let scripts = harness.state().session.scene().component(actor, "scripts").unwrap();
    assert!(scripts.to_string().contains("flicker.bscript"), "choosing it adds the script: {scripts}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn add_component_finds_by_typing_and_lists_what_was_added_lately_first() {
    let mut harness = harness();
    create_named(&mut harness, "Lamp");
    let lamp = harness.state().selected.unwrap();
    harness.get_by_label("Add Component").click();
    harness.run();
    assert!(harness.get_by_label("Search components").is_focused(), "the search field takes focus as the menu opens");
    harness.get_by_label("Search components").type_text("point li");
    harness.run();
    assert!(harness.query_by_label("Point Light, in Light").is_some(), "the words find Point Light outside its folder, and say where it sits");
    assert!(harness.query_by_label_contains("Rigid Body").is_none() && harness.query_by_label("Rendering").is_none(), "and nothing else");
    assert!(harness.query_by_label_contains("result").is_some(), "screen readers hear how many");
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().session.scene().component(lamp, "pointLight").is_ok(), "Enter adds the best match");

    // Arrows move from the field into the results; typing goes back to the field.
    harness.get_by_label("Add Component").click();
    harness.run();
    assert!(harness.get_by_label("Search components").value().unwrap_or_default().is_empty(), "it opens empty again");
    harness.get_by_label("Search components").type_text("rigid");
    harness.run();
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    assert!(harness.query_all_by_label_contains("Rigid Body").next().is_some_and(|n| n.is_focused()), "the first result takes focus");
    harness.get_by_label("Search components").type_text("x");
    harness.run();
    assert!(harness.get_by_label("Search components").is_focused(), "typing goes into the field");
    assert!(harness.query_by_label("No components match").is_some(), "rigidx finds nothing, and says so");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Rendering").is_some(), "Escape clears the field: the folders are back");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Rendering").is_none(), "a second Escape closes the menu");

    // On another object, what was added lately comes first.
    create_named(&mut harness, "Torch");
    harness.run_steps(2);
    harness.get_by_label("Add Component").click();
    harness.run();
    assert!(harness.query_by_label("Recently added").is_some() && harness.query_by_label("Point Light, in Light").is_some(), "Point Light is offered at once");
}

#[test]
fn agent_commands_are_confined_and_the_users_own_commands_are_not() {
    let base = std::env::temp_dir().join(format!("bayleaf-ui-agent-{}", std::process::id()));
    let (inside, outside) = (base.join("inside"), base.join("outside"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let confinement = bayleaf_engine::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    let refused = editor.execute_automation("scene.saveAs", &json!({ "path": outside.join("a.bscene") }), &confinement).unwrap_err();
    assert!(refused.contains("outside"), "{refused}");
    assert!(editor.execute_automation("scene.saveAs", &json!({ "path": "agent.bscene" }), &confinement).is_ok(), "relative paths land in the root");
    assert!(inside.join("agent.bscene").exists());
    editor.dispatch("scene.saveAs", &json!({ "path": outside.join("mine.bscene") }), None);
    assert!(outside.join("mine.bscene").exists(), "the limit applies to the agent's request only");
    std::fs::remove_dir_all(&base).ok();
}

/// The Inspector shows the nodes selected in the Graph panel: one node's settings, edited through
/// commands; nodes of one kind set together in one undo step, with a setting they differ in said
/// to be mixed; nodes of several kinds not edited together; and Show in Graph selects them again.
#[test]
fn the_inspector_edits_the_settings_of_the_selected_graph_nodes_alone_or_together() {
    let mut harness = graph_harness("behaviour");
    let add = |harness: &mut Harness<'static, Editor>, kind: &str, x: i32| {
        harness.state_mut().dispatch("graph.node.add", &json!({ "kind": kind, "position": [x, 300] }), None).unwrap()["node"].as_u64().unwrap() as u32
    };
    let (a, b, wait) = (add(&mut harness, "sight", 40), add(&mut harness, "sight", 280), add(&mut harness, "wait", 520));
    harness.state_mut().dispatch("graph.node.set", &json!({ "node": b, "name": "what", "value": "Enemy" }), None).unwrap();
    harness.run();
    harness.get_by_label("Fit All").click();
    harness.run();
    let named = |harness: &Harness<'static, Editor>, node: u32| graph(harness).value(node, "what").cloned();

    // One node: its settings, from the kind's description, with the unit after a number.
    harness.get_by_label_contains(&format!("Sight node {a}")).click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Show in Graph").is_some(), "the Inspector shows the node");
    assert!(harness.query_all_by_label("units").next().is_some(), "Range is in units");
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Named").focus();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Named").type_text("Guard");
    harness.run();
    assert!(named(&harness, a).and_then(|v| v.as_str().map(str::to_owned)).is_some_and(|v| v.contains("Guard")), "{:?}", named(&harness, a));
    assert_eq!(named(&harness, b), Some(json!("Enemy")), "the other node is left as it was");
    let a_named = named(&harness, a);

    // Two of one kind: they differ in Named, and a change sets both in one undo step.
    harness.get_by_label_contains(&format!("Sight node {b}")).click_modifiers(egui::Modifiers::COMMAND);
    harness.run_steps(2);
    assert!(harness.query_by_label("Sight × 2").is_some(), "the heading says how many");
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Named: mixed values").focus();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Named: mixed values").type_text("Door");
    harness.run();
    assert_eq!((named(&harness, a), named(&harness, b)), (Some(json!("Door")), Some(json!("Door"))));
    harness.check_accessibility();
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!((named(&harness, a), named(&harness, b)), (a_named, Some(json!("Enemy"))), "one step undoes both");

    // Nodes of two kinds are not edited together.
    harness.get_by_label_contains(&format!("Wait node {wait}")).click_modifiers(egui::Modifiers::COMMAND);
    harness.run_steps(2);
    assert!(harness.query_by_label("Select nodes of one kind to edit their settings together.").is_some());
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::TextInput, "Named").is_none());

    // Show in Graph selects them in the Graph panel; selecting an object shows the object again.
    harness.get_by_label("Show in Graph").click();
    harness.run();
    assert_eq!(harness.state().graph_view.selected, [a, b, wait]);
    create_named(&mut harness, "Lamp");
    harness.run_steps(2);
    assert!(harness.query_by_label("Show in Graph").is_none(), "the object took the Inspector back");
    harness.check_accessibility();
}

#[test]
fn value_to_color_stops_are_added_moved_and_removed_from_the_keyboard_on_the_node_and_in_the_inspector() {
    let mut harness = graph_harness("material");
    let ramp = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "valueToColor", "position": [40, 300] }), None).unwrap()["node"]
        .as_u64()
        .unwrap() as u32;
    harness.run();
    harness.get_by_label("Fit All").click();
    harness.run();
    let stops = |harness: &Harness<'static, Editor>| bayleaf_render::material::stops_of(&graph(harness), ramp);
    assert!(harness.query_by_label_contains("Color stops: red 0.00, green 0.00, blue 0.00 at 0.00").is_some(), "the bar says its stops");

    // Add Stop puts one in the middle of the widest gap, in the colour there.
    harness.get_by_label("Add Stop").click();
    harness.run();
    let added = stops(&harness);
    assert_eq!(added.len(), 3);
    assert!((added[1].position - 0.5).abs() < 1e-6 && (added[1].color[0] - 0.5).abs() < 1e-3, "{added:?}");

    // A stop's marker takes the focus: the arrow keys move it, Delete removes it, each undoable.
    harness.get_by_label_contains("Stop 1,").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(stops(&harness)[0].position > 0.0, "{:?}", stops(&harness));
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(stops(&harness).len(), 2, "{:?}", stops(&harness));
    harness.check_accessibility();
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(stops(&harness).len(), 3, "undo brings the stop back");

    // Selected, the node's stops show in the Inspector too, with the chosen stop's row named.
    harness.get_by_label_contains(&format!("Value to Color node {ramp}")).click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Color Stops").is_some(), "the Inspector names the setting");
    assert!(harness.query_all_by_label_contains("Position of stop").count() >= 2, "on the node and in the Inspector");
    harness.check_accessibility();
}

fn graph_harness(domain: &str) -> Harness<'static, Editor> {
    let mut harness = harness();
    harness.state_mut().dispatch("graph.new", &json!({ "domain": domain }), None);
    harness.run();
    harness
}

fn graph(harness: &Harness<'static, Editor>) -> bayleaf_engine::graph::Graph {
    harness.state().session.graph().unwrap().graph.clone()
}

#[test]
fn the_graph_panel_starts_empty_and_makes_a_new_material() {
    let mut harness = harness();
    {
        let open = harness.state().session.graph().map_or(0, |g| g.id);
        harness.state_mut().show_panel(crate::Panel::Graph(open));
    }
    harness.run();
    harness.get_by_label("New Material").click();
    harness.run();
    assert_eq!(graph(&harness).domain, "material");
    assert!(harness.query_by_label_contains("Material Output node").is_some());
    assert!(harness.query_by_label_contains("this material compiles").is_some(), "the problem strip says it is ready");
}

#[test]
fn the_add_node_menu_searches_and_adds_and_undo_removes() {
    let mut harness = graph_harness("material");
    harness.get_by_label("Add Node").click();
    harness.run();
    harness.get_by_label("Search nodes").type_text("noi");
    harness.run();
    assert!(harness.query_by_label("Checker").is_none(), "the search filters the list");
    harness.get_by_label("Noise").click();
    harness.run();
    assert_eq!(graph(&harness).nodes.len(), 2);
    // Enter in the search takes the first match.
    harness.get_by_label("Add Node").click();
    harness.run();
    harness.get_by_label("Search nodes").type_text("check");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(graph(&harness).nodes.iter().any(|n| n.kind == "checker"));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(graph(&harness).nodes.len(), 1);
}

#[test]
fn a_renamed_node_is_found_by_its_former_label_which_is_not_shown() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Node").click();
    harness.run();
    harness.get_by_label("Search nodes").type_text("raycast");
    harness.run();
    assert!(harness.query_by_label("Raycast").is_none(), "the former label is not shown");
    harness.get_by_label("Cast Ray").click();
    harness.run();
    assert!(graph(&harness).nodes.iter().any(|n| n.kind == "raycast"));
}

#[test]
fn a_material_s_panel_declares_a_property_and_places_a_node_that_reads_it() {
    let mut harness = graph_harness("material");
    harness.get_by_label("Add Property").click();
    harness.run();
    harness.get_by_label("Color").click();
    harness.run();
    let declared = graph(&harness).properties.iter().map(|p| (p.name.clone(), p.ty)).collect::<Vec<_>>();
    assert_eq!(declared, vec![("tint".to_owned(), bayleaf_engine::graph::VariableType::Color)]);
    harness.get_by_label("Get property tint").click();
    harness.run();
    let placed = graph(&harness);
    let node = placed.nodes.iter().find(|n| n.kind == "property").expect("a Property node");
    assert_eq!(node.values.get("name"), Some(&json!("tint")));
    assert_eq!(bayleaf_engine::render::material::property_item(node), bayleaf_engine::graph::VariableType::Color, "it reads a colour");
    // Undo takes the node back out, then the property.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert!(graph(&harness).properties.is_empty(), "undone");
}

#[test]
fn pins_link_from_the_keyboard_and_the_link_is_announced_on_both_pins() {
    let mut harness = graph_harness("material");
    harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "color", "position": [0, 0] }), None);
    harness.run();
    harness.get_by_label_contains("Output Color (Color) of Color 2").click();
    harness.run();
    harness.get_by_label_contains("Input Base Color (Color) of Material Output 1").click();
    harness.run();
    assert_eq!(graph(&harness).links.len(), 1);
    assert!(harness.query_by_label_contains("Base Color (Color) of Material Output 1, linked from Color 2").is_some());
    // A number cannot feed a colour-only pin? It can (numbers widen), but a colour cannot feed a number.
    harness.get_by_label_contains("Output Color (Color) of Color 2").click();
    harness.run();
    harness.get_by_label_contains("Input Roughness (Number) of Material Output 1").click();
    harness.run();
    assert_eq!(graph(&harness).links.len(), 1, "the refused link is not made");
    assert!(harness.state().status.contains("Number"), "the status bar says why: {}", harness.state().status);
}

#[test]
fn arrow_keys_move_the_focused_node_and_delete_removes_it() {
    let mut harness = graph_harness("script");
    let before = graph(&harness).nodes[0].position;
    harness.get_by_label_contains("On Start node 1").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    let after = graph(&harness).nodes[0].position;
    assert!(after[0] > before[0] && after[1] == before[1], "{before:?} -> {after:?}");
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert!(graph(&harness).node(1).is_none());
}

#[test]
fn node_values_edit_through_commands_and_problems_name_their_node() {
    let mut harness = graph_harness("script");
    let editor = harness.state_mut();
    editor.dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 40] }), None);
    editor.dispatch("graph.node.add", &json!({ "kind": "position", "position": [0, 300] }), None);
    editor.dispatch("graph.link.add", &json!({ "from": { "node": 1, "pin": "then" }, "to": { "node": 3, "pin": "run" } }), None);
    editor.dispatch("graph.node.add", &json!({ "kind": "split", "position": [0, 300] }), None);
    harness.run();
    assert!(harness.query_by_label_contains("this visual script compiles").is_some());
    harness.get_by_label("Message of node 3").focus();
    harness.run();
    harness.get_by_label("Message of node 3").type_text(" there");
    harness.run();
    assert_eq!(graph(&harness).value(3, "message").and_then(|v| v.as_str()), Some("Hello there"));
    assert!(harness.state().session.history().len() <= 6, "typing merges into one undo step");
}

#[test]
fn buttons_at_the_end_of_inspector_rows_stay_inside_their_section() {
    let mut harness = harness();
    // The demo's visual script declares properties; overriding one shows Reset at the end of its row.
    let bob = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo/scripts/bob.bscript");
    let params = json!({ "name": "Bobber", "components": {
        "mesh": { "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "missing.bmaterial" },
        "scripts": [{ "module": bob.to_string_lossy().replace('\\', "/"), "properties": { "speed": 5.0 } }] } });
    harness.state_mut().dispatch("scene.object.create", &params, None);
    harness.run();
    // The card's menu button sits at the right end of its title row.
    let section_right = |harness: &Harness<'static, Editor>, title: &str| harness.get_by_label(&format!("More for {title}")).rect().right();
    let reset = harness.get_by_label("Reset Speed").rect();
    assert!(reset.right() <= section_right(&harness, "Bob") + 0.5, "Reset ends at {} past the section edge {}", reset.right(), section_right(&harness, "Bob"));
    let edit = harness.get_by_label("Edit material").rect();
    assert!(edit.right() <= section_right(&harness, "Mesh") + 0.5, "Edit ends at {} past the section edge", edit.right());
}

#[test]
fn copy_and_paste_go_through_the_clipboard_and_ctrl_d_duplicates() {
    let mut harness = harness();
    create_named(&mut harness, "Crate");
    harness.event(egui::Event::Copy);
    harness.run();
    let copied = harness.state().clipboard.clone().expect("the copy is on the clipboard");
    assert!(copied.contains("Crate"));
    harness.event(egui::Event::Paste(copied));
    harness.run();
    let editor = harness.state();
    assert_eq!(editor.session.scene().children(None).len(), 2);
    assert_ne!(editor.selected, editor.session.scene().children(None).first().copied(), "the pasted copy is selected");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    harness.run();
    let editor = harness.state();
    assert_eq!(editor.session.scene().children(None).len(), 3);
    // The pasted copy keeps its name; its duplicate gets the next free number.
    assert_eq!(editor.selected.and_then(|id| editor.session.scene().name(id)), Some("Crate 2"), "the duplicate is selected and numbered");
    // Text that is not copied objects is refused with a reason.
    harness.event(egui::Event::Paste("hello".to_owned()));
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 3);
    assert!(harness.state().status.contains("no objects"));
}

#[test]
fn closing_with_unsaved_changes_is_stopped_and_asks_first() {
    let mut harness = harness();
    create_named(&mut harness, "Unsaved");
    harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    harness.run();
    assert!(harness.state().close_asked, "the close is held back");
    assert!(harness.query_by_label("Save changes before closing?").is_some());
    assert!(harness.query_by_label("Scene: Untitled scene").is_some(), "it says what is unsaved");
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().close_asked && !harness.state().close_confirmed);
}

#[test]
fn ctrl_and_shift_clicks_select_several_objects_and_delete_removes_them_as_one_step() {
    let mut harness = harness();
    for name in ["One", "Two", "Three", "Four"] {
        create_named(&mut harness, name);
    }
    harness.get_by_label("One").click();
    harness.run();
    harness.get_by_label("Three").click_modifiers(egui::Modifiers::COMMAND);
    harness.run();
    assert_eq!(harness.state().selection().len(), 2, "Ctrl adds");
    assert!(harness.query_by_label_contains("2 objects selected").is_some(), "the Inspector says what applies to all");
    harness.get_by_label("Four").click_modifiers(egui::Modifiers::SHIFT);
    harness.run();
    assert_eq!(harness.state().selection().len(), 2, "Shift selects the range from Three to Four");
    harness.get_by_label("One").click_modifiers(egui::Modifiers::SHIFT);
    harness.run();
    assert_eq!(harness.state().selection().len(), 4);
    harness.get_by_label("Two").click_modifiers(egui::Modifiers::COMMAND);
    harness.run();
    assert_eq!(harness.state().selection().len(), 3, "Ctrl on a selected object takes it out");

    let steps = harness.state().session.history().len();
    harness.key_press(egui::Key::Delete);
    harness.run();
    let editor = harness.state();
    assert_eq!(editor.session.scene().children(None).len(), 1, "only Two is left");
    assert_eq!(editor.session.history().len(), steps + 1, "one undo step");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 4);
}

#[test]
fn a_placed_prefab_is_marked_and_its_card_unlinks_it() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-prefab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    editor.dispatch("scene.object.create", &json!({ "name": "Crate" }), None);
    let id = editor.selected.unwrap();
    editor.dispatch("scene.prefab.create", &json!({ "id": id, "path": "crate.bprefab" }), None);
    harness.run();
    assert!(harness.query_by_label_contains("Crate prefab").is_some(), "the hierarchy row says it is a prefab");
    assert!(harness.query_by_label("Apply").is_some() && harness.query_by_label("Revert").is_some());
    assert!(harness.query_by_label_contains("Same as the prefab file").is_some());
    let editor = harness.state_mut();
    editor.dispatch("scene.component.add", &json!({ "id": id, "component": "mesh" }), None);
    harness.run();
    assert!(harness.query_by_label_contains("Own changes, kept when the file changes: Mesh").is_some(), "the card lists the copy's own changes");
    harness.get_by_label("Unlink").click();
    harness.run();
    assert!(harness.state().session.scene().component(id, "prefab").is_err());
    assert!(harness.query_by_label("Apply").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_mesh_s_morph_targets_are_held_by_their_rows_and_released() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-morphs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("gltf-morph.gltf"), dir.join("face.gltf")).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    let mesh = json!({ "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "face.gltf" });
    editor.dispatch("scene.object.create", &json!({ "name": "Face", "components": { "mesh": mesh } }), None);
    let id = editor.selected.unwrap();
    harness.run();
    assert!(harness.query_by_label("Morph Targets").is_some());
    assert!(harness.query_by_label("Release").is_none(), "nothing is held yet");
    // A key on the Smile row's slider holds it there.
    harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Smile").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    let held = harness.state().session.scene().component(id, "mesh").unwrap()["morphs"]["Smile"].as_f64();
    assert!(held.is_some_and(|w| w > 0.25), "{held:?}");
    harness.get_by_label("Release").click();
    harness.run();
    assert!(harness.state().session.scene().component(id, "mesh").unwrap().get("morphs").is_none(), "released, Smile follows the file again");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_mesh_s_material_properties_show_as_rows_that_set_the_object_s_own_value_and_reset_it() {
    use bayleaf_engine::graph::{Graph, VariableType};
    use bayleaf_engine::render::material::CATALOG;
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-material-properties-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A material with a ranged number and a colour, each set per object.
    let mut graph = Graph::new(&CATALOG);
    graph.add_property("shine", VariableType::Number, Some(json!(0.5))).unwrap();
    graph.properties[0].inspector.range = Some([0.0, 1.0]);
    graph.add_property("tint", VariableType::Color, Some(json!([1, 1, 1]))).unwrap();
    std::fs::write(dir.join("toon.bmaterial"), graph.to_json()).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    let mesh = json!({ "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "shapes/Cube.glb", "material": "toon.bmaterial" });
    editor.dispatch("scene.object.create", &json!({ "name": "Box", "components": { "mesh": mesh } }), None);
    let id = editor.selected.unwrap();
    harness.run();
    assert!(harness.query_by_label("Material Properties").is_some());
    assert!(harness.query_by_label("tint").is_some(), "a row for each property");
    assert!(harness.query_by_label("Reset shine").is_none(), "nothing is the object's own yet");
    // A key on the shine row's field gives the object its own value.
    harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "shine").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    let own = |harness: &Harness<'static, Editor>| harness.state().session.scene().component(id, "mesh").unwrap().get("materialValues").cloned();
    let shine = own(&harness).and_then(|v| v["shine"].as_f64());
    assert!(shine.is_some_and(|s| s > 0.5), "{shine:?}");
    harness.get_by_label("Reset shine").click();
    harness.run();
    assert!(own(&harness).is_none(), "reset, the object takes the material's value again");
    std::fs::remove_dir_all(&dir).ok();
}

/// A material variant's Inspector by the keyboard alone: a value set over the base's, undone and
/// redone, given back with Reset; a value the base no longer declares said, with Remove; and Open
/// Base, which opens the base's graph.
#[test]
fn a_material_variant_is_edited_undone_and_reset_by_keyboard_and_says_a_value_its_base_does_not_take() {
    use bayleaf_engine::graph::{Graph, VariableType};
    use bayleaf_engine::render::material::CATALOG;
    use egui::accesskit::Role;
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-material-variant-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut graph = Graph::new(&CATALOG);
    graph.add_property("shine", VariableType::Number, Some(json!(0.5))).unwrap();
    graph.properties[0].inspector.range = Some([0.0, 1.0]);
    std::fs::write(dir.join("toon.bmaterial"), graph.to_json()).unwrap();
    let file = dir.join("red.bmaterial");
    std::fs::write(&file, r#"{ "format": "bayleaf.materialVariant", "version": 1, "base": "toon.bmaterial", "values": { "gloss": 2.0 } }"#).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    harness.state_mut().inspect_file(file.clone());
    harness.run_steps(3);
    let values = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&file).unwrap()).unwrap()["values"].clone();
    let press = |harness: &mut Harness<'static, Editor>, label: &str| {
        harness.get_by_role_and_label(Role::Button, label).focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run_steps(3);
    };

    // The value the base does not take: said, and removed as an undo step.
    assert!(harness.query_by_label_contains("gloss is not used: the base declares no such property").is_some());
    harness.check_accessibility();
    press(&mut harness, "Remove the kept value of gloss");
    assert!(values().get("gloss").is_none(), "removed: {}", values());
    assert!(harness.query_by_label_contains("gloss is not used").is_none());

    harness.get_by_role_and_label(Role::SpinButton, "shine").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(3);
    let set = values()["shine"].as_f64();
    assert!(set.is_some_and(|s| s > 0.5), "the variant has a value of its own: {}", values());
    harness.state_mut().dispatch("edit.undo", &json!({}), None).unwrap();
    harness.run_steps(3);
    assert!(values().get("shine").is_none(), "undone, the file is as it was: {}", values());
    assert!(harness.query_by_label("Reset shine").is_none(), "and the Inspector shows the base's value");
    harness.state_mut().dispatch("edit.redo", &json!({}), None).unwrap();
    harness.run_steps(3);
    assert_eq!(values()["shine"].as_f64(), set);
    press(&mut harness, "Reset shine");
    assert!(values().get("shine").is_none(), "reset, it takes the base's value: {}", values());

    press(&mut harness, "Open Base");
    let open: Vec<_> = harness.state().session.graphs().iter().filter_map(|g| g.path.clone()).collect();
    assert!(open.iter().any(|p| p.ends_with("toon.bmaterial")), "the base's graph opens: {open:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_placed_as_objects_offers_reading_its_file_again_and_follows_it_when_exported_again() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-model-objects-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    for name in ["gltf-hierarchy.gltf", "gltf-hierarchy.bin"] {
        std::fs::copy(files.join(name), dir.join(name)).unwrap();
    }
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    let placed = editor.dispatch("scene.file.place", &json!({ "path": "gltf-hierarchy.gltf", "asObjects": true }), None).unwrap();
    editor.selected = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).ok();
    harness.run();
    assert!(harness.query_by_label("Update from File").is_some(), "a model copy reads its file again");
    assert!(harness.query_by_label("Apply").is_none() && harness.query_by_label("Open").is_none(), "a model is changed where it was made");

    // Exported again with a new node: the editor notices within a second and brings it in.
    let file = dir.join("gltf-hierarchy.gltf");
    let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    gltf["nodes"].as_array_mut().unwrap().push(json!({ "name": "Shed", "mesh": 0 }));
    let added = gltf["nodes"].as_array().unwrap().len() - 1;
    gltf["scenes"][1]["nodes"].as_array_mut().unwrap().push(json!(added));
    std::fs::write(&file, gltf.to_string()).unwrap();
    harness.state_mut().model_copies.next = 0.0;
    harness.run();
    // Its row, and its row's Active switch, name it.
    assert!(harness.query_by_label("Shed").is_some(), "the new node is an object in the hierarchy");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn meshes_pick_a_model_and_sprites_pick_an_image_from_the_project() {
    let mut harness = harness();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Thing", "components": { "mesh": null, "sprite": null } }), None);
    harness.run();
    let shows = |harness: &Harness<'static, Editor>, label: &str, value: &str| harness.query_all_by_label(label).any(|n| n.value().as_deref() == Some(value));
    assert!(shows(&harness, "Model", "shapes/Cube.glb"), "the Mesh card offers a model, a cube's file at first");
    assert!(shows(&harness, "Image", "None (plain colour)"), "the Sprite card offers an image");
    let id = harness.state().selected.unwrap();
    harness.state_mut().dispatch(
        "scene.component.set",
        &json!({ "id": id, "component": "sprite", "value": { "color": [1, 1, 1, 1], "size": [1, 1], "image": "missing.png" } }),
        None,
    );
    harness.run();
    assert!(harness.query_all_by_label_contains("Warning: cannot read").next().is_some(), "a missing image says so");
}

#[test]
fn the_inspector_cuts_a_sprite_in_nine_and_makes_a_collider_2d_one_way() {
    use bayleaf_engine::scene::components::{Collider2d, Sprite};
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Panel", "components": { "sprite": null, "collider2d": null } }), None);
    harness.run();
    let id = harness.state().selected.unwrap();
    for label in ["Slices", "Left", "Right", "Top", "Bottom", "Pixels Per Unit", "Region", "One Way Angle"] {
        assert!(harness.query_by_label(label).is_some(), "the Inspector shows {label}");
    }
    let toggled = |harness: &Harness<'static, Editor>, label: &str| harness.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled();
    assert_eq!(toggled(&harness, "Tile"), Some(Toggled::False), "the edges stretch at first");
    assert_eq!(toggled(&harness, "One Way"), Some(Toggled::False), "solid from every side at first");
    // By keyboard, as the panel is long: focus each box and press Space.
    for label in ["Tile", "One Way"] {
        harness.get_by_role_and_label(Role::CheckBox, label).focus();
        harness.run();
        harness.key_press(egui::Key::Space);
        harness.run();
    }
    let scene = harness.state().session.scene();
    assert!(scene.get::<Sprite>(id).unwrap().slices.tile, "the sprite's edges and middle repeat now");
    assert!(scene.get::<Collider2d>(id).unwrap().one_way, "the collider is solid from one side now");
    assert!(harness.state().session.can_undo(), "each change is an undo step, made by a command");
}

#[test]
fn a_light_2d_chooses_its_shadows_and_a_shadow_caster_2d_shows_its_card() {
    use bayleaf_engine::scene::components::{Light2d, Shadows2d};
    let mut harness = harness();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "components": { "light2d": null } }), None);
    harness.run();
    let id = harness.state().selected.unwrap();
    let shows = |harness: &Harness<'static, Editor>, value: &str| harness.query_all_by_label("Shadows").any(|n| n.value().as_deref() == Some(value));
    assert!(shows(&harness, "None"), "a choice, none at first");
    let id_value = json!(id);
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": id_value, "component": "shadowCaster2d" }), None);
    harness.run();
    assert!(harness.query_all_by_label_contains("Shadow Caster 2D").next().is_some(), "the caster has its card");
    let mut light = serde_json::to_value(harness.state().session.scene().get::<Light2d>(id).unwrap()).unwrap();
    light["shadows"] = json!("soft");
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": id_value, "component": "light2d", "value": light }), None);
    harness.run();
    assert_eq!(harness.state().session.scene().get::<Light2d>(id).unwrap().shadows, Shadows2d::Soft);
    assert!(shows(&harness, "Soft"), "the choice shows it");
}

/// An editor whose project folder is a fresh temporary folder.
fn project_harness(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-new-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    harness.run();
    (harness, dir)
}

fn start_new(harness: &mut Harness<'static, Editor>, item: &str) {
    harness.get_by_label("Create asset").click();
    harness.run();
    open_create_group(harness, item);
    harness.get_by_label(item).click();
    harness.run();
    harness.run();
}

/// Opens the Create menu's group that holds `item` (Folder and Scene are in none).
fn open_create_group(harness: &mut Harness<'static, Editor>, item: &str) {
    let group = match item {
        "New Visual Script" | "New Rust Script" | "New Input Map" | "New Behaviour Tree" | "New Animation States" => "Gameplay",
        "New Material" | "New Lighting" | "New Post-processing" => "Rendering",
        "New Interface" | "New Interface Style" => "Interface",
        "New Data Shape" | "New Data File" | "New Enum" => "Data",
        _ => return,
    };
    harness.get_by_label(group).click();
    harness.run();
}

#[test]
fn a_new_file_is_named_first_and_written_only_on_enter() {
    let (mut harness, dir) = project_harness("enter");
    start_new(&mut harness, "New Material");
    let field = harness.get_by_label("Name of the new material");
    assert!(field.is_focused(), "the name field takes focus");
    assert!(!dir.join("New Material.bmaterial").exists(), "nothing is written before the name is confirmed");
    field.type_text("Rock");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(dir.join("Rock.bmaterial").is_file());
    assert!(harness.query_by_label("Name of the new material").is_none());
    assert_eq!(harness.state().session.graph().and_then(|g| g.path.clone()).and_then(|p| p.file_name().map(|n| n.to_owned())), Some("Rock.bmaterial".into()));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_data_shape_with_a_create_menu_path_makes_data_files_of_it_from_the_create_menu() {
    let (mut harness, dir) = project_harness("shape-menu");
    let shape = json!({ "fields": [{ "name": "hp", "type": "number", "default": 100.0 }], "menu": "Enemies/Enemy Type", "description": "A foe and its waves" });
    harness.state_mut().dispatch("data.shape.set", &json!({ "path": "enemy.bshape", "shape": shape }), None);
    harness.state_mut().project.rescan_soon();
    harness.run();
    harness.get_by_label("Create asset").click();
    harness.run();
    harness.get_by_label("Enemies").click();
    harness.run();
    let described = egui_kittest::kittest::By::new()
        .predicate(|n| n.label().as_deref() == Some("New Enemy Type") && n.description().as_deref() == Some("A foe and its waves"));
    assert!(harness.query_all(described).next().is_some(), "the entry says what the shape says");
    harness.get_by_label("New Enemy Type").click();
    harness.run_steps(2);
    let field = harness.get_by_label("Name of the new data file");
    assert!(field.is_focused(), "the name field takes focus");
    field.type_text("Orc");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let made = bayleaf_engine::scene::data::DataFile::load(&dir.join("Orc.bdata")).unwrap();
    assert_eq!(made.shape, "enemy.bshape", "the new data file is of the entry's shape");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn escape_cancels_a_new_file_and_bad_names_are_refused_with_a_reason() {
    let (mut harness, dir) = project_harness("escape");
    start_new(&mut harness, "New Visual Script");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Name of the new visual script").is_none(), "Escape closes the field");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "only the scene is there: nothing was written");

    start_new(&mut harness, "New Visual Script");
    harness.get_by_label("Name of the new visual script").type_text("a/b");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label_contains("none of /").is_some(), "the reason is shown");
    assert!(harness.query_by_label("Name of the new visual script").is_some(), "and the name can be fixed");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn clicking_a_file_shows_it_in_the_inspector_until_an_object_is_selected() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-file-card-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.md"), "Remember the lighthouse.\n").unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    harness.run();
    create_named(&mut harness, "Keeper");
    assert!(harness.query_by_label("Transform").is_some(), "the object's components show first");

    harness.get_by_label("notes, File").click();
    harness.run();
    assert!(harness.state().selected.is_none(), "a clicked file takes the Inspector from the objects");
    assert!(harness.query_by_label_contains("Remember the lighthouse").is_some(), "the start of a text file is shown");
    assert!(harness.query_by_label("Transform").is_none());

    harness.get_by_label("Keeper").click();
    harness.run();
    assert!(harness.query_by_label("Transform").is_some(), "selecting an object shows it again");
    assert!(harness.query_by_label_contains("Remember the lighthouse").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn graph_nodes_copy_paste_and_duplicate_with_their_links_and_ctrl_click_selects_several() {
    let mut harness = graph_harness("script");
    let editor = harness.state_mut();
    let log = editor.dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 40] }), None).unwrap()["node"].as_u64().unwrap();
    editor.dispatch("graph.link.add", &json!({ "from": { "node": 1, "pin": "then" }, "to": { "node": log, "pin": "run" } }), None);
    harness.run();
    let count = graph(&harness).nodes.len();

    // Ctrl+D on a focused node adds a copy beside it.
    harness.get_by_label_contains(&format!("Log node {log}")).focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    harness.run();
    assert_eq!(graph(&harness).nodes.len(), count + 1);
    assert_eq!(harness.state().session.scene().object_count(), 0, "Ctrl+D did not duplicate scene objects");

    // Ctrl + click adds the Log node to the selection; copying both keeps the link between them.
    // Fit All first: the duplicate moved the view, and the script panel may cover a node.
    harness.get_by_label("Fit All").click();
    harness.run();
    harness.get_by_label_contains("On Start node 1").click();
    harness.run();
    harness.get_by_label_contains(&format!("Log node {log}")).click_modifiers(egui::Modifiers::COMMAND);
    harness.run();
    harness.get_by_label_contains("On Start node 1").focus();
    harness.run();
    harness.event(egui::Event::Copy);
    harness.run();
    let text = harness.state().clipboard.clone().unwrap();
    assert!(text.contains(bayleaf_engine::graph::FRAGMENT_FORMAT), "{text}");
    harness.event(egui::Event::Paste(text));
    harness.run();
    let pasted = graph(&harness);
    assert_eq!(pasted.nodes.len(), count + 3, "both copied nodes are added");
    assert_eq!(pasted.links.len(), 2, "with a link between the copies");
}

/// A press outside the graph takes the keyboard from a focused node: after selecting an object
/// in the hierarchy, the clipboard keys copy the object, not the graph's nodes.
#[test]
fn pressing_an_object_after_a_graph_node_makes_copy_take_the_object() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Crate" }), None);
    harness.run();
    harness.get_by_label_contains("On Start node 1").focus();
    harness.run();
    assert!(harness.state().graph_view.focused, "the node has the keyboard");
    harness.get_by_label("Crate").click();
    harness.run();
    harness.event(egui::Event::Copy);
    harness.run();
    let text = harness.state().clipboard.clone().expect("something is copied");
    assert!(!text.contains(bayleaf_engine::graph::FRAGMENT_FORMAT) && text.contains("Crate"), "the object is copied: {text}");
}

#[test]
fn ctrl_plus_and_minus_zoom_the_graph_and_not_the_whole_editor() {
    let mut harness = graph_harness("script");
    harness.get_by_label_contains("On Start node 1").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
    harness.run();
    let out: f32 = harness.state().status.trim_start_matches("Graph zoom ").trim_end_matches('%').parse().unwrap();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    harness.run();
    let r#in: f32 = harness.state().status.trim_start_matches("Graph zoom ").trim_end_matches('%').parse().unwrap();
    assert!(r#in > out, "{out}% then {in}%");
    assert_eq!(harness.ctx.zoom_factor(), 1.0, "the editor's own scale is unchanged");
}

#[test]
fn a_comment_wraps_the_selected_nodes_takes_typed_text_and_moves_them_by_keyboard() {
    let mut harness = graph_harness("script");
    harness.get_by_label_contains("On Start node 1").click();
    harness.run();
    harness.get_by_label("Add Comment").click();
    harness.run();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Comment text").type_text("Movement");
    harness.key_press(egui::Key::Enter);
    harness.run();
    let before = graph(&harness);
    assert_eq!(before.comments.len(), 1);
    assert_eq!(before.comments[0].text, "Movement");
    let (comment, start) = (&before.comments[0], before.node(1).unwrap());
    assert!(comment.position[0] < start.position[0] && comment.position[1] < start.position[1], "the box is around the node");

    harness.get_by_label("Comment: Movement").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    let after = graph(&harness);
    assert!(after.comments[0].position[0] > comment.position[0], "the box moved");
    assert!(after.node(1).unwrap().position[0] > start.position[0], "and the node inside moved with it");
    assert!(after.node(2).unwrap().position == before.node(2).unwrap().position, "a node outside stayed");

    harness.key_press(egui::Key::Delete);
    harness.run();
    let removed = graph(&harness);
    assert!(removed.comments.is_empty());
    assert_eq!(removed.nodes.len(), before.nodes.len(), "removing a comment keeps its nodes");
}

#[test]
fn a_material_graph_shows_a_preview_that_can_be_hidden() {
    let mut harness = graph_harness("material");
    assert!(harness.query_by_label_contains("Material preview").is_some());
    harness.get_by_label("Hide material preview").click();
    harness.run();
    assert!(harness.query_by_label_contains("Material preview").is_none());
    harness.get_by_label("Show Preview").click();
    harness.run();
    assert!(harness.query_by_label_contains("Material preview").is_some());
}

#[test]
fn project_settings_turn_physics_off_through_the_command() {
    let mut harness = harness();
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run();
    assert!(harness.query_by_label_contains("Open a project to change its settings").is_some(), "outside a project the defaults are shown");

    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.run();
    harness.get_by_label("Physics in play mode").click();
    harness.run();
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["physics"]["enabled"], false, "the click went through project.settings.set into the file");
    assert!(harness.query_by_label_contains("Gravity Y").is_some());
    harness.get_by_label("Physics in play mode").click();
    harness.run();
    harness.get_by_label("Double physics precision").click();
    harness.run();
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["physics"]["precision"], "double");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn input_map_edits_save_when_they_read_right_explain_when_not_and_stay_inside_the_panel() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-actions-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    // The project's Input Map opens from Project Settings into the Inspector.
    harness.get_by_label("Input").click();
    harness.run();
    harness.get_by_label("Edit the Input Map").click();
    harness.run_steps(2);
    let jump = |harness: &mut Harness<'static, Editor>| {
        let asset = harness.state_mut().dispatch("input.asset", &json!({ "path": "input/game.binput" }), None).unwrap();
        let player = asset["asset"]["maps"].as_array().unwrap().iter().find(|m| m["name"] == "Player").unwrap().clone();
        player["actions"].as_array().unwrap().iter().find(|a| a["name"] == "Jump").unwrap()["bindings"].clone()
    };
    let retype = |harness: &mut Harness<'static, Editor>, label: &str, text: &str| {
        harness.get_by_label(label).focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.get_by_label(label).type_text(text);
        harness.run();
    };
    retype(&mut harness, "Bindings of Player/Jump", "key:Space, key:J");
    assert!(jump(&mut harness).as_array().unwrap().iter().any(|b| b == "key:J"), "a good binding is saved");
    retype(&mut harness, "Bindings of Player/Jump", "key:J, pad:Nope");
    assert!(harness.query_by_label_contains("Not saved").is_some(), "a bad one is explained");
    assert!(!jump(&mut harness).as_array().unwrap().iter().any(|b| b == "pad:Nope"), "and not saved");
    retype(&mut harness, "Bindings of Player/Jump", "key:J");
    retype(&mut harness, "Name of Player/Jump", "Jump/High");
    assert!(harness.query_by_label_contains("letters, digits or _").is_some(), "an action name with a / is explained: the map is the section it sits in");

    // Every action row stays inside the Inspector: the last Remove button ends where the first does.
    let removes: Vec<egui::Rect> = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.label().is_some_and(|l| l.starts_with("Remove Player/") || l.starts_with("Remove Menu/"))))
        .map(|n| n.rect())
        .collect();
    assert!(removes.len() > 3);
    assert!(removes.iter().all(|r| (r.right() - removes[0].right()).abs() < 1.0), "rows do not drift: {removes:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn play_raises_the_game_view_which_shows_the_state_and_stop_returns_to_the_scene() {
    let mut harness = harness();
    create_named(&mut harness, "Actor");
    // Without a GPU neither view draws; each tab's own toolbar shows which is in front.
    assert!(harness.query_by_label("State").is_none() && harness.query_by_label("Grid").is_some(), "the Scene tab is in front before play");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(3);
    assert!(harness.query_by_label("State").is_some(), "play brings the Game tab to the front");
    assert!(harness.query_all_by_label("Nothing set yet.").next().is_some(), "the state starts empty");
    harness.state_mut().dispatch("game.state.set", &json!({ "name": "coins", "value": 3 }), None);
    harness.run_steps(2);
    assert!(harness.query_by_label("coins 3, Game").is_some(), "the value shows with its name");
    harness.get_by_label("Stop playing").click();
    harness.run();
    assert!(harness.query_by_label("State").is_none() && harness.query_by_label("Grid").is_some(), "stop brings the Scene tab back");
}

/// kittest's GPU setup on the editor's one backend ([`bayleaf_render::native_backends`]): a
/// second backend in the same process crashes some drivers.
fn test_wgpu_setup() -> egui_wgpu::WgpuSetup {
    let mut setup = egui_kittest::wgpu::default_wgpu_setup();
    if let egui_wgpu::WgpuSetup::CreateNew(new) = &mut setup {
        new.instance_descriptor.backends = bayleaf_render::native_backends();
    }
    setup
}

/// Pictures of a harness drawn with [`test_wgpu_setup`], the GPU started for the first one.
fn lazy_renderer() -> egui_kittest::LazyRenderer {
    egui_kittest::LazyRenderer::new(|| egui_kittest::wgpu::WgpuTestRenderer::from_setup(test_wgpu_setup()))
}

/// The GPU tests take turns: two D3D12 devices drawing at once from two threads crash inside the
/// driver (an access violation, not a test failure), which Vulkan and the editor's one device do
/// not do. A test holds its turn until it ends.
static GPU_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The editor drawn offscreen with its real renderer, or `None` without a GPU (a failure instead
/// with `BAYLEAF_GPU_REQUIRED=1`), with this test's turn on the GPU.
fn gpu_harness() -> Option<(std::sync::MutexGuard<'static, ()>, Harness<'static, Editor>)> {
    // A test that failed during its turn still lets the others have theirs.
    let turn = GPU_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let setup = test_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    let config = egui_wgpu::WgpuConfiguration { wgpu_setup: setup, ..Default::default() };
    let state = match pollster::block_on(egui_wgpu::RenderState::create(&config, &instance, None, egui_wgpu::RendererOptions::default())) {
        Ok(state) => state,
        Err(error) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => {
            eprintln!("no GPU, skipped: {error}");
            return None;
        }
        Err(error) => panic!("BAYLEAF_GPU_REQUIRED is set but there is no GPU: {error}"),
    };
    let renderer = egui_kittest::wgpu::WgpuTestRenderer::from_render_state(state.clone());
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .renderer(renderer)
        .build_ui_state(move |ui, editor: &mut Editor| editor.ui(ui, Some(&state)), Editor::default());
    harness.run_steps(2);
    Some((turn, harness))
}

/// The editor as drawn: width, height and RGBA bytes.
struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn picture(harness: &mut Harness<'static, Editor>) -> Picture {
    let image = harness.render().unwrap();
    Picture { width: image.width(), height: image.height(), rgba: image.into_raw() }
}

/// How many different colours the picture has inside `rect` (points at one pixel per point).
fn colours_in(picture: &Picture, rect: egui::Rect) -> usize {
    let mut seen = std::collections::HashSet::new();
    for y in (rect.top().max(0.0) as u32..rect.bottom().min(picture.height as f32) as u32).step_by(3) {
        for x in (rect.left().max(0.0) as u32..rect.right().min(picture.width as f32) as u32).step_by(3) {
            let at = ((y * picture.width + x) * 4) as usize;
            seen.insert([picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]]);
        }
    }
    seen.len()
}

/// With `BAYLEAF_REVIEW_DIR` set, keeps a picture of the editor there for a look by eye.
fn keep_for_review(picture: &Picture, name: &str) {
    let Some(dir) = std::env::var_os("BAYLEAF_REVIEW_DIR") else { return };
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let mut encoder = png::Encoder::new(file, picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&picture.rgba).unwrap();
}

/// A material graph whose surface is `color`, or one that does not compile (no Material Output).
fn material_text(color: Option<[f32; 3]>) -> String {
    let nodes = match color {
        Some(color) => json!([{ "id": 1, "kind": "output", "position": [0.0, 0.0], "values": { "baseColor": color } }]),
        None => json!([]),
    };
    json!({ "format": "bayleaf.graph", "version": 1, "domain": "material", "nodes": nodes, "links": [] }).to_string()
}

#[test]
fn a_material_that_does_not_compile_shows_a_warning_mark_and_why_in_the_inspector() {
    let (mut harness, dir) = project_harness("thumbs");
    std::fs::write(dir.join("Good.bmaterial"), material_text(Some([0.9, 0.1, 0.1]))).unwrap();
    std::fs::write(dir.join("Broken.bmaterial"), material_text(None)).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    assert!(harness.query_by_label("Broken, Material, does not compile").is_some(), "the broken material's tile says so");
    assert!(harness.query_by_label("Good, Material").is_some(), "a material that compiles has no warning");

    harness.get_by_label("Broken, Material, does not compile").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Preview of Broken.bmaterial: Does not compile").is_some(), "the Inspector says why there is no picture");
    harness.get_by_label("Good, Material").click();
    harness.run_steps(3);
    assert!(
        harness.query_by_label("Preview of Good.bmaterial: Drawing previews needs a graphics adapter").is_some(),
        "without a GPU it says so instead of showing an empty picture"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_material_tile_shows_the_material_and_follows_its_file() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-gpu-thumbs-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    let file = dir.join("Paint.bmaterial");
    std::fs::write(&file, material_text(Some([0.9, 0.05, 0.05]))).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(4);
    let tile = harness.get_by_label("Paint, Material").rect();
    // The tile's picture area, above its name.
    let area = egui::Rect::from_min_size(tile.min, egui::vec2(tile.width(), tile.height() * 0.6)).shrink(4.0);
    let mean = |picture: &Picture| {
        let (mut sum, mut count) = ([0u64; 3], 0u64);
        for y in area.top() as u32..area.bottom() as u32 {
            for x in area.left() as u32..area.right() as u32 {
                let at = ((y * picture.width + x) * 4) as usize;
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += u64::from(picture.rgba[at + c]);
                }
                count += 1;
            }
        }
        sum.map(|s| s / count.max(1))
    };
    let red = picture(&mut harness);
    keep_for_review(&red, "material_tile_red");
    let before = mean(&red);
    assert!(before[0] > before[2] + 20, "the tile shows the red material: {before:?}");
    assert!(colours_in(&red, area) > 20, "shaded like a sphere, not a flat icon");

    // Changed on disk, the picture is drawn again.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&file, material_text(Some([0.05, 0.1, 0.9]))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    harness.run_steps(4);
    let blue = picture(&mut harness);
    let after = mean(&blue);
    assert!(after[2] > after[0] + 20, "the tile follows the file: before {before:?}, after {after:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_the_game_tab_draws_the_game_through_the_scene_camera() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-game-tab-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.run_steps(3);
    let scene = picture(&mut harness);
    keep_for_review(&scene, "editor-scene");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let playing = picture(&mut harness);
    keep_for_review(&playing, "editor-game");
    // The starter scene's sky, ground and light: a drawn game, not an empty canvas.
    assert!(colours_in(&playing, view) > 12, "the Game view shows the scene through its camera");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_narrow_inspector_keeps_every_control_inside_its_panel() {
    // A small window leaves the Inspector about 230 points wide.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(980.0, 760.0))
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.run();
    let dir = std::env::temp_dir().join(format!("bayleaf-narrow-inspector-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let ground = {
        let scene = harness.state().session.scene();
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some("Ground")).unwrap()
    };
    harness.state_mut().select_only(Some(ground));
    harness.run();
    // The name field spans the panel: nothing below it may reach past its right edge.
    let name = harness.get_by_label("Name").rect();
    let field = harness.query_all(egui_kittest::kittest::By::new().predicate(|n| n.label().as_deref() == Some("Name"))).last().unwrap().rect();
    let edge = field.right().max(name.right());
    let overflowing: Vec<String> = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|_| true))
        .filter(|n| egui_kittest::kittest::NodeT::accesskit_node(n).bounding_box().is_some())
        .filter(|n| {
            let r = n.rect();
            r.left() >= name.left() - 1.0 && r.top() > field.bottom() && r.width() > 0.0 && r.right() > edge + 1.0
        })
        .map(|n| format!("{:?} {:?}", egui_kittest::kittest::NodeT::accesskit_node(&n).label(), n.rect()))
        .collect();
    assert!(overflowing.is_empty(), "inspector controls past the panel's edge ({edge}): {overflowing:#?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_folder_menu_creates_a_named_material_and_opens_it() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-create-menu-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().project.current = dir.join("materials");
    harness.run_steps(2);
    harness.get_by_label("Folder contents").click_secondary();
    harness.run();
    harness.get_by_label("Create").click();
    harness.run();
    open_create_group(&mut harness, "New Material");
    harness.get_by_label("New Material").click();
    harness.run_steps(2);
    let field = harness.get_by_label("Name of the new material");
    field.focus();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Name of the new material").type_text("Rock");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    let made = dir.join("materials").join("Rock.bmaterial");
    assert!(made.is_file(), "the material is written once it has a name");
    let open = harness.state().session.graph().and_then(|g| g.path.clone());
    assert_eq!(open.map(|p| p.file_name().map(|n| n.to_owned())), Some(made.file_name().map(|n| n.to_owned())), "and opens in the graph editor");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn inspector_lists_sit_beside_their_labels_not_over_them() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-inspector-labels-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let cube = {
        let scene = harness.state().session.scene();
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some("Cube")).unwrap()
    };
    harness.state_mut().select_only(Some(cube));
    harness.run();
    for label in ["Shading", "Material", "Model"] {
        let at = harness
            .query_all(egui_kittest::kittest::By::new().predicate(move |n| n.role() == egui::accesskit::Role::Label && n.value().as_deref() == Some(label)))
            .next()
            .unwrap_or_else(|| panic!("no {label} label"))
            .rect();
        let row = |r: egui::Rect| r.top() < at.bottom() && r.bottom() > at.top();
        let lists: Vec<egui::Rect> = harness
            .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox))
            .map(|n| n.rect())
            .filter(|r| row(*r))
            .collect();
        assert!(!lists.is_empty(), "{label} has a list on its row");
        assert!(lists.iter().all(|r| r.left() >= at.right()), "{label}'s list starts after the label: {at:?} {lists:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn delete_asks_first_escape_keeps_the_file_and_confirming_removes_it() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-delete-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().project.current = dir.join("materials");
    harness.state_mut().project.delete_permanently = true;
    harness.run_steps(2);
    let file = dir.join("materials").join("ground.bmaterial");
    let tile = "ground, Material";

    harness.get_by_label(tile).click();
    harness.run();
    harness.key_press(egui::Key::Delete);
    harness.run_steps(2);
    assert!(harness.query_by_label("Move to Recycle Bin").is_some(), "Delete asks first");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.query_by_label("Move to Recycle Bin").is_none() && file.exists(), "Escape keeps the file");

    harness.get_by_label(tile).click_secondary();
    harness.run();
    harness.get_by_label("Delete…").click();
    harness.run_steps(2);
    assert!(harness.get_by_label("Move to Recycle Bin").is_focused(), "the confirm button has focus, so Enter deletes");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(!file.exists(), "confirming deletes it");
    assert!(harness.query_by_label(tile).is_none(), "and it leaves the panel");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_markdown_file_shows_formatted_in_the_inspector_and_as_written_with_source() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-markdown-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.run_steps(2);
    harness.get_by_label("README, File").click();
    harness.run_steps(2);
    assert!(harness.query_all_by_value("•").next().is_some(), "list items get bullets");
    assert!(harness.query_all_by_label_contains("- `scenes/`").next().is_none(), "no Markdown marks show");
    harness.get_by_label("Source").click();
    harness.run_steps(2);
    assert!(harness.query_all_by_label_contains("- `scenes/`").next().is_some(), "Source shows the text as written");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_mouse_wheel_zooms_the_graph_around_the_pointer() {
    let mut harness = graph_harness("material");
    {
        let open = harness.state().session.graph().map_or(0, |g| g.id);
        harness.state_mut().show_panel(crate::Panel::Graph(open));
    }
    harness.run_steps(2);
    let canvas = harness.get_by_label("Graph canvas").rect();
    let before = harness.state().graph_view.scene_rect;
    harness.hover_at(canvas.center());
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    harness.run_steps(8);
    let after = harness.state().graph_view.scene_rect;
    assert!(after.width() < before.width() - 1.0, "scrolling up zooms in: {before:?} -> {after:?}");
}

#[test]
fn a_rust_script_is_one_entry_that_drags_onto_an_object_as_its_module() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-one-script-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("script.new", &json!({ "folder": "scripts", "name": "Mover" }), None);
    // As if it was built: the module beside its folder.
    std::fs::write(dir.join("scripts").join("mover.wasm"), b"\0asm\x01\0\0\0").unwrap();
    harness.state_mut().project.current = dir.join("scripts");
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    assert!(harness.query_by_label("mover, Rust Script").is_some(), "the script shows once");
    assert!(harness.query_by_label("mover, Script").is_none(), "its module is not listed again");

    let from = harness.get_by_label("mover, Rust Script").rect().center();
    let to = harness.get_by_label("Cube").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run_steps(2);
    let scene = harness.state().session.scene();
    let cube = scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some("Cube")).unwrap();
    let scripts = scene.component(cube, "scripts").unwrap();
    assert!(scripts.to_string().contains("scripts/mover.wasm"), "the object runs the built module: {scripts}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn open_recent_lists_projects_newest_first_and_opens_one_again() {
    let mut harness = harness();
    let base = std::env::temp_dir().join(format!("bayleaf-ui-recent-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    for name in ["Forest", "Castle"] {
        harness.state_mut().dispatch("project.new", &json!({ "path": base.join(name) }), None);
        harness.run();
    }
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("Open Recent").click();
    harness.run();
    let forest = harness.get_by_label("Forest").rect();
    let castle = harness.get_by_label("Castle").rect();
    assert!(castle.top() < forest.top(), "the newest project comes first");
    harness.get_by_label("Forest").click();
    harness.run_steps(2);
    assert_eq!(harness.state().session.project_dir(), Some(base.join("Forest").as_path()), "choosing it opens it again");

    // The list is kept between runs, including a project whose folder is gone since.
    let saved = harness.state().recent_projects_text();
    std::fs::remove_dir_all(base.join("Castle")).ok();
    let mut next = Editor::default();
    next.restore_recent_projects(&saved);
    assert_eq!(next.recent_projects_text(), saved);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn graphics_settings_change_the_shadow_maps_the_views_draw() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-graphics-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Graphics").click();
    harness.run();
    assert!(harness.query_by_label("Shadow Lights").is_some() && harness.query_by_label("Cascades").is_some(), "Graphics shows the shadow settings");
    harness.get_by_label("Resolution").click();
    harness.run();
    harness.get_by_label("4096 × 4096").click();
    harness.run();
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["graphics"]["shadowResolution"], 4096, "the choice went through project.settings.set into the file");
    assert_eq!(crate::project_settings::current(harness.state_mut()).graphics.shadows().resolution, 4096, "the views draw with it at once");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn import_settings_set_what_files_brought_in_start_with() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-import-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Import").click();
    harness.run();
    harness.get_by_label("Sharp Pixels").click();
    harness.run();
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["import"]["image"]["sharp"], true, "the choice went through project.settings.set into the file");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn project_settings_list_their_categories_on_the_left_physics_first() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-categories-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    let item = |harness: &Harness<'static, Editor>, name: &'static str| {
        harness
            .query_all(egui_kittest::kittest::By::new().predicate(move |n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name)))
            .next()
            .unwrap()
            .rect()
    };
    let (physics, input) = (item(&harness, "Physics"), item(&harness, "Input"));
    assert!(physics.top() < input.top(), "Physics comes first");
    assert!(physics.right() < harness.get_by_label("Physics in play mode").rect().left(), "the list is on the left of the settings");
    assert!(harness.query_by_label("Edit the Input Map").is_none(), "only the chosen category shows");
    harness.get_by_label("Input").click();
    harness.run();
    assert!(harness.query_by_label("Edit the Input Map").is_some() && harness.query_by_label("Physics in play mode").is_none(), "Input shows its own settings");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn layers_are_named_and_kept_apart_in_project_settings_and_objects_go_on_them_in_the_inspector() {
    use egui_kittest::kittest::{By, NodeT};
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-layers-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.query_all(By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Layers"))).next().unwrap().click();
    harness.run();
    let field = By::new().predicate(|n| n.role() == egui::accesskit::Role::TextInput && n.label().as_deref() == Some("Layer 3"));
    harness.query_all(field.clone()).next().unwrap().focus();
    harness.run();
    harness.query_all(field).next().unwrap().type_text("Ghosts");
    harness.run();
    let layers =
        |harness: &mut Harness<'static, Editor>| harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap()["settings"]["layers"].clone();
    assert!(layers(&mut harness)["names"].get("3").is_none(), "a name counts once the field is left");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(layers(&mut harness)["names"]["3"], "Ghosts");
    harness.get_by_label("Default meets Ghosts").click();
    harness.run();
    assert_eq!(layers(&mut harness)["apart"], json!([[0, 3]]), "unticked, the two layers do not meet");
    let other = harness.get_by_label("Ghosts meets Default").accesskit_node().toggled();
    assert_eq!(other, Some(egui::accesskit::Toggled::False), "and the other row says so too");

    let ground = {
        let scene = harness.state().session.scene();
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some("Ground")).unwrap()
    };
    harness.state_mut().select_only(Some(ground));
    harness.run();
    harness.query_all(By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some("Layer"))).next().unwrap().click();
    harness.run();
    harness.get_by_label("Ghosts").click();
    harness.run();
    assert_eq!(bayleaf_engine::scene::components::Layer::of(harness.state().session.scene(), ground), 3, "the choice went through scene.object.setLayer");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn f2_renames_a_file_in_its_own_tile_and_a_click_on_empty_space_clears_the_selection() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-rename-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().project.current = dir.join("materials");
    harness.run_steps(2);
    let tile = harness.get_by_label("ground, Material").rect();
    harness.get_by_label("ground, Material").click();
    harness.run();
    harness.key_press(egui::Key::F2);
    harness.run_steps(2);
    let field = harness.get_by_label("New name of ground.bmaterial");
    assert!(field.is_focused() && tile.contains_rect(field.rect().shrink(1.0)), "the name is typed in the file's own tile");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(dir.join("materials/ground.bmaterial").is_file(), "Escape keeps the old name");

    harness.get_by_label("ground, Material").click_secondary();
    harness.run();
    harness.query_all_by_label_contains("Rename").next().unwrap().click();
    harness.run_steps(2);
    // The name is selected without its extension, so typing replaces just the name.
    harness.get_by_label("New name of ground.bmaterial").type_text("Grass");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(dir.join("materials/Grass.bmaterial").is_file() && !dir.join("materials/ground.bmaterial").exists());

    harness.get_by_label("Grass, Material").click();
    harness.run();
    assert!(harness.state().project.selected.is_some());
    // The middle of the files area is empty: the few tiles sit at its top left.
    harness.get_by_label("Folder contents").click();
    harness.run();
    assert!(harness.state().project.selected.is_none(), "a click on empty space clears the selection");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hovering_a_pin_its_label_or_its_value_shows_the_type_it_carries() {
    let mut harness = graph_harness("script");
    {
        let open = harness.state().session.graph().map_or(0, |g| g.id);
        harness.state_mut().show_panel(crate::Panel::Graph(open));
    }
    // Beside On Start and On Update, not on them, and in view.
    let add = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "add", "position": [320, 120] }), None).unwrap()["node"].as_u64().unwrap();
    harness.run_steps(2);
    harness.get_by_label("Fit All").click();
    harness.run_steps(2);
    let pin = harness.get_by_label_contains(&format!("Input A (Number or Vector) of Add {add}")).rect();
    let value = harness.get_by_label(&format!("A of Add {add}")).rect();
    for at in [pin.center(), pin.center() + egui::vec2(24.0, 0.0), value.center()] {
        harness.hover_at(at);
        harness.run_steps(30);
        assert!(harness.query_all_by_label_contains("A: Number or Vector").next().is_some(), "hovering at {at:?} names the type");
        harness.hover_at(egui::pos2(1.0, 1.0));
        harness.run_steps(5);
    }
}

#[test]
fn the_script_panel_declares_variables_and_their_nodes_pick_one_from_a_list() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Variable").click();
    harness.run();
    harness.get_by_label("Number").click();
    harness.run();
    assert!(graph(&harness).variable("number").is_some(), "the menu declares a number variable");
    harness.get_by_label("Set number").click();
    harness.run();
    let set =
        graph(&harness).nodes.iter().find(|n| n.kind == "setVariable").map(|n| n.id).unwrap_or_else(|| panic!("Set places a node: {}", harness.state().status));
    assert_eq!(graph(&harness).value(set, "name").and_then(|v| v.as_str()), Some("number"));
    // Renaming the variable in the panel renames it on its nodes.
    harness.get_by_label("Name of variable number").focus();
    harness.run();
    harness.get_by_label("Name of variable number").type_text("s");
    harness.run();
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(graph(&harness).variable("numbers").is_some());
    assert_eq!(graph(&harness).value(set, "name").and_then(|v| v.as_str()), Some("numbers"), "the node follows the rename");
    // The node's name is a list of the script's variables, with a way to declare another.
    harness.get_by_label(&format!("Name of node {set}: numbers")).click();
    harness.run();
    harness.get_by_label("New Variable\u{2026}").click();
    harness.run();
    let fresh = graph(&harness).value(set, "name").and_then(|v| v.as_str()).map(str::to_owned).expect("a name");
    assert_ne!(fresh, "numbers");
    assert!(graph(&harness).variable(&fresh).is_some(), "the new name is declared");
    harness.get_by_label(&format!("Name of node {set}: {fresh}")).click();
    harness.run();
    harness.get_by_label("numbers").click();
    harness.run();
    assert_eq!(graph(&harness).value(set, "name").and_then(|v| v.as_str()), Some("numbers"), "choosing from the list sets it");
}

/// Drags the Project panel entry `from` onto the widget labelled `to`, in small steps.
fn drag_entry(harness: &mut Harness<'static, Editor>, from: &str, to: &str) {
    let start = harness.get_by_label(from).rect().center();
    let end = harness.get_by_label(to).rect().center();
    harness.hover_at(start);
    harness.drag_at(start);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(start + (end - start) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(end);
    harness.run();
}

#[test]
fn a_file_field_takes_a_dragged_file_of_its_kind_and_refuses_others() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-drop-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.md"), "Not a material.\n").unwrap();
    std::fs::write(dir.join("Rock.bmaterial"), material_text(Some([0.5, 0.45, 0.4]))).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    harness.run();
    harness.state_mut().dispatch(
        "scene.object.create",
        &json!({ "name": "Boulder", "components": { "mesh": { "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 } } }),
        None,
    );
    harness.run();
    harness.get_by_label("Boulder").click();
    harness.run();
    let material = |harness: &Harness<'static, Editor>| {
        let scene = harness.state().session.scene();
        let id = harness.state().selected.unwrap();
        scene.get::<bayleaf_engine::scene::components::Mesh>(id).unwrap().material.clone()
    };
    drag_entry(&mut harness, "notes, File", "Material");
    assert_eq!(material(&harness), "", "a file of another kind is refused");
    drag_entry(&mut harness, "Rock, Material", "Material");
    assert_eq!(material(&harness), "Rock.bmaterial", "a material dropped on the field is chosen");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_object_dragged_from_the_hierarchy_onto_a_script_field_fills_it_and_keeps_the_inspector() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-object-field-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let script = json!({ "format": "bayleaf.graph", "version": 1, "domain": "script", "nodes": [
        { "id": 1, "kind": "objectProperty", "position": [0.0, 0.0], "values": { "name": "target" } }] });
    let module = dir.join("follow.bscript");
    std::fs::write(&module, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let mut harness = harness();
    create_named(&mut harness, "Goal");
    let params = json!({ "name": "Follower", "components": { "scripts": [{ "module": module.to_string_lossy().replace('\\', "/") }] } });
    harness.state_mut().dispatch("scene.object.create", &params, None);
    harness.run();
    let follower = harness.state().selected.expect("the new object is selected");
    let target = |harness: &Harness<'static, Editor>| {
        let scripts = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(follower).unwrap().clone();
        scripts.0[0].properties.get("target").and_then(|v| v.text()).map(str::to_owned)
    };
    let from = harness.get_by_label("Goal").rect().center();
    let to = harness.get_by_label("Target").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
        assert_eq!(harness.state().selected, Some(follower), "the drag leaves the Inspector on the script's object");
    }
    harness.drop_at(to);
    harness.run();
    assert_eq!(target(&harness).as_deref(), Some("Goal"), "the dropped object fills the field");
    assert_eq!(harness.state().selected, Some(follower));
    assert_eq!(harness.state().session.scene().children(None).len(), 2, "nothing moved in the hierarchy");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dragging_a_script_property_from_its_default_keeps_going_and_reset_turns_on_and_off() {
    let mut harness = harness();
    let bob = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo/scripts/bob.bscript");
    let params = json!({ "name": "Bobber", "components": {
        "scripts": [{ "module": bob.to_string_lossy().replace('\\', "/") }] } });
    harness.state_mut().dispatch("scene.object.create", &params, None);
    harness.run();
    let height = |harness: &Harness<'static, Editor>| {
        let id = harness.state().selected.unwrap();
        let scripts = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(id).unwrap().clone();
        scripts.0[0].properties.get("height").and_then(|v| v.number())
    };
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Reset Height")).is_disabled(), "at its default, reset is off");
    let field = harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Height").rect().center();
    harness.hover_at(field);
    harness.drag_at(field);
    harness.run();
    let mut seen = Vec::new();
    for step in 1..=6 {
        harness.hover_at(field + egui::vec2(8.0 * step as f32, 0.0));
        harness.run();
        seen.push(height(&harness));
    }
    harness.drop_at(field + egui::vec2(48.0, 0.0));
    harness.run();
    let first = seen.iter().position(Option::is_some).expect("the drag changes the value");
    assert!(seen[first] < seen[5], "the drag keeps changing it after it leaves its default: {seen:?}");
    assert!(!egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Reset Height")).is_disabled(), "away from its default, reset is on");
    harness.get_by_label("Reset Height").click();
    harness.run();
    assert_eq!(height(&harness), None, "reset goes back to the default");
}

#[test]
fn a_component_folds_on_a_double_click_of_its_title_and_on_enter_and_says_whether_it_is_open() {
    // Frames as close as a real display's, so two clicks can be a double click.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(1440.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(64)
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.run();
    add_empty_object(&mut harness);
    let expanded = |harness: &Harness<'static, Editor>| egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Transform")).data().is_expanded();
    assert_eq!(expanded(&harness), Some(true), "open, and screen readers hear so");
    assert!(harness.query_by_label("Position").is_some());
    harness.get_by_label("Transform").click();
    harness.run();
    assert!(harness.query_by_label("Position").is_some(), "one click leaves it open");
    // Past the double-click time, so the next two clicks are a pair of their own.
    harness.run_steps(40);
    harness.get_by_label("Transform").click();
    harness.step();
    harness.get_by_label("Transform").click();
    harness.run();
    assert!(harness.query_by_label("Position").is_none(), "a double click folds it");
    assert_eq!(expanded(&harness), Some(false));
    harness.get_by_label("Transform").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Position").is_some(), "Enter on the title unfolds it");
    assert_eq!(expanded(&harness), Some(true));
}

#[test]
fn the_scale_link_keeps_proportions_is_a_toggle_by_keyboard_and_is_remembered() {
    use egui::accesskit::Toggled;
    let mut harness = harness();
    add_empty_object(&mut harness);
    let id = harness.state().selected.unwrap();
    harness
        .state_mut()
        .dispatch(
            "scene.component.set",
            &json!({ "id": id.to_hex(), "component": "transform", "value": { "position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 2, 4] } }),
            None,
        )
        .unwrap();
    harness.run();
    let toggled = |harness: &Harness<'static, Editor>| egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Keep Proportions")).toggled();
    assert_eq!(toggled(&harness), Some(Toggled::False), "a toggle, off at first");
    keep_for_review(&picture(&mut harness), "scale-link-off");
    harness.get_by_label("Keep Proportions").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run();
    assert_eq!(toggled(&harness), Some(Toggled::True), "Space turns it on, and screen readers hear it");
    // Away from it, as it shows while on.
    harness.get_by_label("Add Component").focus();
    harness.run();
    keep_for_review(&picture(&mut harness), "scale-link-on");
    assert!(harness.state().personalization.link_scale, "the editor keeps the choice");
    let mut again = Editor::default();
    again.restore_personalization(&harness.state().personalization_text());
    assert!(again.personalization.link_scale, "remembered with the editor's settings");

    // Dragging Scale's X changes Y and Z by the same factor.
    let field = harness.get_all_by_role_and_label(egui::accesskit::Role::SpinButton, "X").nth(2).unwrap().rect().center();
    harness.hover_at(field);
    harness.drag_at(field);
    harness.run();
    for step in 1..=4 {
        harness.hover_at(field + egui::vec2(10.0 * step as f32, 0.0));
        harness.run();
    }
    harness.drop_at(field + egui::vec2(40.0, 0.0));
    harness.run();
    let scale = harness.state().session.scene().get::<bayleaf_engine::scene::components::Transform>(id).unwrap().scale;
    assert!(scale[0] > 1.0, "the drag grew X: {scale:?}");
    assert!((scale[1] / scale[0] - 2.0).abs() < 1e-3 && (scale[2] / scale[0] - 4.0).abs() < 1e-3, "the proportions held: {scale:?}");
}

#[test]
fn dragging_a_number_field_to_the_window_edge_wraps_the_pointer_and_keeps_going() {
    let mut harness = harness();
    add_empty_object(&mut harness);
    let x = |harness: &Harness<'static, Editor>| {
        let id = harness.state().selected.unwrap();
        harness.state().session.scene().get::<bayleaf_engine::scene::components::Transform>(id).unwrap().position[0]
    };
    let jumps = |harness: &Harness<'static, Editor>| -> Vec<egui::Pos2> {
        let commands = harness.output().viewport_output.values().flat_map(|viewport| viewport.commands.iter());
        commands.filter_map(|command| if let egui::ViewportCommand::CursorPosition(at) = command { Some(*at) } else { None }).collect()
    };
    let field = harness.get_all_by_role_and_label(egui::accesskit::Role::SpinButton, "X").next().unwrap().rect().center();
    let edge = harness.ctx.viewport_rect().max.x - 1.0;
    harness.hover_at(field);
    harness.drag_at(field);
    harness.run();
    for step in 1..6 {
        harness.hover_at(egui::pos2(field.x + (edge - 20.0 - field.x) * step as f32 / 6.0, field.y));
        harness.run();
    }
    harness.hover_at(egui::pos2(edge, field.y));
    harness.step();
    let at_edge = x(&harness);
    let target = *jumps(&harness).first().expect("at the window's edge the pointer is moved");
    assert!(target.x < field.x, "the pointer goes to the opposite edge");
    harness.run();
    // The platform moves the pointer where it was asked to.
    harness.hover_at(target);
    harness.run();
    assert_eq!(x(&harness), at_edge, "the jump does not change the value");
    let on = target + egui::vec2(60.0, 0.0);
    harness.hover_at(on);
    harness.run();
    assert!(x(&harness) > at_edge, "the drag goes on past the edge: {at_edge} then {}", x(&harness));
    // Only the release, so this step's output is the frame that handles it.
    harness.event(egui::Event::PointerButton { pos: on, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
    harness.step();
    let back = jumps(&harness);
    assert!(back.iter().any(|at| at.distance(field) < 1.0), "letting go brings the pointer back to where the drag began: {back:?}");
    harness.run();
    let field_now = harness.get_all_by_role_and_label(egui::accesskit::Role::SpinButton, "X").next().unwrap().rect().center();
    harness.hover_at(field_now);
    harness.run();
    assert!(x(&harness) > at_edge, "the value stays where the drag left it");
}

#[test]
fn the_add_node_menu_opens_categories_on_a_click_and_keeps_its_size_while_searching() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Node").click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Find Object With").is_none(), "categories start closed");
    let before = harness.get_by_label("Search nodes").rect();
    harness.get_by_label("Find").click();
    harness.run();
    assert!(harness.query_by_label("Find Object With").is_some(), "a click opens the category");
    harness.get_by_label("Search nodes").focus();
    harness.run();
    harness.get_by_label("Search nodes").type_text("velo");
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Set Velocity").is_some(), "the search shows matches from closed categories too");
    assert!(harness.query_by_label("Find Object With").is_none(), "and only matches");
    let after = harness.get_by_label("Search nodes").rect();
    assert_eq!(before.width(), after.width(), "the popup keeps its width while the list narrows");
}

#[test]
fn the_project_panel_hides_file_extensions_until_the_preference_is_turned_off() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-extensions-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::write(dir.join("notes.md"), "A note.\n").unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    assert!(harness.query_by_label("notes, File").is_some(), "extensions are hidden by default");
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run();
    harness.get_by_label("Preferences").click();
    harness.run();
    // Below the editor's own preferences (themes, accent colours), so brought into view first.
    harness.get_by_label("Hide file extensions").scroll_to_me();
    harness.run();
    harness.get_by_label("Hide file extensions").click();
    harness.run_steps(2);
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["editor"]["hideExtensions"], false, "the preference is kept in the project file");
    assert!(harness.query_by_label("notes.md, File").is_some(), "names show their extensions again");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_menu_path_is_typed_in_the_script_panel_and_kept_while_it_does_not_read_right_yet() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Menu path in Add Component").focus();
    harness.run();
    harness.get_by_label("Menu path in Add Component").type_text("Light/");
    harness.run();
    assert_eq!(graph(&harness).menu, "", "a trailing / is not a path yet");
    assert!(harness.query_by_label_contains("Not set:").is_some(), "the reason shows under the field");
    harness.get_by_label("Menu path in Add Component").type_text("Flicker");
    harness.run();
    assert_eq!(graph(&harness).menu, "Light/Flicker", "what is typed is kept and set once it reads right");
    assert!(harness.query_by_label_contains("Not set:").is_none());
}

#[test]
fn a_search_node_picks_a_component_from_a_list_or_takes_a_dragged_script() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-search-kind-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("seeker.bscript") }), None);
    let node = editor.dispatch("graph.node.add", &json!({ "kind": "findWith", "position": [40, 220] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    editor.project.rescan_soon();
    harness.run_steps(2);
    let kind = |harness: &Harness<'static, Editor>| graph(harness).value(node, "kind").and_then(|v| v.as_str()).map(str::to_owned);
    harness.get_by_label_contains(&format!("Component, Tag or Script of node {node}:")).click();
    harness.run();
    harness.get_by_label("Mesh").click();
    harness.run();
    assert_eq!(kind(&harness).as_deref(), Some("Mesh"), "a component chosen from the list");
    drag_entry(&mut harness, "seeker, Visual Script", &format!("Component, Tag or Script of node {node}: Mesh"));
    assert_eq!(kind(&harness).as_deref(), Some("Seeker"), "a dragged script is looked for by its name");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn get_component_shows_the_chosen_components_fields_as_pins_and_drops_links_to_fields_it_loses() {
    let mut harness = graph_harness("script");
    let editor = harness.state_mut();
    let get = editor.dispatch("graph.node.add", &json!({ "kind": "getComponent", "position": [40, 260] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    let log = editor.dispatch("graph.node.add", &json!({ "kind": "log", "position": [320, 260] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    editor.dispatch("graph.link.add", &json!({ "from": { "node": get, "pin": "intensity" }, "to": { "node": log, "pin": "value" } }), None).unwrap();
    harness.run();
    assert!(harness.query_by_label_contains(&format!("Output Intensity (Number) of Get Component {get}")).is_some(), "a Point Light's fields at first");
    harness.get_by_label_contains(&format!("Component of node {get}:")).click();
    harness.run();
    harness.get_by_label("Camera").click();
    harness.run();
    assert!(harness.query_by_label_contains(&format!("Output Field of View (Number) of Get Component {get}")).is_some(), "the Camera's fields now");
    assert!(harness.query_by_label_contains(&format!("Output Intensity (Number) of Get Component {get}")).is_none());
    assert!(graph(&harness).links.is_empty(), "the link to a field the node lost is gone");
}

#[test]
fn a_script_is_chosen_as_a_component_from_the_list_or_by_dragging_and_its_properties_become_pins() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-script-component-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let property = editor.dispatch("graph.node.add", &json!({ "kind": "property", "position": [40, 420] }), None).unwrap()["node"].clone();
    editor.dispatch("graph.node.set", &json!({ "node": property, "name": "name", "value": "speed" }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("bob.bscript") }), None);
    let read = editor.dispatch("graph.node.add", &json!({ "kind": "tryGetComponent", "position": [300, 20] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    let get = editor.dispatch("graph.node.add", &json!({ "kind": "getComponent", "position": [300, 300] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    editor.project.rescan_soon();
    harness.run_steps(2);

    harness.get_by_label_contains(&format!("Component of node {read}:")).click();
    harness.run();
    // Scripts follow the components in the list, below its fold.
    harness.get_by_label("Bob").scroll_to_me();
    harness.run();
    harness.get_by_label("Bob").click();
    harness.run();
    assert_eq!(graph(&harness).value(read, "component").and_then(|v| v.as_str()), Some("Bob"));
    assert_eq!(graph(&harness).value(read, "fields"), Some(&json!(["speed"])), "the node keeps the script's properties");
    assert!(harness.query_by_label_contains(&format!("Output Speed (Number) of Try Get Component {read}")).is_some(), "they are its pins");

    drag_entry(&mut harness, "bob, Visual Script", &format!("Component of node {get}: Point Light"));
    assert_eq!(graph(&harness).value(get, "component").and_then(|v| v.as_str()), Some("Bob"), "a dragged script is chosen too");
    assert!(harness.query_by_label_contains(&format!("Output Speed (Number) of Get Component {get}")).is_some());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn nodes_naming_a_script_follow_its_properties_when_the_script_changes() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-script-refresh-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // Bob declares speed.
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let property = editor.dispatch("graph.node.add", &json!({ "kind": "property", "position": [40, 420] }), None).unwrap()["node"].clone();
    editor.dispatch("graph.node.set", &json!({ "node": property, "name": "name", "value": "speed" }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("bob.bscript") }), None);
    // Another script reads Bob's speed.
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let read = editor.dispatch("graph.node.add", &json!({ "kind": "tryGetComponent", "position": [300, 20] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    editor.dispatch("graph.node.set", &json!({ "node": read, "name": "component", "value": "Bob" }), None).unwrap();
    editor.dispatch("graph.node.set", &json!({ "node": read, "name": "fields", "value": ["speed"] }), None).unwrap();
    let log = editor.dispatch("graph.node.add", &json!({ "kind": "log", "position": [600, 20] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    editor.dispatch("graph.link.add", &json!({ "from": { "node": read, "pin": "speed" }, "to": { "node": log, "pin": "value" } }), None).unwrap();
    editor.project.rescan_soon();
    harness.run_steps(2);
    assert_eq!(graph(&harness).value(read, "fields"), Some(&json!(["speed"])), "nothing changes while the script does not");

    // Bob's speed becomes pace, and it gains height.
    let file = dir.join("bob.bscript");
    let mut bob: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for node in bob["nodes"].as_array_mut().unwrap() {
        if node["kind"] == "property" {
            node["values"]["name"] = json!("pace");
        }
    }
    bob["nodes"].as_array_mut().unwrap().push(json!({ "id": 99, "kind": "property", "position": [0, 0], "values": { "name": "height" } }));
    std::fs::write(&file, bob.to_string()).unwrap();
    harness.run_steps(2);

    let fields = graph(&harness).value(read, "fields").cloned().unwrap();
    let names: Vec<&str> = fields.as_array().unwrap().iter().filter_map(serde_json::Value::as_str).collect();
    assert!(names.contains(&"pace") && names.contains(&"height") && !names.contains(&"speed"), "the node follows the script: {names:?}");
    assert!(harness.query_by_label_contains(&format!("Output Height (Number) of Try Get Component {read}")).is_some(), "its pins too");
    assert!(graph(&harness).links.is_empty(), "the link from the property the script dropped is gone");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_unlinked_text_input_is_typed_in_the_node() {
    let mut harness = graph_harness("script");
    let join =
        harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "joinText", "position": [300, 260] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    harness.run();
    let field = format!("A of Join Text {join}");
    harness.get_by_label(&field).focus();
    harness.run();
    harness.get_by_label(&field).type_text("Score: ");
    harness.run();
    assert_eq!(graph(&harness).value(join, "a").and_then(|v| v.as_str()), Some("Score: "));
    assert!(harness.query_by_label_contains(&format!("Output Result (Text) of Join Text {join}")).is_some(), "the output says it carries text");
}

#[test]
fn a_tab_maximises_its_panel_and_restores_the_layout() {
    // Frames of 1/60 s, so two clicks a few frames apart make a double-click.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(1440.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.run();
    assert!(harness.query_by_label("Hierarchy").is_some());
    harness.get_by_label("Inspector").click_secondary();
    harness.run();
    harness.get_by_label("Maximise").click();
    harness.run_steps(2);
    assert_eq!(harness.state().maximized, Some(crate::Panel::Inspector));
    assert!(harness.query_by_label("Hierarchy").is_none(), "only the maximised panel shows");
    assert!(harness.query_by_label("Inspector").is_some());
    // A double-click on the tab restores the layout.
    let tab = harness.get_by_label("Inspector").rect().center();
    harness.hover_at(tab);
    // Half a second, so the menu click before does not make this a triple-click.
    harness.run_steps(30);
    for pressed in [true, false, true, false] {
        harness.event(egui::Event::PointerButton { pos: tab, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        harness.step();
    }
    harness.run();
    harness.run_steps(2);
    assert_eq!(harness.state().maximized, None);
    assert!(harness.query_by_label("Hierarchy").is_some(), "the layout is back as it was");
}

#[test]
fn dragging_an_object_onto_a_folder_makes_a_prefab_there() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-drag-prefab-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("things")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    create_named(&mut harness, "Crate");
    drag_entry(&mut harness, "Crate", "things, Folder");
    assert!(dir.join("things").join("Crate.bprefab").is_file(), "the object became a prefab in the folder");
    let crate_id = harness.state().selected.unwrap();
    assert!(harness.state().session.scene().get::<bayleaf_engine::scene::components::Prefab>(crate_id).is_some(), "and is linked to it");
    // The panel now shows the folder; its free space takes the next one. Linked to a prefab, the
    // object's row says so.
    drag_entry(&mut harness, "Crate prefab", "Folder contents");
    assert!(dir.join("things").join("Crate 2.bprefab").is_file(), "a second one does not overwrite the first");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn text_and_object_variables_are_added_in_the_panel_with_their_own_start_values() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Variable").click();
    harness.run();
    harness.get_by_label("Text").click();
    harness.run();
    let declared = |harness: &Harness<'static, Editor>, name: &str| graph(harness).variable(name).map(|v| (v.ty, v.start.clone()));
    assert_eq!(declared(&harness, "text"), Some((bayleaf_engine::graph::VariableType::Text, json!(""))));
    harness.get_by_label("Start of text").focus();
    harness.run();
    harness.get_by_label("Start of text").type_text("Ready");
    harness.run();
    assert_eq!(declared(&harness, "text").map(|(_, start)| start), Some(json!("Ready")), "the start is typed in the panel");
    harness.get_by_label("Set text").click();
    harness.run();
    assert!(
        graph(&harness)
            .nodes
            .iter()
            .any(|n| n.kind == "setVariable" && bayleaf_engine::script::visual::item_type(n) == bayleaf_engine::graph::VariableType::Text),
        "Set places a Set Variable node holding text"
    );

    harness.get_by_label("Add Variable").click();
    harness.run();
    // "Object" is also the menu bar's Object menu: take the entry in the Add Variable menu below it.
    harness.query_all_by_label("Object").find(|n| n.rect().top() > 60.0).expect("the Object entry").click();
    harness.run();
    assert_eq!(declared(&harness, "object"), Some((bayleaf_engine::graph::VariableType::Object, serde_json::Value::Null)), "an object starts as none");
}

#[test]
fn whole_number_variables_and_pins_say_what_they_carry() {
    let mut harness = graph_harness("script");
    let whole = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "wholeNumber", "position": [300, 260] }), None).unwrap()["node"]
        .as_u64()
        .unwrap() as u32;
    harness.run();
    assert!(harness.query_by_label_contains(&format!("Output Result (Whole Number) of Whole Number {whole}")).is_some());
    harness.get_by_label("Add Variable").click();
    harness.run();
    harness.query_all_by_label("Whole Number").find(|n| n.rect().top() > 60.0 && n.rect().width() < 400.0).expect("the menu entry").click();
    harness.run();
    let declared = graph(&harness).variable("whole").map(|v| (v.ty, v.start.clone()));
    assert_eq!(declared, Some((bayleaf_engine::graph::VariableType::WholeNumber, json!(0))));
}

#[test]
fn a_scene_file_is_dragged_onto_a_load_scene_node() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-scene-node-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("level.bscene") }), None);
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    let load =
        harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "loadScene", "position": [320, 260] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    harness.run_steps(2);
    drag_entry(&mut harness, "level, Scene", &format!("Scene File of node {load}"));
    assert_eq!(graph(&harness).value(load, "scene").and_then(|v| v.as_str()), Some("level.bscene"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_prefab_variable_starts_at_a_prefab_of_the_project_and_refuses_other_files() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-file-variable-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("level.bscene") }), None);
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Goblin" }), None);
    let goblin = harness.state().session.scene().children(None)[0];
    harness.state_mut().dispatch("scene.prefab.create", &json!({ "id": goblin, "path": dir.join("goblin.bprefab") }), None);
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    harness.state_mut().dispatch("graph.variable.add", &json!({ "name": "enemy", "type": "prefab" }), None);
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let start = |harness: &Harness<'static, Editor>| graph(harness).variable("enemy").map(|v| v.start.clone());
    assert_eq!(start(&harness), Some(json!("")), "a prefab variable starts as none");
    // A scene is no prefab: dropped there, it changes nothing.
    drag_entry(&mut harness, "level, Scene", "Start of enemy");
    assert_eq!(start(&harness), Some(json!("")));
    drag_entry(&mut harness, "goblin, Prefab", "Start of enemy");
    assert_eq!(start(&harness), Some(json!("goblin.bprefab")), "a prefab dragged from the Project panel");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn interface_value_nodes_read_and_set_text_or_a_number_as_the_element_they_name_holds() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-type-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "children": [
            { "kind": "text", "name": "Title", "text": "Who?" },
            { "kind": "slider", "name": "Volume", "max": 1.0 }
        ] }
    });
    harness.state_mut().dispatch("ui.layout.set", &json!({ "path": "form.bui", "layout": layout }), None).unwrap();
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    let add = |harness: &mut Harness<'static, Editor>, kind: &str| {
        harness.state_mut().dispatch("graph.node.add", &json!({ "kind": kind, "position": [40, 40] }), None).unwrap()["node"].as_u64().unwrap() as u32
    };
    let (read, set) = (add(&mut harness, "interfaceValue"), add(&mut harness, "setInterfaceValue"));
    for node in [read, set] {
        harness.state_mut().dispatch("graph.node.set", &json!({ "node": node, "name": "element", "value": "Title" }), None).unwrap();
    }
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let type_of = |harness: &Harness<'static, Editor>, node: u32| graph(harness).node(node).and_then(|n| n.values.get("type").cloned());
    assert_eq!(type_of(&harness, read), Some(json!("Text")), "a text element's text is read");
    assert_eq!(type_of(&harness, set), Some(json!("Text")));
    // The text pins link as text does.
    let link = json!({ "from": { "node": read, "pin": "text" }, "to": { "node": set, "pin": "text" } });
    assert!(harness.state_mut().dispatch("graph.link.add", &link, None).is_some(), "{}", harness.state().status);

    // Named a slider, the reading node holds a number again, and the text link no longer fits.
    harness.state_mut().dispatch("graph.node.set", &json!({ "node": read, "name": "element", "value": "Volume" }), None).unwrap();
    harness.run_steps(3);
    assert_eq!(type_of(&harness, read), Some(json!("Number")));
    assert!(graph(&harness).links.is_empty(), "a link from its text pin went with it");
    // An element no layout has keeps the type chosen.
    harness.state_mut().dispatch("graph.node.set", &json!({ "node": set, "name": "element", "value": "Nowhere" }), None).unwrap();
    harness.run_steps(3);
    assert_eq!(type_of(&harness, set), Some(json!("Text")));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_enum_value_node_picks_an_enum_of_the_project_then_a_name_or_its_flags() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-enum-value-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("level.bscene") }), None);
    harness.state_mut().dispatch("enum.set", &json!({ "path": "Elements.benum", "values": ["Fire", "Ice", "Poison"] }), None).unwrap();
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    let node =
        harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "enumValue", "position": [40, 40] }), None).unwrap()["node"].as_u64().unwrap() as u32;
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let setting = |harness: &Harness<'static, Editor>, name: &str| graph(harness).node(node).and_then(|n| n.values.get(name).cloned());
    let choose = |harness: &mut Harness<'static, Editor>, field: &str, choice: &str| {
        harness.get_by_label_contains(&format!("{field} of node {node}:")).click();
        harness.run();
        harness.get_by_label(choice).click();
        harness.run_steps(2);
    };

    choose(&mut harness, "Enum", "Elements.benum");
    assert_eq!(setting(&harness, "enum"), Some(json!("Elements.benum")));
    choose(&mut harness, "Name", "Poison");
    assert_eq!(setting(&harness, "value").and_then(|v| v.as_f64()), Some(2.0), "a name keeps its place");

    // Once the enum is flags, the names are ticked and their bits added up; the list stays open.
    harness.state_mut().dispatch("enum.set", &json!({ "path": "Elements.benum", "values": ["Fire", "Ice", "Poison"], "flags": true }), None).unwrap();
    harness.run_steps(2);
    let (fire, ice) = (bayleaf_engine::scene::enums::flag_bit(0).unwrap(), bayleaf_engine::scene::enums::flag_bit(1).unwrap());
    let held = 2 | fire;
    choose(&mut harness, "Name", "Fire");
    assert_eq!(setting(&harness, "value").and_then(|v| v.as_f64()), Some(held as f64), "a ticked flag adds its bit");
    harness.get_by_label("Ice").click();
    harness.run_steps(2);
    assert_eq!(setting(&harness, "value").and_then(|v| v.as_f64()), Some((held ^ ice) as f64), "ticking another flips its bit, leaving the rest");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn split_into_streamed_areas_asks_with_a_form_that_takes_the_keyboard() {
    let mut harness = harness();
    let base = std::env::temp_dir().join(format!("bayleaf-ui-split-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": base.join("World") }), None);
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Tree" }), None);
    harness.run();
    // The menu bar's Object, above the panels' own.
    harness.query_all_by_label("Object").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    harness.run();
    harness.query_all_by_label_contains("Split into Streamed Areas…").next().unwrap().click();
    harness.run();
    let size = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Cell Size");
    assert!(size.is_focused(), "the first field takes focus");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Cell Size").type_text("wide");
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Split into Streamed Areas").click();
    harness.run();
    assert!(harness.query_by_label_contains("Cell Size must be a number").is_some(), "the form says what is wrong and stays");
    assert!(harness.state().session.scene().children(None).iter().all(|id| harness.state().session.scene().name(*id) != Some("Streamed World")));

    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Cell Size").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Cell Size").type_text("50");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        harness.query_by_role_and_label(egui::accesskit::Role::TextInput, "Cell Size").is_none(),
        "the form closes once it ran: {}",
        harness.state().status
    );
    let scene = harness.state().session.scene();
    assert!(scene.children(None).iter().any(|id| scene.name(*id) == Some("Streamed World")), "the split happened");
    assert!(base.join("World/cells").is_dir());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn the_pseudo_language_marks_menus_tabs_cards_and_command_labels() {
    // Text the pseudo language marks went through translation; plain English did not. The marks
    // (U+27E6, U+27E7) need a math face that only a craft-fonts build embeds.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(1440.0, 900.0))
        .allow_missing_glyphs()
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.state_mut().set_language("pseudo");
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Box" }), None);
    harness.run();
    assert!(harness.query_by_label("⟦File⟧").is_some(), "top menus");
    assert!(harness.query_by_label_contains(": done⟧").is_some(), "messages built while running: {}", harness.state().status);
    assert!(harness.query_by_label("⟦Hierarchy⟧").is_some(), "panel tabs");
    harness.get_by_label("Box").click();
    harness.run();
    assert!(harness.query_by_label("⟦Transform⟧").is_some(), "component cards");
    harness.get_by_label("⟦Object⟧").click();
    harness.run();
    harness.query_all_by_label_contains("⟦Split into Streamed Areas…⟧").next().expect("command labels in menus").click();
    harness.run();
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::TextInput, "⟦Cell Size⟧").is_some(), "form fields");
    assert!(crate::i18n::looked_up().contains("Inspector"));

    // The engine's own words go through translation as well, with what they hold kept; agents and
    // the command line still read the English.
    harness.state_mut().dispatch("play.start", &serde_json::Value::Null, None);
    harness.step();
    let started = harness.state().session.console().iter().find(|l| l.text.starts_with("Play mode started")).cloned().expect("play says it started");
    let shown = crate::i18n::said(started.message.as_ref().expect("worded by the engine"));
    assert!(shown.starts_with("⟦Play mode started") && shown.contains("0 of 0"), "{shown}");
    harness.state_mut().dispatch("play.stop", &serde_json::Value::Null, None);
    harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None);
    assert!(harness.state().status.contains("⟦the scene has no file yet; use Save Scene As⟧"), "a worded failure: {}", harness.state().status);

    // Back in English, and an unknown language is English too.
    harness.key_press(egui::Key::Escape);
    harness.state_mut().set_language("xx-unknown");
    harness.run();
    assert!(harness.query_by_label("File").is_some() && harness.query_by_label("⟦File⟧").is_none());
}

/// Drags with the left button from `from` to `to` in a few steps.
fn left_drag(harness: &mut Harness<'static, Editor>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
}

#[test]
fn a_dragged_node_keeps_up_with_the_pointer_when_zoomed_and_delete_removes_it() {
    let mut harness = graph_harness("script");
    let log = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 40] }), None).unwrap()["node"].as_u64().unwrap();
    harness.run();
    harness.get_by_label("Fit All").click();
    harness.run();
    // Zoomed in, a canvas unit is bigger than a screen pixel.
    harness.get_by_label_contains("On Start node 1").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    harness.run();
    let name = format!("Log node {log}");
    let before = harness.get_by_label_contains(&name).rect();
    let from = before.left_center() + egui::vec2(12.0, 0.0);
    left_drag(&mut harness, from, from + egui::vec2(60.0, 30.0));
    let after = harness.get_by_label_contains(&name).rect();
    let moved = after.min - before.min;
    assert!((moved - egui::vec2(60.0, 30.0)).length() < 1.5, "the node moved as far as the pointer: {moved:?}");

    // The dragged node has the keyboard: Delete removes it, not a scene object.
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert!(graph(&harness).node(log as u32).is_none(), "{}", harness.state().status);
}

#[test]
fn the_left_button_on_the_background_selects_a_box_and_the_right_one_pans_even_over_a_node() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 40] }), None);
    harness.run();
    harness.get_by_label("Fit All").click();
    harness.run();

    // The right button held over a node moves the view, not the node.
    let positions = |h: &Harness<'static, Editor>| graph(h).nodes.iter().map(|n| n.position).collect::<Vec<_>>();
    let before = positions(&harness);
    let title = harness.get_by_label_contains("On Start node 1").rect();
    let from = title.left_center() + egui::vec2(12.0, 0.0);
    let to = from + egui::vec2(-50.0, 40.0);
    harness.hover_at(from);
    harness.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE });
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Secondary, pressed: false, modifiers: egui::Modifiers::NONE });
    harness.run();
    assert_eq!(positions(&harness), before, "no node moved");
    let panned = harness.get_by_label_contains("On Start node 1").rect().min - title.min;
    assert!((panned - (to - from)).length() < 1.5, "the canvas followed the pointer: {panned:?}");

    // A box over the whole canvas selects every node; Delete then removes them.
    harness.get_by_label("Fit All").click();
    harness.run();
    let canvas = harness.get_by_label("Graph canvas").rect();
    left_drag(&mut harness, canvas.left_top() + egui::vec2(4.0, 4.0), canvas.right_bottom() - egui::vec2(4.0, 4.0));
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert!(graph(&harness).nodes.is_empty(), "every node was in the box: {}", harness.state().status);
}

#[test]
fn a_whole_number_variable_does_not_widen_the_script_panel() {
    let mut harness = graph_harness("script");
    let canvas = harness.get_by_label("Graph canvas").rect();
    harness.get_by_label("Add Variable").click();
    harness.run();
    harness.get_by_label("Whole Number").click();
    harness.run_steps(10);
    assert!(graph(&harness).variable("whole").is_some());
    assert_eq!(harness.get_by_label("Graph canvas").rect().left(), canvas.left(), "the panel beside the canvas kept its width");
}

#[test]
fn a_typed_property_is_added_in_the_panel_and_edited_with_its_own_field_in_the_inspector() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-typed-property-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    harness.run();
    harness.get_by_label("Add Property").click();
    harness.run();
    harness.get_by_label("Text").click();
    harness.run();
    let declared = graph(&harness).property("label").cloned();
    assert_eq!(declared.map(|p| p.ty), Some(bayleaf_engine::graph::VariableType::Text), "Add Property > Text declares a text property");
    // Get and Set place a node that reads it and one that sets it.
    harness.get_by_label("Get property label").click();
    harness.run();
    harness.get_by_label("Set property label").click();
    harness.run();
    let kinds: Vec<(String, bayleaf_engine::graph::VariableType)> = graph(&harness)
        .nodes
        .iter()
        .filter(|n| n.values.get("name") == Some(&json!("label")))
        .map(|n| (n.kind.clone(), bayleaf_engine::script::visual::item_type(n)))
        .collect();
    assert!(
        kinds.contains(&("property".to_owned(), bayleaf_engine::graph::VariableType::Text))
            && kinds.contains(&("setProperty".to_owned(), bayleaf_engine::graph::VariableType::Text)),
        "{kinds:?}"
    );
    // The default is edited in the panel.
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Start of label").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Start of label").type_text("Open");
    harness.run();
    assert_eq!(graph(&harness).property("label").map(|p| p.default.clone()), Some(json!("Open")));
    harness.state_mut().dispatch("graph.save", &json!({ "path": dir.join("sign.bscript") }), None);

    // An object with the script shows the property as a text field.
    let editor = harness.state_mut();
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Sign" }), None).unwrap()["id"].as_str().map(str::to_owned).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.dispatch("scene.script.add", &json!({ "id": id, "module": "sign.bscript" }), None);
    editor.select_only(Some(id));
    harness.run();
    let field = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Label");
    field.click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Label").type_text("Shop");
    harness.run();
    let scripts = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(id).cloned().unwrap();
    assert_eq!(
        scripts.0[0].properties.get("label").and_then(|v| v.text()),
        Some("OpenShop"),
        "the field starts at the panel's default, and the typed text is the object's value"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn functions_are_added_given_inputs_and_called_from_the_script_panel() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Function").click();
    harness.run();
    let g = graph(&harness);
    assert_eq!(g.functions.len(), 1, "Add Function declares one");
    let name = g.functions[0].name.clone();
    let start = g.nodes.iter().find(|n| n.kind == "functionStart").map(|n| n.id).expect("and places its Function node");
    assert!(g.nodes.iter().any(|n| n.kind == "functionReturn"), "and its Return node");

    harness.get_by_label("Add Input").click();
    harness.run();
    harness.get_by_label("Whole Number").click();
    harness.run();
    let g = graph(&harness);
    assert_eq!(g.function(&name).unwrap().inputs.len(), 1);
    assert_eq!(g.value(start, "inputs"), Some(&json!(["input:whole"])), "the Function node follows");
    harness.get_by_label("Fit All").click();
    harness.run();
    assert!(harness.query_by_label_contains(&format!("Output Input (Whole Number) of Function {start}")).is_some(), "as a pin");

    harness.get_by_label(&format!("Call {name}")).click();
    harness.run();
    let call = graph(&harness).nodes.iter().find(|n| n.kind == "callFunction").map(|n| n.id).expect("Call places a Call Function node");
    assert_eq!(graph(&harness).value(call, "inputs"), Some(&json!(["input:whole"])));
    harness.get_by_label(&format!("Remove input from {name}")).click();
    harness.run();
    assert_eq!(graph(&harness).value(call, "inputs"), Some(&json!([])), "removing the input takes the pin off every node");
    assert!(harness.query_by_label_contains("this visual script compiles").is_some(), "{}", harness.state().status);
}

#[test]
fn new_project_asks_for_a_place_a_starting_point_and_modules_in_its_own_window() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-new-project-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("My Game")).unwrap();
    std::fs::write(dir.join("My Game").join("taken.txt"), "here first").unwrap();
    let mut harness = harness();
    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("New Project…").next().expect("File > New Project").click();
    harness.run_steps(3);
    let name = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Name");
    assert!(name.is_focused(), "the name field takes the keyboard");
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Location").focus();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Location").type_text(&dir.display().to_string());
    harness.run_steps(2);

    // Presets are tiles; the details beside them say what the chosen one is. Empty has no sample game.
    harness.get_by_role_and_label(egui::accesskit::Role::RadioButton, "Empty").click();
    harness.run();
    assert!(harness.query_by_label_contains("A scene with only a camera").is_some(), "the details describe the chosen preset");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Add a sample game")).is_disabled(), "Empty offers no sample");

    // A preset ticks its modules; its sample is added, and one more module is ticked by hand on the Modules tab.
    harness.get_by_role_and_label(egui::accesskit::Role::RadioButton, "2D Game").click();
    harness.run();
    harness.get_by_label("Add a sample game").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Modules").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "World Streaming").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "World Streaming").click();
    harness.run();
    assert!(harness.query_by_label("On for this project").is_some(), "the details show the module just ticked, and that it is on");

    // A click on the empty part of a module's tile, beside its box, shows it without ticking it.
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "3D Physics").scroll_to_me();
    harness.run();
    let beside = {
        let rect = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "3D Physics").rect();
        egui::pos2(rect.right() + 40.0, rect.center().y)
    };
    harness.hover_at(beside);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos: beside, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
    }
    harness.run();
    assert!(harness.query_by_label("Off for this project").is_some(), "the details show the module clicked, and that it is off");
    let ticked = egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "3D Physics")).toggled();
    assert_eq!(ticked, Some(egui::accesskit::Toggled::False), "the click does not tick it");

    keep_for_review(&picture(&mut harness), "new-project");

    // A folder that is taken is refused, and the window stays to say why.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Create").click();
    harness.run_steps(2);
    assert!(harness.state().new_project_window.is_some(), "the window stays");
    assert!(harness.query_all_by_label_contains("not empty").next().is_some(), "and says why");

    std::fs::remove_dir_all(dir.join("My Game")).unwrap();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Create").click();
    harness.run_steps(2);
    assert!(harness.state().new_project_window.is_none(), "making the project closes the window: {}", harness.state().status);
    let project = bayleaf_engine::project_cmds::project_file_in(&dir.join("My Game")).expect("the project is made in its own folder");
    let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(project).unwrap()).unwrap();
    assert_eq!(
        file["modules"],
        json!(["render2d", "lights2d", "tilemap", "animation2d", "physics2d", "audio", "gameplay", "streaming"]),
        "with the starting point's modules and the one ticked by hand"
    );
    let scene = harness.state().session.scene();
    let flat = scene.world_matrices().into_iter().filter_map(|(id, _)| scene.component(id, "camera").ok()).any(|c| c["projection"] == "orthographic");
    assert!(flat, "the 2D starting point opens its flat scene");
    let opened = harness.state().session.scene_path().map(|p| p.to_path_buf()).unwrap_or_default();
    assert!(opened.ends_with(std::path::Path::new("sample").join("sample.bscene")), "the sample game's scene opens first: {}", opened.display());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn export_game_opens_its_own_window_that_checks_the_project_for_the_chosen_mode() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-export-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Game") }), None);
    harness.run();
    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("Export Game…").next().expect("File > Export Game").click();
    harness.run_steps(3);
    harness.query_all_by_label_contains("Check").next().expect("the Check tab, first of what names Check").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("How each script would run").is_some(), "the Check tab lists the check's findings and scripts");

    // Native says plainly what it gives up; a project with an error cannot export, and says why.
    std::fs::remove_file(dir.join("Game").join("scenes").join("main.bscene")).unwrap();
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Scripts").click();
    harness.run_steps(2);
    harness.query_all_by_label_contains("Native").next().expect("the modes").click();
    harness.run_steps(3);
    let tab = harness.query_all_by_label_contains("Check: ").next().expect("the Check tab says how many errors it found");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&tab).label().is_some_and(|l| l.contains("error")), "in words");
    tab.click();
    harness.run_steps(2);
    assert!(harness.query_all_by_label_contains("Warning: Native scripts run with no sandbox").next().is_some(), "warnings are named as warnings");
    assert!(harness.query_all_by_label_contains("Error: The start scene").next().is_some(), "errors are named as errors, not only coloured");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Export").click();
    harness.run_steps(2);
    assert!(harness.query_all_by_label_contains("xported").next().is_none(), "nothing exports while the check finds errors");
    let platform = bayleaf_engine::export::Platform::current();
    let chosen = bayleaf_engine::export::chosen_mode(&harness.state().session, platform);
    assert_eq!(chosen, bayleaf_engine::export::ScriptMode::Native, "the choice is kept in the project's settings for this system");

    harness.get_by_label("Close").click();
    harness.run_steps(2);
    assert!(harness.state().export_window.is_none(), "Close closes the window");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn ctrl_s_saves_the_graph_while_it_is_in_use_and_the_scene_otherwise() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-ctrl-s-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = graph_harness("script");
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("level.bscene") }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("mover.bscript") }), None);
    editor.dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 40] }), None);
    editor.dispatch("scene.object.create", &json!({ "name": "Box" }), None);
    harness.run();
    let dirty = |h: &Harness<'static, Editor>| (h.state().session.graph().is_some_and(|g| g.dirty), h.state().session.is_dirty());
    assert_eq!(dirty(&harness), (true, true));

    // In use: a click on the graph's canvas, then Ctrl+S saves the graph and not the scene.
    let canvas = harness.get_by_label("Graph canvas").rect();
    let spot = canvas.right_bottom() - egui::vec2(20.0, 20.0);
    harness.hover_at(spot);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos: spot, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        harness.run();
    }
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    harness.run();
    assert_eq!(dirty(&harness), (false, true), "the graph was saved, the scene left as it is");

    // After a click in the hierarchy, Ctrl+S saves the scene.
    harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "log", "position": [300, 200] }), None);
    harness.get_by_label("Box").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    harness.run();
    assert_eq!(dirty(&harness), (true, false), "the scene was saved, the graph left as it is");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_scene_heads_the_hierarchy_takes_dropped_objects_to_the_top_and_shows_in_the_inspector() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-scene-row-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    assert!(harness.query_by_label("Untitled scene").is_some(), "an unsaved scene is Untitled");
    create_named(&mut harness, "Parent");
    create_named(&mut harness, "Child");
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("castle.bscene") }), None);
    harness.run();
    let scene_row = || "castle scene";
    assert!(harness.query_by_label(scene_row()).is_some(), "the scene's row is named after its file");

    // Child goes under Parent, then is dropped on the scene's row: back to the top.
    let editor = harness.state_mut();
    let ids: Vec<_> = editor.session.scene().children(None).to_vec();
    editor.dispatch("scene.object.reparent", &json!({ "id": ids[1], "parent": ids[0] }), None);
    harness.run();
    assert_eq!(harness.state().session.scene().children(None).len(), 1);
    let from = harness.get_by_label("Child").rect().center();
    let to = harness.get_by_label(scene_row()).rect().center();
    left_drag(&mut harness, from, to);
    assert_eq!(harness.state().session.scene().children(None).len(), 2, "dropped on the scene, the object is at the top");

    // Selecting the scene shows its file in the Inspector; Delete removes nothing.
    harness.get_by_label(scene_row()).click();
    harness.run();
    assert!(harness.state().scene_selected && harness.state().selected.is_none());
    assert!(harness.state().inspected_file.as_ref().is_some_and(|f| f.path.ends_with("castle.bscene")), "the Inspector shows the scene's file");
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(harness.state().session.scene().object_count(), 2, "the scene is not an object to delete");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_scene_s_settings_name_a_lighting_asset_the_inspector_edits() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-lighting-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Lit") }), None);
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let project = dir.join("Lit");
    // The scene's row shows its settings: the starter project's lighting asset.
    harness.get_by_label("main scene").click();
    harness.run();
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Heading, "Scene Settings").is_some(), "the scene's settings show");
    harness.get_by_label("Edit lighting").click();
    harness.run();
    harness.run_steps(2);
    // Its file in the Inspector: a change is written to the file.
    let before = bayleaf_engine::scene::lighting::Lighting::load(&project.join("scenes/daylight.blight")).unwrap();
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Show Sky").click();
    harness.run();
    let after = bayleaf_engine::scene::lighting::Lighting::load(&project.join("scenes/daylight.blight")).unwrap();
    assert_ne!(before.show_sky, after.show_sky, "unticking Show Sky changes the file");
    // A panorama of the project's becomes the sky.
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("exr-rgb-half-zip.exr"), project.join("around.exr")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some("Image")))
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("around.exr").click();
    harness.run();
    let after = bayleaf_engine::scene::lighting::Lighting::load(&project.join("scenes/daylight.blight")).unwrap();
    assert_eq!(after.sky_image, "around.exr", "the chosen image is the lighting's sky");

    // Back on the scene: the engine's light, then New makes an asset beside the scene and uses it.
    harness.state_mut().dispatch("scene.settings.set", &json!({ "lighting": "" }), None);
    harness.get_by_label("main scene").click();
    harness.run();
    harness.get_by_label("New lighting").click();
    harness.run();
    let named = harness.state().session.scene().settings().lighting.clone();
    assert!(named.ends_with(".blight") && project.join(&named).is_file(), "a new asset the scene names: {named}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A script module whose `bayleaf_describe` returns `description`.
fn described_module(description: &str) -> Vec<u8> {
    let bytes: String = description.bytes().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(
        r#"(module (memory (export "memory") 1) (data (i32.const 0) "{bytes}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) i64.const {}))"#,
        description.len()
    ))
    .unwrap()
}

#[test]
fn a_script_lays_out_its_own_inspector_card() {
    let (mut harness, dir) = project_harness("layout");
    let description = r#"{"properties": [["speed", 3.0], ["mode", 0, "whole"], ["boost", 1.0], ["score", 0, "whole"]],
        "inspector": [
            {"group": "Movement", "closed": true, "items": [{"property": "speed", "label": "Top speed", "hint": "Units a second", "range": [0, 20], "slider": true}]},
            {"property": "mode", "choices": ["Walk", "Run"]},
            {"property": "boost", "showIf": ["mode", 1]},
            {"property": "score", "readOnly": true},
            {"button": "Jump now", "message": "jump"},
            {"note": "Keep speed low on small maps.", "warning": true}
        ]}"#;
    std::fs::write(dir.join("layout.wasm"), described_module(description)).unwrap();
    let editor = harness.state_mut();
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Runner" }), None).unwrap()["id"].as_str().map(str::to_owned).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.dispatch("scene.script.add", &json!({ "id": id, "module": "layout.wasm" }), None);
    editor.select_only(Some(id));
    harness.run_steps(2);

    assert!(harness.query_by_label_contains("Movement").is_some() && harness.query_by_label("Top speed").is_none(), "a foldout starts closed");
    harness.query_all_by_label_contains("Movement").next().unwrap().click();
    harness.run_steps(2);
    assert!(harness.query_all_by_label_contains("Top speed").next().is_some(), "opened, it shows the property under its own label");
    assert!(harness.query_by_label_contains("Warning: Keep speed low").is_some(), "a warning is named as one");
    assert!(harness.query_all_by_label_contains("Boost").next().is_none(), "shown only while Mode is Run");
    let jump = harness.get_by_role_and_label(egui::accesskit::Role::Button, "Jump now");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&jump).is_disabled(), "a button sends its message only while the game plays");

    // Choosing Run from Mode's list sets the whole number and shows Boost.
    harness.get_by_label("Mode").click();
    harness.run();
    harness.get_by_label("Run").click();
    harness.run_steps(2);
    let mode = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(id).unwrap().0[0].properties.get("mode").cloned();
    assert_eq!(mode, Some(bayleaf_engine::scene::components::PropertyValue::Number(1.0)), "the choice went through scene.script.setProperty");
    assert!(harness.query_all_by_label_contains("Boost").next().is_some(), "Boost shows now");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_script_panel_sets_how_a_property_shows_in_the_inspector() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("graph.property.add", &json!({ "name": "speed", "type": "number" }), None);
    harness.run();
    harness.get_by_label("How the Inspector shows it").click();
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Label").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Label").type_text("Top speed");
    harness.run_steps(2);
    assert_eq!(graph(&harness).property("speed").unwrap().inspector.label, "Top speed", "through graph.property.set");
    harness.get_by_label("Range").click();
    harness.run_steps(2);
    assert!(graph(&harness).property("speed").unwrap().inspector.range.is_some(), "a range turned on");
    harness.get_by_label("Slider").click();
    harness.run_steps(2);
    assert!(graph(&harness).property("speed").unwrap().inspector.slider);
}

#[test]
fn the_export_window_chooses_the_scenes_that_go_with_the_game_and_the_one_it_starts_with() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-export-scenes-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Game") }), None);
    let scenes = dir.join("Game").join("scenes");
    std::fs::copy(scenes.join("main.bscene"), scenes.join("menu.bscene")).unwrap();
    harness.run();
    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("Export Game…").next().unwrap().click();
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Scenes").click();
    harness.run_steps(2);
    let game = |harness: &Harness<'static, Editor>| bayleaf_engine::project_cmds::settings_of(&harness.state().session).game;

    // The menu starts the game; it goes with it, whatever is ticked.
    harness.get_by_label("Start scenes/menu.bscene").click();
    harness.run_steps(3);
    assert_eq!(game(&harness).start_scene, "scenes/menu.bscene", "kept in the project's settings");
    assert!(harness.query_by_label_contains("The game starts with it").is_some(), "the details say what the chosen scene is");

    // Only the scenes ticked go once Every Scene is off.
    harness.get_by_label("Every scene, also ones added later").click();
    harness.run_steps(3);
    assert_eq!(game(&harness).scenes.map(|s| s.len()), Some(2), "the list starts as every scene there is");
    harness.get_by_label("scenes/main.bscene").click();
    harness.run_steps(3);
    assert_eq!(game(&harness).scenes, Some(vec!["scenes/menu.bscene".to_owned()]), "the main scene is left out");
    assert!(harness.query_by_label_contains("1 of 2 scenes go with the game").is_some());
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("scenes/menu.bscene")).is_disabled(),
        "the start scene's box cannot be unticked"
    );

    // Esc closes the window, as New Project's does.
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().export_window.is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_export_window_keeps_its_width_for_every_mode() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-export-width-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Game") }), None);
    harness.run();
    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("Export Game…").next().unwrap().click();
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Scripts").click();
    harness.run_steps(3);
    let choose = |harness: &Harness<'static, Editor>| harness.get_by_role_and_label(egui::accesskit::Role::Button, "Choose…").rect();
    let opened = choose(&harness);
    for mode in ["Interpreted", "Compiled to machine code", "Native"] {
        harness.query_all_by_label_contains(mode).next().unwrap().click();
        harness.run_steps(4);
        let now = choose(&harness);
        assert!(now.right() <= opened.right() + 1.0, "{mode}: Choose… moved from {opened:?} to {now:?}, so the window grew");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_prefab_opens_from_its_copy_and_back_asks_about_unsaved_changes() {
    let (mut harness, dir) = project_harness("prefab-edit");
    let editor = harness.state_mut();
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Crate" }), None).unwrap()["id"].as_str().map(str::to_owned).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.dispatch("scene.prefab.create", &json!({ "id": id, "path": "crate.bprefab" }), None);
    editor.select_only(Some(id));
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Open").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Editing prefab: s › crate").is_some(), "the bar shows the way back");
    assert_eq!(harness.state().selected, None, "the scene's selection waits underneath");
    let root = harness.state().session.scene().children(None)[0];
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lid", "parent": root }), None);
    harness.run();
    harness.get_by_label("Back from the prefab").click();
    harness.run();
    assert!(harness.query_by_label("Save the changes?").is_some(), "unsaved changes are not dropped unasked");
    harness.get_by_label("Save and Go Back").click();
    harness.run_steps(2);
    let editor = harness.state();
    assert!(editor.session.open_prefabs().is_empty());
    assert_eq!(editor.selected, Some(id), "the scene's selection is back");
    assert_eq!(editor.session.scene().children(Some(id)).len(), 1, "the copy follows the saved prefab");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_scene_s_settings_make_a_post_processing_asset_the_inspector_edits() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-post-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Looks") }), None);
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let project = dir.join("Looks");
    harness.get_by_label("main scene").click();
    harness.run();
    harness.get_by_label("New post-processing").click();
    harness.run_steps(2);
    let named = harness.state().session.scene().settings().post_processing.clone();
    assert!(named.ends_with(".bpost") && project.join(&named).is_file(), "a new asset the scene names: {named}");

    harness.get_by_label("Edit post-processing").click();
    harness.run_steps(3);
    let before = bayleaf_engine::scene::post::PostProcessing::load(&project.join(&named)).unwrap();
    // The first section's switch: Tone Mapping, on in a new asset.
    assert!(before.tone_mapping.enabled);
    harness.query_all(egui_kittest::kittest::By::new().role(egui::accesskit::Role::CheckBox).label("On")).next().expect("each effect has its switch").click();
    harness.run();
    let after = bayleaf_engine::scene::post::PostProcessing::load(&project.join(&named)).unwrap();
    assert!(!after.tone_mapping.enabled, "unticking Tone Mapping writes the file through post.set");

    // A neutral lookup image is written beside the asset and named in it, and the next one gets a
    // name of its own.
    for _ in 0..2 {
        harness.get_by_label("Make Neutral Lookup").click();
        harness.run_steps(2);
    }
    let looked = bayleaf_engine::scene::post::PostProcessing::load(&project.join(&named)).unwrap();
    assert!(looked.color.enabled && project.join(&looked.color.lookup).is_file(), "{:?}", looked.color);
    let lookups = std::fs::read_dir(project.join(&named).parent().unwrap())
        .unwrap()
        .filter(|e| e.as_ref().is_ok_and(|e| e.file_name().to_string_lossy().contains(" lookup")))
        .count();
    assert_eq!(lookups, 2, "the first lookup is not written over");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_selected_emitter_plays_its_particles_in_the_scene_view_and_pauses() {
    let mut harness = harness();
    let editor = harness.state_mut();
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Smoke" }), None).unwrap()["id"].as_str().map(str::to_owned).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.dispatch("scene.component.add", &json!({ "id": id, "component": "particleEmitter" }), None);
    editor.select_only(Some(id));
    harness.run_steps(2);
    let count = |harness: &Harness<'static, Editor>| harness.state().scene_view.preview.count(Some(id));
    // The preview runs on time as it passes between frames.
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(60));
        harness.run_steps(1);
    }
    assert!(count(&harness) > 0, "the preview emits");
    assert!(harness.query_by_label("Image").is_some(), "the emitter's image is picked from the project's files");
    harness.get_by_label("Pause particles").click();
    harness.run_steps(1);
    let held = count(&harness);
    std::thread::sleep(std::time::Duration::from_millis(60));
    harness.run_steps(2);
    assert_eq!(count(&harness), held, "paused, nothing moves on");
    harness.get_by_label("Restart particles").click();
    harness.run_steps(1);
    assert!(count(&harness) <= 1, "restart starts from nothing");
}

#[test]
fn the_profiler_panel_records_the_game_and_shows_a_frame_by_part() {
    let mut harness = harness();
    harness.state_mut().show_panel(crate::Panel::Profiler);
    harness.run();
    assert!(harness.query_by_label_contains("Press Record").is_some(), "it says how to start");
    harness.get_by_label("Record").click();
    harness.run();
    harness.state_mut().dispatch("play.start", &json!({}), None);
    for _ in 0..4 {
        harness.state_mut().dispatch("play.step", &json!({ "seconds": 0.02 }), None);
        harness.step();
    }
    assert!(harness.query_by_label_contains("Frame times:").is_some(), "the graph says what it shows");
    for part in ["Scripts", "Physics", "Drawing", "Draw Calls"] {
        assert!(harness.query_all_by_label(part).next().is_some(), "{part} has its row and legend");
    }
    harness.get_by_label("Earlier Frame").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Newest").is_some(), "an earlier frame chosen, the newest is a click away");
    harness.state_mut().dispatch("play.stop", &json!({}), None);
}

/// A file the system drops on the window.
#[derive(Debug)]
struct SystemFile(std::path::PathBuf);

impl egui::DroppedFile for SystemFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Drops `files` on the window, with the pointer at `at` (or, like Windows, with no position).
fn drop_files(harness: &mut Harness<'static, Editor>, files: &[std::path::PathBuf], at: Option<egui::Pos2>) {
    if let Some(at) = at {
        harness.input_mut().events.push(egui::Event::PointerMoved(at));
    } else {
        harness.input_mut().events.push(egui::Event::PointerGone);
    }
    for file in files {
        harness.input_mut().dropped_files.push(std::sync::Arc::new(SystemFile(file.clone())));
    }
    // Without a position, the drop waits a moment for one.
    let steps = if at.is_some() { 2 } else { 60 };
    for _ in 0..steps {
        harness.step();
    }
}

#[test]
fn files_dropped_from_the_system_come_into_the_folder_or_the_scene_they_land_on() {
    let mut harness = harness();
    let base = std::env::temp_dir().join(format!("bayleaf-ui-drop-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let (dir, outside) = (base.join("Game"), base.join("outside"));
    std::fs::create_dir_all(&outside).unwrap();
    let logo = outside.join("logo.png");
    std::fs::write(&logo, include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().project.current = dir.join("materials");
    harness.run_steps(2);

    // No pointer position with the drop: into the Project panel's open folder, and shown there.
    drop_files(&mut harness, std::slice::from_ref(&logo), None);
    assert!(dir.join("materials/logo.png").is_file(), "{}", harness.state().status);
    assert_eq!(harness.state().project.selected.as_deref(), Some(dir.join("materials/logo.png").as_path()));

    // Onto a folder's tile: into that folder.
    harness.state_mut().project.current = dir.clone();
    harness.run_steps(2);
    let tile = harness.get_by_label("assets, Folder").rect().center();
    drop_files(&mut harness, std::slice::from_ref(&logo), Some(tile));
    assert!(dir.join("assets/logo.png").is_file(), "{}", harness.state().status);

    // Onto the hierarchy: a model becomes an object at the top, selected.
    let cube_row = harness.get_by_label("Cube").rect().center();
    let before = harness.state().session.scene().children(None).len();
    let model = outside.join("tri.glb");
    std::fs::write(&model, triangle_glb()).unwrap();
    drop_files(&mut harness, std::slice::from_ref(&model), Some(cube_row));
    let editor = harness.state();
    assert_eq!(editor.session.scene().children(None).len(), before + 1, "{}", editor.status);
    let placed = editor.selected.unwrap();
    assert!(editor.session.scene().component(placed, "mesh").unwrap()["model"].as_str().unwrap().ends_with("tri.glb"));

    // Its import settings show in the Inspector, and a change is saved beside it.
    let imported = harness.state().session.script_dir().join(harness.state().session.scene().component(placed, "mesh").unwrap()["model"].as_str().unwrap());
    harness.state_mut().select_only(None);
    harness.state_mut().inspected_file = Some(crate::file_inspector::Inspected::new(imported.clone()));
    harness.run_steps(2);
    harness.get_by_label("Z Up").click();
    harness.run_steps(2);
    let saved = std::fs::read_to_string(bayleaf_render::assets::import::settings_path(&imported)).unwrap();
    assert!(saved.contains("\"z\""), "{saved}");
    std::fs::remove_dir_all(&base).ok();
}

/// A one-triangle binary glTF model.
fn triangle_glb() -> Vec<u8> {
    let mut bin: Vec<u8> = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]].iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend([0u8, 0, 1, 0, 2, 0, 0, 0]);
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, -1], "max": [1, 0, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    let mut text = gltf.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(&text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&bin);
    out
}

#[test]
fn with_a_gpu_a_game_interface_answers_the_player_and_reads_in_the_accessibility_tree() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interfaceStyle", "folder": "", "name": "look" }), None);
    // The Start button's script changes the title.
    let menu = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "pressed:Start")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "Started")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 13))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 7)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("menu.wasm"), menu).unwrap();
    let components = json!({ "interface": { "layout": "menu.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "menu.wasm" }] });
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Menu", "components": components }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);

    let view = harness.get_by_label("Game view, playing").rect();
    let button = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Start")))
        .next()
        .expect("the interface's Start button is in the accessibility tree");
    assert!(view.contains_rect(button.rect()), "drawn over the game");
    let title = harness.get_by_label("My Game").rect();
    assert!(title.bottom() <= button.rect().top(), "the title above the button, as the layout says");
    button.click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Started").is_some(), "the script heard the press and the title changed: {}", harness.state().status);
    let shown = picture(&mut harness);
    keep_for_review(&shown, "game-interface");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    // The layout in the Interface panel, for review.
    harness.state_mut().open_interface(&dir.join("menu.bui"));
    harness.run_steps(3);
    let panel = picture(&mut harness);
    keep_for_review(&panel, "interface-panel");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_inspector_previews_an_interface_at_the_screen_size_chosen() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-preview-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    harness.state_mut().inspected_file = Some(crate::file_inspector::Inspected::new(dir.join("menu.bui")));
    harness.run_steps(2);
    let start = |harness: &Harness<'static, Editor>| {
        harness
            .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Start")))
            .next()
            .expect("the preview shows the Start button")
            .rect()
    };
    let wide = start(&harness);
    harness.get_by_label("Screen").click();
    harness.run();
    harness.get_by_label("Phone, upright (390 x 844)").click();
    harness.run_steps(2);
    let upright = start(&harness);
    assert!(upright.center().y > wide.center().y + 20.0, "an upright screen is taller, so the centred button sits lower: {wide:?} then {upright:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_panel_edits_a_layout_from_its_tree_fields_and_preview() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-panel-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    let file = dir.join("menu.bui");
    harness.state_mut().open_interface(&file);
    harness.run_steps(2);
    let read = || bayleaf_interface::Layout::load(&file).unwrap();

    // The tree lists the starter's elements; picking one shows its fields.
    harness.get_by_label("Button: Start").click();
    harness.run_steps(2);
    assert_eq!(harness.state().interface_view.selected, vec![1]);
    // Added after the picked button, picked, and renamed in its Name field.
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("Toggle").click();
    harness.run_steps(2);
    assert_eq!(read().root.children[2].kind, bayleaf_interface::Kind::Toggle);
    assert_eq!(harness.state().interface_view.selected, vec![2]);
    harness.get_by_label("Name").click();
    harness.run();
    harness.get_by_label("Name").type_text("Sound");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(read().root.children[2].name, "Sound", "{}", harness.state().status);
    // A style property, added from the list with a value to start from; Undo takes it back.
    harness.get_by_label("Add Property").click();
    harness.run();
    harness.get_by_label("fontSize").click();
    harness.run_steps(2);
    assert!(read().root.children[2].style.contains_key("fontSize"), "{} {:?}", harness.state().status, read().root.children[2]);
    harness.get_by_label("Undo").click();
    harness.run_steps(2);
    assert!(!read().root.children[2].style.contains_key("fontSize"), "undone");
    assert_eq!(read().root.children[2].name, "Sound", "only the last change");

    // A click in the preview picks the element under it.
    let start = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Start")))
        .next()
        .expect("the preview shows the Start button")
        .rect();
    harness.input_mut().events.push(egui::Event::PointerMoved(start.center()));
    harness.run();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();
    harness.input_mut().events.push(egui::Event::PointerButton {
        pos: start.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(2);
    assert_eq!(harness.state().interface_view.selected, vec![1], "the Start button, picked in the preview");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_game_text_panel_edits_texts_by_language_and_says_which_are_missing() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-game-text-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("text.language.add", &json!({ "language": "pl" }), None);
    harness.run();
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "gameText", "folder": "", "name": "menu" }), None);
    let file = dir.join("menu.btext");
    harness.state_mut().open_game_text(&file);
    harness.run_steps(2);
    let read = || bayleaf_engine::scene::text::TextTable::load(&file).unwrap();

    // The starter key's Polish text is missing, and its cell says so in words.
    let cell = harness.get_by_label("menu.start in pl, missing");
    cell.click();
    harness.run();
    harness.get_by_label("menu.start in pl, missing").type_text("Graj");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert_eq!(read().get("menu.start", "pl"), Some("Graj"), "{}", harness.state().status);
    assert!(harness.query_by_label("menu.start in pl").is_some(), "no longer missing");

    // A new key; the keyboard focus goes to its first text.
    harness.get_by_label("New key").click();
    harness.run();
    harness.get_by_label("New key").type_text("menu.quit");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);
    assert!(read().texts.contains_key("menu.quit"), "{}", harness.state().status);
    assert!(harness.get_by_label("menu.quit in en, missing").is_focused());

    // Only Missing leaves the keys with a gap; Remove takes a key out of the table, once confirmed.
    harness.get_by_label("Only Missing").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Key menu.start").is_none(), "every text of menu.start is there");
    harness.get_by_label("Remove key menu.quit").click();
    harness.run_steps(2);
    harness.get_by_label("Remove Key menu.quit, which cannot be undone").click();
    harness.run_steps(3);
    assert!(!read().texts.contains_key("menu.quit"), "{}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

/// A project with English and the languages `extra`, and a text table `menu.btext` holding `texts`
/// (key, language, text), open in the Game Text panel. Gives the project's folder and the table.
fn game_text(harness: &mut Harness<'static, Editor>, name: &str, extra: &[&str], texts: &[(&str, &str, &str)]) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    for language in extra {
        harness.state_mut().dispatch("text.language.add", &json!({ "language": language }), None);
    }
    let mut table = bayleaf_engine::scene::text::TextTable::default();
    for (key, language, text) in texts {
        table.set(key, language, text);
    }
    let file = dir.join("menu.btext");
    table.save(&file).unwrap();
    harness.state_mut().open_game_text(&file);
    harness.run_steps(2);
    (dir, file)
}

fn game_text_of(file: &std::path::Path, key: &str, language: &str) -> Option<String> {
    bayleaf_engine::scene::text::TextTable::load(file).unwrap().get(key, language).map(str::to_owned)
}

#[test]
fn a_game_text_cell_takes_what_the_table_holds_and_keeps_a_text_that_could_not_be_written() {
    use bayleaf_engine::scene::text::MAX_TEXT;
    let mut harness = harness();
    let (dir, file) = game_text(&mut harness, "game-text-bytes", &["pl", "de"], &[("menu.start", "en", "Start")]);

    // Each of these letters takes two bytes: fewer characters than the table's limit, more bytes.
    let typed = "\u{142}".repeat(3000);
    assert!(typed.chars().count() < MAX_TEXT && typed.len() > MAX_TEXT);
    harness.get_by_label("menu.start in pl, missing").click();
    harness.run();
    harness.get_by_label("menu.start in pl, missing").type_text(&typed);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    let stored = game_text_of(&file, "menu.start", "pl").unwrap_or_default();
    assert!(!stored.is_empty() && stored.len() <= MAX_TEXT && typed.starts_with(&stored), "{}", harness.state().status);

    // A text that cannot be written (its language went meanwhile) stays in its cell, which says so.
    harness.get_by_label("menu.start in de, missing").click();
    harness.run();
    harness.get_by_label("menu.start in de, missing").type_text("Spielen");
    harness.run();
    harness.state_mut().dispatch("text.language.remove", &json!({ "language": "de" }), None);
    harness.run_steps(3);
    assert_eq!(game_text_of(&file, "menu.start", "de"), None);
    harness.state_mut().dispatch("text.language.add", &json!({ "language": "de" }), None);
    harness.run_steps(2);
    harness.get_by_label("menu.start in de, not written").click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert_eq!(game_text_of(&file, "menu.start", "de").as_deref(), Some("Spielen"), "written once it can be: {}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn removing_a_game_text_key_asks_first_and_escape_keeps_it() {
    let mut harness = harness();
    let (dir, file) = game_text(&mut harness, "game-text-remove", &[], &[("menu.quit", "en", "Quit"), ("menu.start", "en", "Start")]);
    let has = |key: &str| bayleaf_engine::scene::text::TextTable::load(&file).unwrap().texts.contains_key(key);
    let confirm = "Remove Key menu.quit, which cannot be undone";

    harness.get_by_label("Remove key menu.quit").click();
    harness.run_steps(2);
    assert!(has("menu.quit"), "Remove asks first");
    assert!(harness.get_by_label(confirm).is_focused(), "the confirm button takes the keyboard");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(has("menu.quit"), "Escape keeps the key");
    assert!(harness.query_by_label(confirm).is_none(), "and closes the question");
    assert!(harness.get_by_label("Remove key menu.quit").is_focused(), "and gives Remove the keyboard back");

    harness.get_by_label("Remove key menu.quit").click();
    harness.run_steps(2);
    harness.get_by_label(confirm).click();
    harness.run_steps(3);
    assert!(!has("menu.quit") && has("menu.start"), "{}", harness.state().status);
    assert!(harness.get_by_label("Remove key menu.start").is_focused(), "the row now in its place takes the keyboard");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_game_text_cell_writes_only_what_was_typed_in_it() {
    let mut harness = harness();
    let (dir, file) = game_text(&mut harness, "game-text-outside", &["pl"], &[("menu.start", "en", "Start"), ("menu.start", "pl", "Graj")]);

    // The cell has the keyboard while the table changes elsewhere; leaving it untouched writes nothing.
    harness.get_by_label("menu.start in pl").click();
    harness.run();
    let mut table = bayleaf_engine::scene::text::TextTable::load(&file).unwrap();
    table.set("menu.start", "pl", "Zagraj");
    table.save(&file).unwrap();
    harness.state_mut().game_text_view.stale();
    harness.run_steps(2);
    harness.get_by_label("Search").click();
    harness.run_steps(3);
    assert_eq!(game_text_of(&file, "menu.start", "pl").as_deref(), Some("Zagraj"), "the change made elsewhere stays");

    // Escape leaves a cell and a key as they were.
    harness.get_by_label("menu.start in en").click();
    harness.run();
    harness.get_by_label("menu.start in en").type_text("Strat");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert_eq!(game_text_of(&file, "menu.start", "en").as_deref(), Some("Start"), "Escape keeps the text");
    harness.get_by_label("Key menu.start").click();
    harness.run();
    harness.get_by_label("Key menu.start").type_text("x");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert_eq!(game_text_of(&file, "menu.start", "en").as_deref(), Some("Start"), "Escape keeps the key's name: {}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_game_text_panel_lets_go_of_a_table_of_another_project() {
    let mut harness = harness();
    let (dir, _) = game_text(&mut harness, "game-text-project-a", &[], &[("menu.start", "en", "Start")]);
    assert!(harness.query_by_label("Key menu.start").is_some());
    let other = std::env::temp_dir().join(format!("bayleaf-ui-game-text-project-b-{}", std::process::id()));
    std::fs::remove_dir_all(&other).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": other }), None);
    harness.state_mut().dispatch("text.language.add", &json!({ "language": "pl" }), None);
    harness.run_steps(2);
    assert!(harness.state().game_text_view.path.is_none(), "the table belongs to the other project");
    assert!(harness.query_by_label("Key menu.start").is_none() && harness.query_by_label("menu.start in pl, missing").is_none());
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&other).ok();
}

#[test]
fn removing_the_last_game_text_key_gives_the_keyboard_to_the_new_key_and_a_new_key_to_its_text() {
    let mut harness = harness();
    let (dir, file) = game_text(&mut harness, "game-text-last", &[], &[("menu.quit", "en", "Quit")]);
    harness.get_by_label("Remove key menu.quit").click();
    harness.run_steps(2);
    harness.get_by_label("Remove Key menu.quit, which cannot be undone").click();
    harness.run_steps(4);
    assert!(bayleaf_engine::scene::text::TextTable::load(&file).unwrap().texts.is_empty(), "{}", harness.state().status);
    assert!(harness.get_by_label("New key").is_focused(), "the keyboard goes to the new key's name");
    harness.get_by_label("New key").type_text("menu.play");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);
    assert!(harness.get_by_label("menu.play in en, missing").is_focused(), "the new key's text takes the keyboard");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn game_text_keeps_the_keyboard_where_the_person_is() {
    let mut harness = harness();
    let texts = [("a.one", "en", "One"), ("b.two", "en", "Two"), ("menu.start", "en", "Start"), ("menu.start", "pl", "Graj")];
    let (dir, file) = game_text(&mut harness, "game-text-focus", &["pl"], &texts);

    // A key added while the search hides it does not take the keyboard when the search lets it show.
    harness.get_by_label("Search").click();
    harness.run();
    harness.get_by_label("Search").type_text("menu");
    harness.run();
    harness.get_by_label("New key").click();
    harness.run();
    harness.get_by_label("New key").type_text("hud.score");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);
    assert!(bayleaf_engine::scene::text::TextTable::load(&file).unwrap().texts.contains_key("hud.score"), "{}", harness.state().status);
    harness.get_by_label("Search").click();
    harness.run();
    for _ in 0.."menu".len() {
        harness.key_press(egui::Key::Backspace);
    }
    harness.run_steps(3);
    assert!(harness.query_by_label("Key hud.score").is_some(), "the new key shows");
    assert!(harness.get_by_label("Search").is_focused(), "the search keeps the keyboard");

    // A key renamed with Tab: its row's next cell keeps the keyboard under the new name.
    harness.get_by_label("Key menu.start").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Key menu.start").type_text("menu.play");
    harness.key_press(egui::Key::Tab);
    harness.run_steps(4);
    assert_eq!(game_text_of(&file, "menu.play", "en").as_deref(), Some("Start"), "{}", harness.state().status);
    assert!(harness.get_by_label("menu.play in en").is_focused(), "the renamed row keeps the keyboard");

    // With Only Missing, filling a row's last gap takes the row away; the row now in its place
    // takes the keyboard.
    harness.get_by_label("Only Missing").click();
    harness.run_steps(2);
    harness.get_by_label("a.one in pl, missing").click();
    harness.run();
    harness.get_by_label("a.one in pl, missing").type_text("Jeden");
    harness.key_press(egui::Key::Tab);
    harness.run_steps(4);
    assert_eq!(game_text_of(&file, "a.one", "pl").as_deref(), Some("Jeden"), "{}", harness.state().status);
    assert!(harness.query_by_label("Key a.one").is_none(), "every text of a.one is there");
    assert!(harness.get_by_label("Remove key b.two").is_focused(), "the next row takes the keyboard");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_long_game_text_table_draws_the_rows_in_view_and_the_keyboard_reaches_every_row() {
    let mut harness = harness();
    let keys: Vec<String> = (0..500).map(|n| format!("key.{n:03}")).collect();
    let texts: Vec<(&str, &str, &str)> = keys.iter().map(|k| (k.as_str(), "en", "Text")).collect();
    let (dir, _) = game_text(&mut harness, "game-text-long", &[], &texts);
    let drawn = harness.query_all_by_label_contains("Key key.").count();
    assert!(drawn > 0 && drawn < keys.len(), "{drawn} of {} rows drawn", keys.len());

    // Tab goes on past the rows drawn at first: each row is a key, a text and Remove.
    harness.get_by_label("Key key.000").click();
    harness.run();
    let past = drawn + 3;
    for _ in 0..past * 3 {
        harness.key_press(egui::Key::Tab);
        harness.run();
    }
    assert!(harness.get_by_label(&format!("Key key.{past:03}")).is_focused(), "a row not drawn at first");

    // A key added at the end takes the keyboard, its row scrolled into view.
    harness.get_by_label("New key").click();
    harness.run();
    harness.get_by_label("New key").type_text("zz.last");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(4);
    assert!(harness.get_by_label("zz.last in en, missing").is_focused(), "{}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn save_as_part_in_the_interface_panel_puts_a_part_in_its_place() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-save-part-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    harness.state_mut().open_interface(&dir.join("menu.bui"));
    harness.run_steps(2);
    harness.get_by_label("Button: Start").click();
    harness.run_steps(2);
    harness.get_by_label("Save as Part").click();
    harness.run_steps(2);
    assert!(dir.join("Start.bui").is_file(), "{}", harness.state().status);
    assert!(harness.query_by_label("Part: Start").is_some(), "the tree shows the part in the button's place");
    // The part's text changes here only: a row for each named element inside it.
    harness.get_by_label("Part: Start").click();
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Start Text").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Start Text").type_text("Begin");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let menu = bayleaf_interface::Layout::load(&dir.join("menu.bui")).unwrap();
    assert_eq!(menu.root.children[1].texts.get("Start").map(String::as_str), Some("Begin"), "{}", harness.state().status);
    let part = bayleaf_interface::Layout::load(&dir.join("Start.bui")).unwrap();
    assert_eq!(part.root.text, "Start", "the part's own file keeps its text");
    // Open Part edits the part's own layout.
    harness.get_by_label("Open Part").click();
    harness.run_steps(2);
    assert_eq!(harness.state().interface_view.path.as_deref(), Some(dir.join("Start.bui").as_path()));
    std::fs::remove_dir_all(&dir).ok();
}

/// A project with a character card part, a display using it, and a visual script that adds a
/// second card when Start is pressed. Returns the project folder.
fn display_with_a_card(harness: &mut Harness<'static, Editor>, name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let card = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "panel", "name": "Card",
            "style": { "width": "200px", "padding": "12px", "gap": "6px", "background": "#2d3440e6", "radius": "8px" },
            "children": [
                { "kind": "text", "name": "Name", "text": "Hero", "style": { "fontSize": "22px" } },
                { "kind": "text", "text": "Health" },
                { "kind": "progress", "name": "Health", "value": 0.7, "style": { "width": "100%" } },
                { "kind": "button", "name": "Use", "text": "Use Potion" }
            ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "card.bui", "layout": card }), None);
    let display = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "name": "Display",
            "style": { "width": "100%", "height": "100%", "padding": "24px", "gap": "16px" },
            "children": [
                { "kind": "row", "style": { "alignItems": "start" }, "children": [
                    { "kind": "part", "name": "Character", "layout": "card.bui" },
                    { "kind": "panel", "style": { "grow": "1" } },
                    { "kind": "button", "name": "Start", "text": "Add to Party" }
                ] },
                { "kind": "row", "name": "Party", "style": { "gap": "16px" } }
            ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "hud.bui", "layout": display }), None);
    // The visual script: pressing the button adds a card to the party column.
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let add_node = |editor: &mut Editor, kind: &str, x: f32| {
        editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": [x, 40.0] }), None).unwrap()["node"].as_u64().unwrap()
    };
    let pressed = add_node(editor, "interfacePressed", 40.0);
    let add = add_node(editor, "addInterfaceElement", 320.0);
    for (node, setting, value) in
        [(pressed, "element", json!("Start")), (add, "into", json!("Party")), (add, "what", json!("card.bui")), (add, "name", json!("Ally"))]
    {
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": setting, "value": value }), None);
    }
    editor.dispatch("graph.link.add", &json!({ "from": { "node": pressed, "pin": "then" }, "to": { "node": add, "pin": "run" } }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("hud.bscript") }), None);
    let components = json!({ "interface": { "layout": "hud.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "hud.bscript" }] });
    editor.dispatch("scene.object.create", &json!({ "name": "HUD", "components": components }), None);
    dir
}

#[test]
fn with_a_gpu_a_visual_script_adds_a_saved_part_to_the_display() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = display_with_a_card(&mut harness, "party");
    harness.run_steps(3);
    let graph = picture(&mut harness);
    keep_for_review(&graph, "interface-visual-script");
    harness.state_mut().open_interface(&dir.join("hud.bui"));
    harness.run_steps(3);
    assert!(harness.query_by_label("Part: Character").is_some(), "the display's tree shows the part");
    let panel = picture(&mut harness);
    keep_for_review(&panel, "interface-part-in-panel");

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let heroes = |harness: &Harness<'static, Editor>| harness.query_all_by_label("Hero").count();
    assert_eq!(heroes(&harness), 1, "one card before");
    let button = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Add to Party")))
        .next()
        .expect("the display's button");
    button.click();
    harness.run_steps(3);
    assert_eq!(heroes(&harness), 2, "the script added a second card: {}", harness.state().status);
    let playing = picture(&mut harness);
    keep_for_review(&playing, "interface-part-added-while-playing");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_clicking_a_panel_with_on_click_reaches_the_scripts() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-on-click-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // A treasure chest drawn as a panel with a label: not a button, but it answers a click.
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "name": "Screen",
            "style": { "width": "100%", "height": "100%", "padding": "24px", "gap": "12px", "alignItems": "center" },
            "children": [
                { "kind": "text", "name": "Title", "text": "Click the chest", "style": { "fontSize": "26px" } },
                { "kind": "panel", "name": "Chest", "onClick": "openChest",
                  "style": { "width": "160px", "height": "100px", "background": "#8a5a2be6", "radius": "10px", "alignItems": "center", "justify": "center" },
                  "children": [ { "kind": "text", "text": "Chest" } ] }
            ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "chest.bui", "layout": layout }), None);
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let add_node = |editor: &mut Editor, kind: &str, x: f32| {
        editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": [x, 40.0] }), None).unwrap()["node"].as_u64().unwrap()
    };
    let on_message = add_node(editor, "message", 40.0);
    let set = add_node(editor, "setInterfaceValue", 320.0);
    for (node, setting, value) in
        [(on_message, "message", json!("openChest")), (set, "element", json!("Title")), (set, "type", json!("Text")), (set, "text", json!("You found 50 gold"))]
    {
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": setting, "value": value }), None);
    }
    editor.dispatch("graph.link.add", &json!({ "from": { "node": on_message, "pin": "then" }, "to": { "node": set, "pin": "run" } }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("chest.bscript") }), None);
    let components = json!({ "interface": { "layout": "chest.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "chest.bscript" }] });
    editor.dispatch("scene.object.create", &json!({ "name": "HUD", "components": components }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);

    // The panel reads as a button by its name, and a click on it reaches the script.
    let chest = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Chest")))
        .next()
        .expect("the clickable panel is a button in the accessibility tree");
    chest.click();
    harness.run_steps(3);
    assert!(harness.query_by_label("You found 50 gold").is_some(), "{}", harness.state().status);
    let shown = picture(&mut harness);
    keep_for_review(&shown, "interface-on-click");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    // The chest picked in the Interface panel, its On Click field showing, for review.
    harness.state_mut().open_interface(&dir.join("chest.bui"));
    harness.state_mut().interface_view.selected = vec![1];
    harness.run_steps(3);
    assert!(harness.query_by_label("On Click").is_some(), "the panel shows the On Click field");
    let panel = picture(&mut harness);
    keep_for_review(&panel, "interface-on-click-field");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_click_on_the_interface_does_not_reach_the_game() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-pointer-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // A bar with a background along the top; the rest of the screen is the game.
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "style": { "width": "100%", "height": "100%" }, "children": [
            { "kind": "panel", "name": "Bar", "style": { "height": "80px", "background": "#202020e0" },
              "children": [ { "kind": "text", "text": "Inventory" } ] }
        ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "hud.bui", "layout": layout }), None);
    // Counts the steps the left button is down for the game, and those the pointer is over the interface.
    let counter = wat::parse_str(
        r#"(module
            (import "bayleaf" "mouse_down" (func $down (param i32) (result i32)))
            (import "bayleaf" "pointer_over_interface" (func $over (result i32)))
            (import "bayleaf" "state_get" (func $get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "clicks")
            (data (i32.const 120) "over")
            (func $bump (param $at i32) (param $len i32)
              (drop (call $get (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (i32.const 200)))
              (drop (call $set (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (f64.add (f64.load (i32.const 200)) (f64.const 1)))))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (call $down (i32.const 0)) (then (call $bump (i32.const 100) (i32.const 6))))
              (if (call $over) (then (call $bump (i32.const 120) (i32.const 4))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("counter.wasm"), counter).unwrap();
    let components = json!({ "interface": { "layout": "hud.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "counter.wasm" }] });
    editor.dispatch("scene.object.create", &json!({ "name": "HUD", "components": components }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let value = |harness: &Harness<'static, Editor>, name: &str| harness.state().session.game_state().and_then(|s| s.game.get(name).copied()).unwrap_or(0.0);
    let hold = |harness: &mut Harness<'static, Editor>, at: egui::Pos2| {
        harness.input_mut().events.push(egui::Event::PointerMoved(at));
        harness.run_steps(1);
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(4);
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(1);
    };

    // Held on the bar: the interface's, not the game's.
    hold(&mut harness, view.center_top() + egui::vec2(0.0, 40.0));
    assert_eq!(value(&harness, "clicks"), 0.0, "the bar takes the click");
    assert!(value(&harness, "over") > 0.0, "scripts can tell the pointer is over the interface");
    // Held on the bare game: the game's.
    hold(&mut harness, view.center());
    assert!(value(&harness, "clicks") > 0.0, "below the bar the game gets the click");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn each_graph_opens_in_a_tab_of_its_own_and_its_tab_says_when_it_has_changes() {
    let mut harness = harness();
    let tab = |harness: &Harness<'static, Editor>, name: &str| {
        let name = name.to_owned();
        harness
            .query_all(
                egui_kittest::kittest::By::new().predicate(move |n| n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some(name.as_str())),
            )
            .count()
    };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-graph-tabs-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().open_graph(&dir.join("materials/ground.bmaterial"));
    harness.run_steps(3);
    harness.state_mut().open_graph(&dir.join("scripts/spin.bscript"));
    harness.run_steps(3);
    assert_eq!((tab(&harness, "ground.bmaterial"), tab(&harness, "spin.bscript")), (1, 1), "a tab for each");
    assert_eq!(tab(&harness, "Graph"), 0, "the start tab goes once a graph is open");
    assert_eq!(harness.state().session.graphs().len(), 2);

    // Opening one that is open brings its tab forward; its tab then is the graph in use.
    harness.state_mut().open_graph(&dir.join("materials/ground.bmaterial"));
    harness.run_steps(3);
    assert_eq!(harness.state().session.graphs().len(), 2, "not opened twice");
    let ground = harness.state().session.graph().unwrap().id;
    assert!(harness.state().session.graph().unwrap().path.as_ref().unwrap().ends_with("ground.bmaterial"));
    // A change shows in its tab's name.
    harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "color", "position": [0, 0] }), None);
    harness.run_steps(3);
    assert_eq!(tab(&harness, "ground.bmaterial •"), 1, "the tab says it has unsaved changes");
    // The other tab, clicked, is the graph in use.
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Tab && n.label().as_deref() == Some("spin.bscript")))
        .next()
        .unwrap()
        .click();
    harness.run_steps(3);
    assert!(harness.state().session.graph().unwrap().path.as_ref().unwrap().ends_with("spin.bscript"));
    // Closed by a command, its tab goes; the other stays.
    harness.state_mut().dispatch("graph.close", &json!({ "id": ground }), None);
    harness.run_steps(3);
    assert_eq!((tab(&harness, "ground.bmaterial •"), tab(&harness, "spin.bscript")), (0, 1));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_two_graphs_show_side_by_side_in_tabs_of_their_own() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-graphs-side-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().open_graph(&dir.join("materials/ground.bmaterial"));
    harness.run_steps(3);
    harness.state_mut().open_graph(&dir.join("scripts/spin.bscript"));
    harness.run_steps(3);
    // The script's tab moved beside the material's, as a drag of the tab would put it.
    let spin = harness.state().session.graph().unwrap().id;
    let editor = harness.state_mut();
    if let Some(at) = editor.dock.find_tab(&crate::Panel::Graph(spin)) {
        editor.dock.remove_tab(at);
    }
    let scene = editor.dock.find_tab(&crate::Panel::Scene).unwrap().node_path().node;
    editor.dock.main_surface_mut().split_right(scene, 0.5, vec![crate::Panel::Graph(spin)]);
    harness.run_steps(4);
    let canvases = harness.query_all_by_label("Graph canvas").count();
    assert_eq!(canvases, 2, "both graphs are drawn at once");
    let shown = picture(&mut harness);
    keep_for_review(&shown, "graph-tabs-side-by-side");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_an_interface_stands_in_the_world_and_answers_the_pointer_there() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-world-panel-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // A blue sign with a button in its middle.
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "name": "Sign",
            "style": { "width": "100%", "height": "100%", "background": "#2050c0ff", "radius": "16px", "alignItems": "center", "justify": "center", "gap": "8px" },
            "children": [
                { "kind": "text", "name": "Title", "text": "A sign in the world", "style": { "fontSize": "28px" } },
                { "kind": "button", "name": "Open", "text": "Open the door", "style": { "fontSize": "24px" } }
            ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "sign.bui", "layout": layout }), None);
    let script = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "pressed:Open")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "The door opens")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 12))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 14)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("sign.wasm"), script).unwrap();
    let interface =
        json!({ "layout": "sign.bui", "visible": true, "order": 0, "space": "world", "size": [2.4, 1.2], "pointsPerUnit": 200, "faceCamera": true });
    let transform = json!({ "position": [0.0, 1.8, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] });
    let made = editor
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Sign", "components": { "transform": transform, "interface": interface, "scripts": [{ "module": "sign.wasm" }] } }),
            None,
        )
        .unwrap();
    let sign = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);

    // Where the sign's middle is on the game's picture.
    let view = harness.get_by_label("Game view, playing").rect();
    let at = {
        let scene = harness.state().session.scene();
        let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::shape(view.width() / view.height()));
        let world = scene.world_matrix(sign).unwrap().w_axis.truncate();
        let clip = camera.view_proj() * camera.relative_point(world).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    assert!(view.contains(at), "the sign is in view");
    // Its elements are in the window's accessibility tree, where they show in the view.
    let open = harness.get_by_role_and_label(egui::accesskit::Role::Button, "Open the door").rect();
    assert!(view.contains(open.center()), "the sign's button is found over the view: {open:?} in {view:?}");
    assert!(harness.query_by_label("A sign in the world").is_some(), "and its text");
    let shown = picture(&mut harness);
    keep_for_review(&shown, "world-interface");
    // The sign's blue shows a little above its middle (the title), where the scene had sky or the cube.
    let probe = at + egui::vec2(0.0, -view.height() * 0.06);
    let pixel = |p: egui::Pos2| {
        let i = ((p.y as u32 * shown.width + p.x as u32) * 4) as usize;
        [shown.rgba[i], shown.rgba[i + 1], shown.rgba[i + 2]]
    };
    let blue = pixel(probe + egui::vec2(-view.width() * 0.08, 0.0));
    assert!(blue[2] > blue[0] + 40 && blue[2] > blue[1], "the panel is drawn in the scene: {blue:?}");

    // A click on the button, through the scene, reaches the sign's script.
    let press = |harness: &mut Harness<'static, Editor>, pressed: bool| {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(2);
    };
    harness.input_mut().events.push(egui::Event::PointerMoved(at));
    harness.run_steps(2);
    press(&mut harness, true);
    press(&mut harness, false);
    harness.run_steps(2);
    let state = harness.state_mut().dispatch("play.ui.state", &json!({ "id": sign }), None).unwrap();
    let title = state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone();
    assert_eq!(title, "The door opens", "{}", harness.state().status);
    let after = picture(&mut harness);
    keep_for_review(&after, "world-interface-pressed");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_the_gamepad_moves_between_the_interface_s_buttons_and_presses_one() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-pad-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "style": { "width": "100%", "height": "100%", "alignItems": "center", "justify": "center", "gap": "12px" }, "children": [
            { "kind": "text", "name": "Title", "text": "Pick one" },
            { "kind": "button", "name": "Play", "text": "Play" },
            { "kind": "button", "name": "Quit", "text": "Quit" }
        ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "menu.bui", "layout": layout }), None);
    let script = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "pressed:Quit")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "Quitting")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 12))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 8)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("menu.wasm"), script).unwrap();
    let made = editor
        .dispatch("scene.object.create", &json!({ "name": "Menu", "components": { "interface": { "layout": "menu.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "menu.wasm" }] } }), None)
        .unwrap();
    let menu = made["id"].clone();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    // Down, down, then the bottom face button: from nothing to Play, to Quit, pressed.
    let tap = |harness: &mut Harness<'static, Editor>, bit: u32| {
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad { buttons: bit, ..Default::default() });
        harness.run_steps(2);
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad::default());
        harness.run_steps(2);
    };
    tap(&mut harness, 1 << 13);
    tap(&mut harness, 1 << 13);
    tap(&mut harness, 1 << 0);
    let state = harness.state_mut().dispatch("play.ui.state", &json!({ "id": menu }), None).unwrap();
    let title = state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone();
    assert_eq!(title, "Quitting", "the D-pad reached Quit and the face button pressed it");
    harness.state_mut().pad_for_tests = None;
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

/// A script moves the focus to a button and hears `focused:<name>` when the player moves it on with
/// the D-pad; the face button then presses the button the focus is on.
#[test]
fn with_a_gpu_a_script_focuses_an_interface_button_and_hears_where_the_d_pad_moves_the_focus() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-focus-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let layout = json!({
        "format": "bayleaf.interface", "version": 8,
        "root": { "kind": "panel", "style": { "width": "100%", "height": "100%", "columns": "2", "gap": "12px" }, "children": [
            { "kind": "text", "name": "Title", "text": "Pick one" },
            { "kind": "text", "name": "Spacer", "text": "" },
            { "kind": "button", "name": "Play", "text": "Play" },
            { "kind": "button", "name": "Quit", "text": "Quit" }
        ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "menu.bui", "layout": layout }), None);
    // On start, Play takes the focus; when Quit gets it, the title says so.
    let script = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "ui_focus" (func $focus (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "focused:Quit")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "On Quit")
            (data (i32.const 160) "Play")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_start") (drop (call $focus (call $self) (i32.const 160) (i32.const 4))))
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 12))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 7)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("menu.wasm"), script).unwrap();
    let made = editor
        .dispatch("scene.object.create", &json!({ "name": "Menu", "components": { "interface": { "layout": "menu.bui", "visible": true, "order": 0 }, "scripts": [{ "module": "menu.wasm" }] } }), None)
        .unwrap();
    let menu = made["id"].clone();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let state = |harness: &mut Harness<'static, Editor>| harness.state_mut().dispatch("play.ui.state", &json!({ "id": menu }), None).unwrap();
    assert_eq!(state(&mut harness)["focused"], "Play", "the script moved the focus");
    let focused = harness.query_all_by_label("Play").any(|n| n.is_focused());
    assert!(focused, "and the drawn button has it");
    let tap = |harness: &mut Harness<'static, Editor>, bit: u32| {
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad { buttons: bit, ..Default::default() });
        harness.run_steps(2);
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad::default());
        harness.run_steps(2);
    };
    // Right, from Play to Quit beside it in the grid.
    tap(&mut harness, 1 << 15);
    let now = state(&mut harness);
    assert_eq!(now["focused"], "Quit", "{now}");
    let title = now["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone();
    assert_eq!(title, "On Quit", "the script heard focused:Quit");
    harness.state_mut().pad_for_tests = None;
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_style_file_is_edited_rule_by_rule_in_the_inspector() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-style-edit-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interfaceStyle", "folder": "", "name": "look" }), None);
    let file = dir.join("look.bstyle");
    harness.state_mut().inspected_file = Some(crate::file_inspector::Inspected::new(file.clone()));
    harness.run_steps(2);
    let read = || bayleaf_interface::StyleSheet::load(&file).unwrap();
    assert!(harness.query_by_label("Every button").is_some(), "the starter's rule, by what it picks");
    let before = read().rules[0].set.len();

    harness.get_by_label("Add Property").click();
    harness.run();
    harness.get_by_label("fontSize").click();
    harness.run_steps(2);
    assert_eq!(read().rules[0].set.len(), before + 1, "{}", harness.state().status);
    assert!(read().rules[0].set.contains_key("fontSize"));

    harness.get_by_label("Add Rule").click();
    harness.run_steps(2);
    assert_eq!(read().rules.len(), 2);
    let removes: Vec<egui::Rect> = harness.query_all_by_label("Remove Rule").map(|n| n.rect()).collect();
    assert_eq!(removes.len(), 2);
    harness.query_all_by_label("Remove Rule").last().unwrap().click();
    harness.run_steps(2);
    assert_eq!(read().rules.len(), 1, "the new rule went again");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_second_world_panel_leaves_the_first_ones_text_as_it_was() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-two-panels-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // Two signs whose words share few letters, so their fonts' glyphs differ.
    for (file, words) in [("first.bui", "Hello there"), ("second.bui", "QUIZ JAX 0123456789 wvbk")] {
        let layout = json!({
            "format": "bayleaf.interface", "version": 1,
            "root": { "kind": "column", "style": { "width": "100%", "height": "100%", "background": "#203050ff", "alignItems": "center", "justify": "center" },
                "children": [{ "kind": "text", "text": words, "style": { "fontSize": "40px", "color": "#ffffffff" } }] }
        });
        editor.dispatch("ui.layout.set", &json!({ "path": file, "layout": layout }), None);
    }
    let sign = |editor: &mut Editor, name: &str, layout: &str, x: f64| {
        let interface =
            json!({ "layout": layout, "visible": true, "order": 0, "space": "world", "size": [1.6, 0.6], "pointsPerUnit": 200, "faceCamera": true });
        let transform = json!({ "position": [x, 1.8, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] });
        let made =
            editor.dispatch("scene.object.create", &json!({ "name": name, "components": { "transform": transform, "interface": interface } }), None).unwrap();
        bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap()
    };
    let first = sign(editor, "First", "first.bui", -0.9);
    // The first sign's middle, as the game shows it, while playing.
    let shown = |harness: &mut Harness<'static, Editor>| -> Vec<u8> {
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
        harness.run_steps(6);
        let view = harness.get_by_label("Game view, playing").rect();
        let at = {
            let scene = harness.state().session.scene();
            let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::shape(view.width() / view.height()));
            let world = scene.world_matrix(first).unwrap().w_axis.truncate();
            let clip = camera.view_proj() * camera.relative_point(world).extend(1.0);
            let ndc = clip.truncate() / clip.w;
            view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
        };
        let shot = picture(harness);
        keep_for_review(&shot, "world-panels-two");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
        harness.run_steps(2);
        let middle = egui::Rect::from_center_size(at, egui::vec2(view.width() * 0.12, view.height() * 0.03));
        let mut pixels = Vec::new();
        for y in middle.top() as u32..middle.bottom() as u32 {
            for x in middle.left() as u32..middle.right() as u32 {
                let i = ((y * shot.width + x) * 4) as usize;
                pixels.extend_from_slice(&shot.rgba[i..i + 3]);
            }
        }
        pixels
    };
    let alone = shown(&mut harness);
    let light = |p: &[u8]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
    let (darkest, lightest) = (alone.chunks(3).map(light).min().unwrap(), alone.chunks(3).map(light).max().unwrap());
    assert!(lightest > darkest + 300, "its light words show on its dark panel: {darkest}..{lightest}");
    sign(harness.state_mut(), "Second", "second.bui", 0.9);
    let beside = shown(&mut harness);
    let changed = alone.chunks(3).zip(beside.chunks(3)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    assert!(changed * 50 < alone.len() / 3, "the first sign's words look the same with a second sign beside it: {changed} pixels changed");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_wall_keeps_the_pointer_from_a_world_panel_and_the_keyboard_types_into_one() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-world-keys-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let field = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "style": { "width": "100%", "height": "100%", "background": "#203040ff", "alignItems": "center", "justify": "center" },
            "children": [ { "kind": "textField", "name": "Name", "style": { "width": "80%", "fontSize": "28px" } } ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "field.bui", "layout": field }), None);
    let button = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "style": { "width": "100%", "height": "100%", "background": "#402020ff", "alignItems": "center", "justify": "center" },
            "children": [ { "kind": "button", "name": "Hidden", "text": "Behind the wall", "style": { "width": "90%", "height": "80%" } } ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "button.bui", "layout": button }), None);
    let panel = |layout: &str, x: f64| {
        json!({
            "transform": { "position": [x, 1.6, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] },
            "interface": { "layout": layout, "visible": true, "order": 0, "space": "world", "size": [1.6, 0.8], "pointsPerUnit": 200, "faceCamera": true }
        })
    };
    let field_id = editor.dispatch("scene.object.create", &json!({ "name": "Field", "components": panel("field.bui", -1.0) }), None).unwrap()["id"].clone();
    let button_id = editor.dispatch("scene.object.create", &json!({ "name": "Behind", "components": panel("button.bui", 1.0) }), None).unwrap()["id"].clone();
    // A wall halfway between the camera and the second panel.
    let (eye, behind) = {
        let scene = editor.session.scene();
        let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::shape(16.0 / 9.0));
        let behind = scene.world_matrix(bayleaf_core::StableId::parse_hex(button_id.as_str().unwrap()).unwrap()).unwrap().w_axis.truncate();
        (camera.origin + camera.position.as_dvec3(), behind)
    };
    let wall = (eye + behind) * 0.5;
    editor.dispatch(
        "scene.object.create",
        &json!({ "name": "Wall", "components": { "transform": { "position": [wall.x, wall.y, wall.z], "rotation": [0.0, 0.0, 0.0], "scale": [1.5, 1.5, 1.5] }, "mesh": null } }),
        None,
    );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let on_screen = |harness: &Harness<'static, Editor>, id: &serde_json::Value| {
        let scene = harness.state().session.scene();
        let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::shape(view.width() / view.height()));
        let world = scene.world_matrix(bayleaf_core::StableId::parse_hex(id.as_str().unwrap()).unwrap()).unwrap().w_axis.truncate();
        let clip = camera.view_proj() * camera.relative_point(world).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let click = |harness: &mut Harness<'static, Editor>, at: egui::Pos2| {
        harness.input_mut().events.push(egui::Event::PointerMoved(at));
        harness.run_steps(2);
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run_steps(2);
        }
    };
    let shown = |harness: &mut Harness<'static, Editor>, id: &serde_json::Value, element: &str| {
        let state = harness.state_mut().dispatch("play.ui.state", &json!({ "id": id }), None).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == element).cloned().unwrap()
    };

    // The wall takes the click meant for the panel behind it: no message reaches its interface.
    let behind_at = on_screen(&harness, &button_id);
    click(&mut harness, behind_at);
    assert!(
        harness.state().session.interface_state(bayleaf_core::StableId::parse_hex(button_id.as_str().unwrap()).unwrap()).is_none(),
        "nothing reached the hidden panel"
    );

    // A click on the other panel's field gives it the keyboard; what is typed goes into it.
    let field_at = on_screen(&harness, &field_id);
    click(&mut harness, field_at);
    harness.input_mut().events.push(egui::Event::Text("Ada".to_owned()));
    harness.run_steps(3);
    assert_eq!(shown(&mut harness, &field_id, "Name")["text"], "Ada", "{}", harness.state().status);
    let picture_now = picture(&mut harness);
    keep_for_review(&picture_now, "world-interface-keyboard");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

/// An interface standing in the world keeps its focus with its scripts as the screen's does: a
/// script's `ui_focus` and `play.ui.focus` move the drawn focus there and give that panel the
/// gamepad, the D-pad moves on from it (the script hears `focused:<name>`), and the face button
/// presses the button the focus is on, while a HUD on the screen draws too.
#[test]
fn with_a_gpu_a_script_focuses_a_world_panel_s_button_and_the_gamepad_drives_that_panel() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-world-focus-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let layout = json!({
        "format": "bayleaf.interface", "version": 8,
        "root": { "kind": "panel", "style": { "width": "100%", "height": "100%", "columns": "2", "gap": "12px", "background": "#203050ff" }, "children": [
            { "kind": "text", "name": "Title", "text": "Pick one" },
            { "kind": "text", "name": "Spacer", "text": "" },
            { "kind": "button", "name": "Play", "text": "Play" },
            { "kind": "button", "name": "Quit", "text": "Quit" }
        ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "menu.bui", "layout": layout }), None);
    let hud = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "children": [ { "kind": "text", "name": "Score", "text": "Score 0" } ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "hud.bui", "layout": hud }), None);
    // On start, Play takes the focus; the title says when Quit gets it and when Play is pressed.
    let script = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "ui_focus" (func $focus (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "focused:Quit")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "On Quit")
            (data (i32.const 160) "Play")
            (data (i32.const 180) "pressed:Play")
            (data (i32.const 200) "Played")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_start") (drop (call $focus (call $self) (i32.const 160) (i32.const 4))))
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 12))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 7)))))
              (if (call $is (i32.const 180) (i32.const 12))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 200) (i32.const 6)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("menu.wasm"), script).unwrap();
    let interface =
        json!({ "layout": "menu.bui", "visible": true, "order": 0, "space": "world", "size": [2.4, 1.2], "pointsPerUnit": 200, "faceCamera": true });
    let transform = json!({ "position": [0.0, 1.8, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] });
    let made = editor
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Menu", "components": { "transform": transform, "interface": interface, "scripts": [{ "module": "menu.wasm" }] } }),
            None,
        )
        .unwrap();
    let menu = made["id"].clone();
    editor.dispatch(
        "scene.object.create",
        &json!({ "name": "Hud", "components": { "interface": { "layout": "hud.bui", "visible": true, "order": 0 } } }),
        None,
    );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let state = |harness: &mut Harness<'static, Editor>| harness.state_mut().dispatch("play.ui.state", &json!({ "id": menu }), None).unwrap();
    let title = |state: &serde_json::Value| state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone();
    assert_eq!(state(&mut harness)["focused"], "Play", "the script moved the focus");
    let tap = |harness: &mut Harness<'static, Editor>, bit: u32| {
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad { buttons: bit, ..Default::default() });
        harness.run_steps(2);
        harness.state_mut().pad_for_tests = Some(bayleaf_engine::script::Pad::default());
        harness.run_steps(2);
    };
    // Right, from Play to Quit beside it in the panel's grid.
    tap(&mut harness, 1 << 15);
    let now = state(&mut harness);
    assert_eq!(now["focused"], "Quit", "the D-pad drives the panel whose focus the script moved: {now}");
    assert_eq!(title(&now), "On Quit", "the script heard focused:Quit");
    // A command moves it back, and the face button presses what it is on.
    harness.state_mut().dispatch("play.ui.focus", &json!({ "id": menu, "element": "Play" }), None).unwrap();
    harness.run_steps(2);
    tap(&mut harness, 1 << 0);
    let now = state(&mut harness);
    assert_eq!(now["focused"], "Play", "{now}");
    assert_eq!(title(&now), "Played", "the face button pressed Play, where the command put the focus");
    harness.state_mut().pad_for_tests = None;
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dragging_a_row_in_the_interface_tree_moves_the_element_before_into_or_after_another() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-drag-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    let file = dir.join("menu.bui");
    harness.state_mut().open_interface(&file);
    harness.run_steps(2);
    let names = || bayleaf_interface::Layout::load(&file).unwrap().root.children.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let drag = |harness: &mut Harness<'static, Editor>, from: &str, to: &str, at: f32| {
        let (start, target) = (harness.get_by_label(from).rect(), harness.get_by_label(to).rect());
        let end = egui::pos2(target.center().x, target.top() + target.height() * at);
        harness.input_mut().events.push(egui::Event::PointerMoved(start.center()));
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: start.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(2);
        for step in 1..=4 {
            harness.input_mut().events.push(egui::Event::PointerMoved(start.center().lerp(end, step as f32 / 4.0)));
            harness.run_steps(1);
        }
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(3);
    };

    // Start dropped on Title's upper part goes before it.
    drag(&mut harness, "Button: Start", "Text: Title", 0.1);
    assert_eq!(names(), ["Start", "Title"], "{}", harness.state().status);
    // A panel added after them takes Title dropped on its middle.
    harness.get_by_label("Text: Title").click();
    harness.run();
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("Panel").click();
    harness.run_steps(2);
    assert_eq!(names().len(), 3);
    let panel = harness.query_all_by_label("Panel").map(|n| n.rect()).find(|r| r.width() > 100.0).is_some();
    assert!(panel, "the new panel has its row");
    drag(&mut harness, "Text: Title", "Panel", 0.5);
    let layout = bayleaf_interface::Layout::load(&file).unwrap();
    assert_eq!(layout.root.children.len(), 2, "Title left the root: {:?}", names());
    assert_eq!(layout.root.children[1].children[0].name, "Title", "and went into the panel");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_panels_keep_their_widths_while_the_mouse_moves_and_leave_the_preview_room() {
    // A wide window and a narrow one, so the panel's tab is narrow too.
    for width in [1440.0_f32, 820.0] {
        let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-widths-{width}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let mut harness = Harness::builder()
            .renderer(lazy_renderer())
            .with_size(egui::vec2(width, 760.0))
            .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
        harness.run();
        harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
        harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
        harness.state_mut().open_interface(&dir.join("menu.bui"));
        harness.run_steps(2);
        // The title has a style property, so its row with a remove button shows.
        harness.get_by_label("Text: Title").click();
        harness.run_steps(2);
        let fields = |harness: &Harness<'static, Editor>| harness.get_by_label("Element").rect();
        let preview = |harness: &Harness<'static, Editor>| harness.query_by_label("Interface preview").map(|n| n.rect().width()).unwrap_or(0.0);
        let before = fields(&harness);
        for step in 0..30 {
            harness.hover_at(before.center() + egui::vec2((step % 7) as f32 * 9.0, (step % 5) as f32 * 30.0));
            harness.run();
        }
        let after = fields(&harness);
        assert!((after.left() - before.left()).abs() < 1.0, "{width}: the fields' column grew from {before:?} to {after:?} as the mouse moved");
        assert!(preview(&harness) > 100.0, "{width}: the preview is squeezed to {}", preview(&harness));
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn the_mouse_back_and_forward_buttons_go_through_the_folders_opened_in_the_project_panel() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-folder-history-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art").join("trees")).unwrap();
    std::fs::create_dir_all(dir.join("sounds")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    let root = harness.state().project.current.clone();
    // However a folder opens, the panel remembers the one it left.
    for folder in [dir.join("art"), dir.join("art").join("trees")] {
        harness.state_mut().project.current = folder;
        harness.run();
    }
    let at = harness.get_by_label("Folder contents").rect().center();
    let press = |harness: &mut Harness<'static, Editor>, button: egui::PointerButton| {
        harness.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE });
        }
        harness.run();
    };
    let current = |harness: &Harness<'static, Editor>| harness.state().project.current.clone();
    press(&mut harness, egui::PointerButton::Extra1);
    assert_eq!(current(&harness), dir.join("art"), "back goes to the folder before");
    press(&mut harness, egui::PointerButton::Extra1);
    assert_eq!(current(&harness), root, "and on to the first");
    press(&mut harness, egui::PointerButton::Extra1);
    assert_eq!(current(&harness), root, "with nothing before it, back stays");
    press(&mut harness, egui::PointerButton::Extra2);
    assert_eq!(current(&harness), dir.join("art"), "forward goes the way back came");

    // Opening another folder forgets the way forward.
    harness.state_mut().project.current = dir.join("sounds");
    harness.run();
    press(&mut harness, egui::PointerButton::Extra2);
    assert_eq!(current(&harness), dir.join("sounds"));

    // From the keyboard: Alt+Left while a file or folder has it, without moving objects.
    harness.state_mut().project.current = dir.clone();
    harness.run();
    create_named(&mut harness, "First");
    create_named(&mut harness, "Second");
    harness.get_by_label("art, Folder").focus();
    harness.run();
    let roots = harness.state().session.scene().children(None).len();
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    harness.run();
    assert_eq!(current(&harness), dir.join("sounds"), "Alt+Left goes back");
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowRight);
    harness.run();
    assert_eq!(current(&harness), dir, "Alt+Right forward");
    assert_eq!(harness.state().session.scene().children(None).len(), roots, "the selected object did not move into the one before");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_script_cards_menu_opens_the_script_to_edit_or_says_why_not_and_removes_it() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-card-menu-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let graph = json!({ "format": "bayleaf.graph", "version": 6, "domain": "script", "nodes": [{ "id": 1, "kind": "start", "position": [0.0, 0.0] }] });
    let visual = dir.join("follow.bscript");
    std::fs::write(&visual, serde_json::to_string_pretty(&graph).unwrap()).unwrap();
    // A built module with no Rust source beside it.
    let built = dir.join("mover.wasm");
    std::fs::write(&built, b"\0asm\x01\0\0\0").unwrap();
    let mut harness = harness();
    let module = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let params = json!({ "name": "Player", "components": { "scripts": [{ "module": module(&visual) }, { "module": module(&built) }] } });
    harness.state_mut().dispatch("scene.object.create", &params, None);
    harness.run();
    let player = harness.state().selected.unwrap();

    // Right-clicking the card's title opens its menu; Edit Script opens the graph.
    let title = harness.get_by_label("Follow").rect().center();
    harness.hover_at(title);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos: title, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    harness.run();
    harness.get_by_label("Edit Script").click();
    harness.run();
    let open = harness.state().session.graph().and_then(|g| g.path.clone()).map(|p| p.canonicalize().unwrap());
    assert_eq!(open, Some(visual.canonicalize().unwrap()), "the visual script opens in its graph tab");

    // The same menu from its button: a script with nothing to edit has Edit Script turned off.
    harness.get_by_label("More for Mover").click();
    harness.run();
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Edit Script")).is_disabled(), "no source to open");
    harness.get_by_label("Remove").click();
    harness.run();
    let scripts = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(player).unwrap().0.clone();
    assert_eq!(scripts.len(), 1, "Remove in the menu removes that script");
    assert!(scripts[0].module.ends_with("follow.bscript"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_cards_menu_resets_it_from_the_keyboard_and_offers_reset_to_prefab_on_a_copy() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-reset-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    let mesh = |red: f32| json!({ "model": "shapes/Sphere.glb", "color": [red, 0.2, 0.3, 1], "metallic": 1, "roughness": 0.1 });
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("room.bscene") }), None).unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "components": { "mesh": mesh(0.1) } }), None).unwrap();
    harness.run();
    let lamp = harness.state().selected.unwrap();
    let red = |harness: &Harness<'static, Editor>| harness.state().session.scene().component(lamp, "mesh").unwrap()["color"][0].as_f64().unwrap();

    // By keyboard: the card's menu button, then Reset.
    harness.get_by_label("More for Mesh").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label("Reset to Prefab").is_none(), "a plain object resets to the defaults");
    harness.get_by_label("Reset").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let defaults = bayleaf_engine::scene::registry::ComponentRegistry::builtin().find("mesh").unwrap().default_value();
    assert_eq!(harness.state().session.scene().component(lamp, "mesh").unwrap(), defaults, "every field is back to its default");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert!((red(&harness) - 0.1).abs() < 1e-6, "one undo step brings the values back");

    // On a prefab copy the menu says it resets to the prefab, and does.
    harness.state_mut().dispatch("scene.prefab.create", &json!({ "id": lamp, "path": "lamp.bprefab" }), None).unwrap();
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": lamp, "component": "mesh", "value": mesh(0.7) }), None).unwrap();
    harness.run();
    harness.get_by_label("More for Mesh").click();
    harness.run();
    assert!(harness.query_by_label("Reset").is_none(), "the plain label is not offered on a copy");
    harness.get_by_label("Reset to Prefab").click();
    harness.run();
    assert!((red(&harness) - 0.1).abs() < 1e-6, "the prefab's colour, not the default");
    assert!(harness.state().status.contains("lamp.bprefab"), "the status says which values came back: {}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_native_build_shows_how_far_it_is_in_the_status_bar_and_says_how_it_went() {
    let mut harness = harness();
    let (progress, _stop, sender) = running_export(&mut harness, bayleaf_engine::export::Step::Building, 3, 10);
    harness.run();
    assert!(harness.query_by_label_contains("3 of 10 parts").is_some(), "the status bar shows the parts built, with the Export window closed");
    if let Ok(mut now) = progress.lock() {
        now.done = 7;
    }
    harness.run();
    assert!(harness.query_by_label_contains("7 of 10 parts").is_some(), "and follows the build");
    let result = json!({ "path": "out/My Game", "program": "out/My Game/My Game.exe" });
    sender.send(Ok(bayleaf_engine::export::Finished { result, lines: Vec::new() })).unwrap();
    harness.run();
    assert!(harness.state().exports.running.is_none(), "a finished build is over");
    assert!(harness.state().status.contains("out/My Game"), "the status says where it went: {}", harness.state().status);
}

#[test]
fn events_are_declared_given_values_and_placed_from_the_script_panel() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Event").click();
    harness.run();
    let g = graph(&harness);
    assert_eq!(g.events.len(), 1, "Add Event declares one");
    let name = g.events[0].name.clone();
    let on = g.nodes.iter().find(|n| n.kind == "eventStart").map(|n| n.id).expect("and places its On Event node");

    harness.get_by_label("Add Value").click();
    harness.run();
    harness.get_by_label("Number").click();
    harness.run();
    let g = graph(&harness);
    assert_eq!(g.event(&name).unwrap().params.len(), 1);
    assert_eq!(g.value(on, "params"), Some(&json!(["value:number"])), "the On Event node follows");

    harness.get_by_label(&format!("Trigger {name}")).click();
    harness.run();
    let trigger = graph(&harness).nodes.iter().find(|n| n.kind == "triggerEvent").map(|n| n.id).expect("Trigger places a Trigger Event node");
    assert_eq!(graph(&harness).value(trigger, "params"), Some(&json!(["value:number"])));
    assert_eq!(graph(&harness).value(trigger, "event"), Some(&json!(name)));
    assert!(harness.query_by_label_contains("this visual script compiles").is_some(), "{}", harness.state().status);
}

#[test]
fn another_scripts_event_is_subscribed_to_from_the_script_panel_with_its_component_linked() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-subscribe-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    // Another script of the project declares Died, bringing an amount.
    let health = json!({ "format": "bayleaf.graph", "version": 7, "domain": "script", "nodes": [],
        "events": [{ "name": "Died", "params": [{ "name": "amount", "type": "number" }] }] });
    std::fs::write(dir.join("scripts").join("health.bscript"), serde_json::to_string_pretty(&health).unwrap()).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    harness.run();
    harness.get_by_label("Other Scripts' Events").click();
    harness.run();
    harness.get_by_label("Died · Health").click();
    harness.run();
    harness.get_by_label("Subscribe").click();
    harness.run();
    let g = graph(&harness);
    let of = |kind: &str| g.nodes.iter().find(|n| n.kind == kind).unwrap_or_else(|| panic!("no {kind} node"));
    assert_eq!(of("getComponent").values.get("component"), Some(&json!("Health")), "a Get Component names the script");
    let subscribe = of("subscribeEvent");
    assert_eq!((subscribe.values.get("script"), subscribe.values.get("event")), (Some(&json!("Health")), Some(&json!("Died"))));
    assert_eq!(g.link_into(subscribe.id, "component").map(|l| l.from.node), Some(of("getComponent").id), "its component is linked");
    assert_eq!(of("componentEventStart").values.get("params"), Some(&json!(["amount:number"])), "On Component Event brings the event's values");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_property_becomes_a_list_in_the_panel_and_the_inspector_adds_to_each_objects_own() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-list-property-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    harness.run();
    harness.get_by_label("Add Property").click();
    harness.run();
    harness.get_by_label("Whole Number").click();
    harness.run();
    // Its type menu makes it a list; it starts empty, and the panel adds an item.
    harness.get_by_label("Type of count: Whole Number").click();
    harness.run();
    // The open menu's choice: the one drawn last, on top.
    harness.get_all_by_label("List").last().expect("the menu offers List").click();
    harness.run();
    assert!(harness.query_by_label("Type of count: List of Whole Number").is_some(), "the button says what it holds now");
    harness.key_press(egui::Key::Escape);
    harness.run();
    let declared = graph(&harness).property("count").cloned().unwrap();
    assert_eq!((declared.shape, declared.default.clone()), (bayleaf_engine::graph::Shape::List, json!([])), "a list of whole numbers, empty");
    harness.get_by_label("Add an item to count").click();
    harness.run();
    assert_eq!(graph(&harness).property("count").map(|p| p.default.clone()), Some(json!([0])));
    // A list has list nodes, not Get and Set.
    assert!(harness.query_by_label("Get property count").is_none());
    harness.get_by_label("Place a node for count").click();
    harness.run();
    harness.get_by_label("List Length").click();
    harness.run();
    let length = graph(&harness).nodes.iter().find(|n| n.kind == "listLength").cloned().expect("Place Node places it");
    assert_eq!(length.values.get("item"), Some(&json!(["whole", "text"])), "holding what the list holds");
    harness.state_mut().dispatch("graph.save", &json!({ "path": dir.join("waves.bscript") }), None);

    // An object with the script has its own list, starting as the default, and adds to it.
    let editor = harness.state_mut();
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Spawner" }), None).unwrap()["id"].as_str().map(str::to_owned).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.dispatch("scene.script.add", &json!({ "id": id, "module": "waves.bscript" }), None);
    editor.select_only(Some(id));
    harness.run();
    harness.get_by_label("Add an item to Count").click();
    harness.run();
    let scripts = harness.state().session.scene().get::<bayleaf_engine::scene::components::Scripts>(id).cloned().unwrap();
    let two = bayleaf_engine::scene::components::PropertyValue::List { list: vec![bayleaf_engine::scene::components::PropertyValue::Number(0.0); 2] };
    assert_eq!(scripts.0[0].properties.get("count"), Some(&two), "the default's item and the added one");
    assert!(harness.query_by_label("Remove item 1 of Count").is_some(), "each item can be taken out");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_variables_type_changes_from_its_menu_and_its_nodes_follow() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Variable").click();
    harness.run();
    harness.get_by_label("Number").click();
    harness.run();
    harness.get_by_label("Get number").click();
    harness.run();
    // The button beside the name opens its menu from the keyboard as well.
    harness.get_by_label("Type of number: Number").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_all_by_label("Map").next().is_some(), "the menu offers the kinds too");
    harness.get_all_by_label("Text").last().expect("the menu offers Text").click();
    harness.run();
    assert!(harness.query_by_label("Type of number: Text").is_some(), "the button says what it holds now");
    let g = graph(&harness);
    assert_eq!(g.variable("number").map(|v| v.ty), Some(bayleaf_engine::graph::VariableType::Text));
    assert!(
        g.nodes.iter().any(|n| n.kind == "variable" && bayleaf_engine::script::visual::item_type(n) == bayleaf_engine::graph::VariableType::Text),
        "its Get node reads text now"
    );
    assert!(harness.query_by_label_contains("this visual script compiles").is_some(), "{}", harness.state().status);
}

#[test]
fn list_pins_say_what_their_list_holds_and_a_fresh_list_node_has_its_value_pin() {
    let mut harness = graph_harness("script");
    let editor = harness.state_mut();
    editor.dispatch("graph.variable.add", &json!({ "name": "words", "type": "text", "shape": "list" }), None);
    let get = editor.dispatch("graph.node.add", &json!({ "kind": "getList", "position": [0, 0] }), None).unwrap()["node"].clone();
    editor.dispatch("graph.node.set", &json!({ "node": get, "name": "item", "value": ["text"] }), None);
    editor.dispatch("graph.node.set", &json!({ "node": get, "name": "name", "value": "words" }), None);
    editor.dispatch("graph.node.add", &json!({ "kind": "listAdd", "position": [0, 200] }), None);
    harness.run();
    assert!(harness.query_by_label_contains("List (List of Text) of Get List").is_some(), "the list pin says it is a list of text");
    // A list node just placed already has its list and its value, as numbers until it takes another type.
    assert!(harness.query_by_label_contains("List (List of Number) of Add to List").is_some());
    assert!(harness.query_by_label_contains("Value (Number) of Add to List").is_some());
}

#[test]
fn a_maps_keys_type_is_chosen_from_its_type_menu() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("graph.variable.add", &json!({ "name": "waves", "type": "text", "shape": "map" }), None);
    harness.run();
    // One button beside the name says what it holds, and its menu changes the type, the kind and the keys.
    harness.get_by_label("Type of waves: Map from Text to Text").click();
    harness.run();
    harness.get_by_label("Keys: Text").click();
    harness.run();
    // The keys' menu, drawn last, on top.
    harness.get_all_by_label("Whole Number").last().expect("the menu offers Whole Number keys").click();
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    let variable = graph(&harness).variable("waves").cloned().unwrap();
    assert_eq!(variable.key, bayleaf_engine::graph::VariableType::WholeNumber, "the map's keys are whole numbers now");
    // A key it adds is one of that type.
    harness.get_by_label("Add a key to waves").click();
    harness.run();
    assert_eq!(graph(&harness).variable("waves").map(|v| v.start.clone()), Some(json!({ "0": "" })));
    assert!(harness.query_by_label("Type of waves: Map from Whole Number to Text").is_some());
}

#[test]
fn data_files_show_their_shape_s_fields_in_groups_and_resets_and_new_fields_are_saved() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-data-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let shape = json!({ "fields": [
        { "name": "hp", "type": "number", "default": 100.0, "group": "Combat" },
        { "name": "drop", "type": "prefab", "default": "" },
    ] });
    assert!(harness.state_mut().dispatch("data.shape.set", &json!({ "path": "Enemy.bshape", "shape": shape }), None).is_some());
    let data = json!({ "shape": "Enemy.bshape", "values": { "hp": 40.0 } });
    assert!(harness.state_mut().dispatch("data.set", &json!({ "path": "Goblin.bdata", "data": data }), None).is_some());
    let hp = |harness: &mut Harness<'static, Editor>| {
        let read = harness.state_mut().dispatch("data.get", &json!({ "path": "Goblin.bdata" }), None).unwrap();
        (read["fields"][0]["value"].clone(), read["fields"][0]["set"].clone())
    };

    // The data file shows its shape's fields, a group's under its title, each with a reset.
    harness.state_mut().inspect_file(dir.join("Goblin.bdata"));
    harness.run_steps(2);
    assert!(harness.query_by_label("Combat").is_some(), "the group's title");
    assert!(harness.query_by_label("Hp").is_some() && harness.query_by_label("Drop").is_some(), "a row per field");
    harness.get_by_label("Reset Hp").click();
    harness.run_steps(2);
    assert_eq!(hp(&mut harness), (json!(100.0), json!(false)), "reset returns the field to the shape's default");

    // The shape: Add Field writes a third field, which the data file then shows.
    harness.state_mut().inspect_file(dir.join("Enemy.bshape"));
    harness.run_steps(2);
    // By keyboard: the button is below the fold of the Inspector's scroll area.
    harness.get_by_label("Add Field").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let fields = harness.state_mut().dispatch("data.shape.get", &json!({ "path": "Enemy.bshape" }), None).unwrap()["shape"]["fields"].clone();
    assert_eq!(fields.as_array().map(Vec::len), Some(3));
    harness.state_mut().inspect_file(dir.join("Goblin.bdata"));
    harness.run_steps(2);
    assert!(harness.query_by_label("Field").is_some(), "the new field shows in the data file");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_enum_made_from_the_create_menu_gives_a_data_field_its_names_as_choices() {
    let (mut harness, dir) = project_harness("enum");
    start_new(&mut harness, "New Enum");
    harness.get_by_label("Name of the new enum").type_text("Difficulty");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let names = |harness: &mut Harness<'static, Editor>| {
        harness.state_mut().dispatch("enum.get", &json!({ "path": "Difficulty.benum" }), None).unwrap()["values"].clone()
    };
    let before = names(&mut harness).as_array().map_or(0, Vec::len);
    assert!(before > 0, "the new enum starts with names");

    // Its names are edited in the Inspector: Add Name writes one more.
    assert!(harness.query_by_label("Name 1").is_some(), "each name's field is named by its place");
    harness.get_by_label("Add Name").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(names(&mut harness).as_array().map(Vec::len), Some(before + 1));
    harness.state_mut().dispatch("enum.set", &json!({ "path": "Difficulty.benum", "values": ["Easy", "Normal", "Hard"] }), None);

    // A shape's text field takes its choices from the enum, chosen in the shape editor.
    let shape = json!({ "fields": [{ "name": "level", "type": "text", "default": "" }] });
    assert!(harness.state_mut().dispatch("data.shape.set", &json!({ "path": "Level.bshape", "shape": shape }), None).is_some());
    harness.state_mut().inspect_file(dir.join("Level.bshape"));
    harness.run_steps(2);
    harness.get_by_label("Choices from").click();
    harness.run();
    harness.get_by_label("Difficulty.benum").click();
    harness.run_steps(2);
    let field = harness.state_mut().dispatch("data.shape.get", &json!({ "path": "Level.bshape" }), None).unwrap()["shape"]["fields"][0].clone();
    assert_eq!(field["choicesFrom"], json!("Difficulty.benum"));
    assert_eq!(field["default"], json!("Easy"), "a text default that is none of the names becomes the first");

    // A data file of the shape offers the enum's names for the field.
    let data = json!({ "shape": "Level.bshape", "values": {} });
    assert!(harness.state_mut().dispatch("data.set", &json!({ "path": "Castle.bdata", "data": data }), None).is_some());
    harness.state_mut().inspect_file(dir.join("Castle.bdata"));
    harness.run_steps(2);
    harness.get_by_label("Level").click();
    harness.run();
    harness.get_by_label("Hard").click();
    harness.run_steps(2);
    let read = harness.state_mut().dispatch("data.get", &json!({ "path": "Castle.bdata" }), None).unwrap();
    assert_eq!(read["fields"][0]["value"], json!("Hard"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_enum_of_flags_lets_a_whole_number_field_hold_several_of_its_names() {
    let (mut harness, dir) = project_harness("flags");
    let enum_get = |harness: &mut Harness<'static, Editor>| harness.state_mut().dispatch("enum.get", &json!({ "path": "Elements.benum" }), None).unwrap();
    harness.state_mut().dispatch("enum.set", &json!({ "path": "Elements.benum", "values": ["Fire", "Ice", "Poison"] }), None).unwrap();

    // Flags are turned on in the enum's Inspector.
    harness.state_mut().inspect_file(dir.join("Elements.benum"));
    harness.run_steps(2);
    harness.get_by_label("Flags").click();
    harness.run_steps(2);
    assert_eq!(enum_get(&mut harness)["flags"], json!(true));

    // A data file's whole number field ticks any of its names; the list stays open between ticks.
    let shape = json!({ "fields": [{ "name": "element", "type": "whole", "default": 0, "choicesFrom": "Elements.benum" }] });
    assert!(harness.state_mut().dispatch("data.shape.set", &json!({ "path": "Weapon.bshape", "shape": shape }), None).is_some());
    let data = json!({ "shape": "Weapon.bshape", "values": {} });
    assert!(harness.state_mut().dispatch("data.set", &json!({ "path": "Sword.bdata", "data": data }), None).is_some());
    harness.state_mut().inspect_file(dir.join("Sword.bdata"));
    harness.run_steps(2);
    harness.get_by_label("Element").click();
    harness.run();
    harness.get_by_label("Fire").click();
    harness.run_steps(2);
    harness.get_by_label("Poison").click();
    harness.run_steps(2);
    let value = |harness: &mut Harness<'static, Editor>| {
        harness.state_mut().dispatch("data.get", &json!({ "path": "Sword.bdata" }), None).unwrap()["fields"][0]["value"].clone()
    };
    let (fire, poison) = (bayleaf_engine::scene::enums::flag_bit(0).unwrap(), bayleaf_engine::scene::enums::flag_bit(2).unwrap());
    assert_eq!(value(&mut harness).as_f64(), Some((fire | poison) as f64), "both flags held");
    harness.get_by_label("Fire").click();
    harness.run_steps(2);
    assert_eq!(value(&mut harness).as_f64(), Some(poison as f64), "unticking one leaves the other");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_text_item_in_a_list_property_keeps_the_script_panel_its_width() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("graph.property.add", &json!({ "name": "names", "type": "text", "shape": "list" }), None);
    harness.run();
    let edge = |harness: &Harness<'static, Editor>| harness.get_by_label("Type of names: List of Text").rect().right();
    let before = edge(&harness);
    harness.get_by_label("Add an item to names").click();
    harness.run();
    // A widening row grows the panel a little more every frame, so look again after a few.
    for _ in 0..5 {
        harness.run();
    }
    assert_eq!(graph(&harness).property("names").map(|p| p.default.clone()), Some(json!([""])));
    assert!((edge(&harness) - before).abs() < 0.5, "the panel's right edge moved from {before} to {}", edge(&harness));
    let remove = harness.get_by_label("Remove names item 0").rect();
    assert!(remove.right() <= before + 0.5, "× ends at {} past the panel's edge {before}", remove.right());
}

#[test]
fn a_vector_inputs_fields_take_a_row_of_their_own_inside_the_node() {
    let mut harness = graph_harness("script");
    let node = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "raycast", "position": [40.0, 40.0] }), None).unwrap()["node"].clone();
    harness.run();
    let title = harness.get_by_label_contains(&format!("Cast Ray node {node}")).rect();
    let outputs: Vec<egui::Rect> = harness.query_all_by_label_contains("Output Hit").map(|o| o.rect()).collect();
    assert!(!outputs.is_empty(), "the node's outputs are shown");
    for axis in ["X", "Y", "Z"] {
        let field = harness.get_by_label(&format!("Origin of Cast Ray {node} {axis}")).rect();
        assert!(field.left() >= title.left() && field.right() <= title.right(), "Origin {axis} ({field:?}) is inside the node ({title:?})");
        for output in &outputs {
            assert!(field.bottom() <= output.top() || field.top() >= output.bottom(), "Origin {axis} ({field:?}) shares a row with an output ({output:?})");
        }
    }
}

#[test]
fn a_module_turned_off_in_project_settings_leaves_add_component_and_its_cards_say_so() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-modules-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    create_named(&mut harness, "Crate");
    let crate_id = harness.state().selected.unwrap();
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": crate_id.to_hex(), "component": "rigidBody" }), None).unwrap();
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Modules").click();
    harness.run();
    // Project Settings > Modules opens the Modules window, where the modules are switched.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Open Modules…").click();
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::Switch, "3D Physics").click();
    harness.run_steps(2);
    let listed = harness.state_mut().dispatch("project.modules", &json!({}), None).unwrap();
    let physics = listed["modules"].as_array().unwrap().iter().find(|m| m["id"] == "physics").unwrap().clone();
    assert_eq!(physics["on"], false, "the switch turns the module off in the project");
    assert!(harness.query_by_label_contains("1 object in this scene uses it").is_some(), "the window says what the scene keeps of it");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Close").click();
    harness.run();
    assert!(harness.state().modules_window.is_none(), "Close closes the window");

    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Needs the 3D Physics module").is_some(), "the kept Rigid Body says why it does nothing");
    // Other panels may show the words too; the open menu adds no Physics 3D folder of its own.
    let physics_labels = |harness: &Harness<'static, Editor>| harness.query_all_by_label("Physics 3D").count();
    let before = physics_labels(&harness);
    harness.get_by_label("Add Component").click();
    harness.run();
    assert!(harness.query_by_label("Rendering").is_some(), "the menu is open");
    assert_eq!(physics_labels(&harness), before, "Add Component no longer offers the module's components");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_module_turned_on_later_brings_what_it_needs_and_its_colliders_join_add_component() {
    for (start, module, folder, collider) in [("2d", "3D Physics", "Physics 3D", "Collider"), ("3d", "2D Physics", "Physics 2D", "Collider 2D")] {
        let mut harness = harness();
        let dir = std::env::temp_dir().join(format!("bayleaf-ui-later-{start}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": start }), None).unwrap();
        create_named(&mut harness, "Crate");
        let search = |harness: &mut Harness<'static, Editor>| {
            harness.get_by_label("Add Component").click();
            harness.run();
            harness.get_by_label("Search components").type_text("collider");
            harness.run();
            let found = harness.query_by_label(&format!("{collider}, in {folder}")).is_some();
            harness.key_press(egui::Key::Escape);
            harness.run();
            found
        };
        assert!(!search(&mut harness), "a {start} project starts without {module}");

        open_modules_window(&mut harness);
        harness.get_by_role_and_label(egui::accesskit::Role::Switch, module).scroll_to_me();
        harness.run();
        let switch = harness.get_by_role_and_label(egui::accesskit::Role::Switch, module);
        assert!(!egui_kittest::kittest::NodeT::accesskit_node(&switch).is_disabled(), "{module} can be turned on in a {start} project");
        switch.click();
        harness.run_steps(2);
        harness.get_by_role_and_label(egui::accesskit::Role::Button, "Close").click();
        harness.run();
        harness.state_mut().show_panel(crate::Panel::Inspector);
        harness.run_steps(2);
        assert!(search(&mut harness), "{collider} is offered under {folder} at once");
        std::fs::remove_dir_all(&dir).ok();
    }

    // A module that needs another brings it along.
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-later-needs-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": "3d" }), None).unwrap();
    open_modules_window(&mut harness);
    harness.get_by_role_and_label(egui::accesskit::Role::Switch, "Tile Maps").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Switch, "Tile Maps").click();
    harness.run_steps(2);
    assert!(module_on(&mut harness, "tilemap") && module_on(&mut harness, "render2d"), "Tile Maps came with 2D Drawing");
    assert!(harness.query_by_label("Tile Maps is on, with 2D Drawing, which it needs.").is_some(), "and the window says so");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_compact_view_puts_the_project_panels_files_closer_together() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-compact-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().project.current = dir.clone();
    harness.run_steps(2);
    let spacing = |harness: &Harness<'static, Editor>| {
        let (a, b) = (harness.get_by_label("assets, Folder").rect(), harness.get_by_label("input, Folder").rect());
        assert!((a.top() - b.top()).abs() < 1.0, "the two folders share a row");
        b.left() - a.left()
    };
    let roomy = spacing(&harness);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Preferences")))
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    harness.get_by_label("Compact view").click();
    harness.run_steps(2);
    assert!(harness.state().personalization.compact, "the switch turned it on");
    crate::dock::set_open(&mut harness.state_mut().dock, crate::Panel::ProjectSettings, false);
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(3);
    let compact = spacing(&harness);
    assert!(compact < roomy - 8.0, "files sit closer together: {roomy} then {compact}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn personalization_turns_the_hierarchys_lines_to_nested_objects_and_its_striped_rows_off() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let holder = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Holder" }), None).unwrap()["id"].clone();
    for name in ["Inner A", "Inner B"] {
        harness.state_mut().dispatch("scene.object.create", &json!({ "name": name, "parent": holder }), None);
    }
    harness.run_steps(3);
    let inner = harness.get_by_label("Inner A").rect();
    let last = harness.get_by_label("Inner B").rect();
    // The last child's row begins at its name: the switches stand in their column at the left.
    let begins = last.left();
    // Left of where the last child's row begins, where the line from its parent turns to it (an
    // unstriped row); and the far end of the second object row, which is striped.
    let lane = egui::Rect::from_x_y_ranges(begins - 28.0..=begins - 1.0, last.y_range());
    let row_end = egui::Rect::from_x_y_ranges(inner.right() - 12.0..=inner.right() - 2.0, inner.y_range().shrink(2.0));
    let shade = |picture: &Picture| {
        let (x, y) = (row_end.center().x as u32, row_end.center().y as u32);
        let at = ((y * picture.width + x) * 4) as usize;
        picture.rgba[at..at + 3].to_vec()
    };
    let before = picture(&mut harness);
    keep_for_review(&before, "personalization-on");

    // Project Settings > Preferences, with no project open: the switches are the person's own.
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Preferences").click();
    harness.run_steps(2);
    harness.get_by_label("Lines to nested objects").click();
    harness.get_by_label("Striped rows").click();
    harness.run_steps(2);
    let chosen = harness.state().personalization;
    assert!(!chosen.tree_lines && !chosen.stripes, "both switches turned off");
    // Closed again, so the picture shows the Hierarchy as before.
    crate::dock::set_open(&mut harness.state_mut().dock, crate::Panel::ProjectSettings, false);
    harness.run_steps(3);
    let after = picture(&mut harness);
    keep_for_review(&after, "personalization-off");
    // The line is one pixel wide: every pixel of the lane is compared.
    let changed = (lane.top() as u32..lane.bottom() as u32)
        .flat_map(|y| (lane.left() as u32..lane.right() as u32).map(move |x| ((y * before.width + x) * 4) as usize))
        .filter(|&at| before.rgba[at..at + 3] != after.rgba[at..at + 3])
        .count();
    assert!(changed >= 10, "the line to the nested object goes ({changed} pixels changed)");
    assert_ne!(shade(&before), shade(&after), "the striped row loses its shade");

    // Kept with the editor's settings, it comes back.
    let text = harness.state().personalization_text();
    let mut editor = Editor::default();
    editor.restore_personalization(&text);
    assert_eq!(editor.personalization, harness.state().personalization);
}

#[test]
fn an_image_is_cut_into_a_tile_set_whose_tiles_are_chosen_by_keyboard_and_marked_solid() {
    let (mut harness, dir) = project_harness("tile-set");
    bayleaf_render::Image { width: 32, height: 16, pixels: vec![180; 32 * 16 * 4] }.write_png(&dir.join("ground.png")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    harness.get_by_label("ground, Image").click();
    harness.run();
    harness.get_by_label("Make Tile Set").click();
    harness.run_steps(2);
    let path = dir.join("ground.btileset");
    let set = bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap();
    assert_eq!((set.columns, set.rows), (2, 1), "cut by the tile size asked for");
    assert!(harness.state().inspected_file.as_ref().is_some_and(|f| f.path == path), "the new tile set takes the Inspector");

    harness.get_by_label_contains("Tiles: tile 0 of 2").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    let palette = harness.get_by_label_contains("Tiles: tile 1 of 2");
    assert!(palette.is_focused(), "the arrow keys move the chosen tile and keep focus in the palette");
    harness.get_by_label("Solid").click();
    harness.run_steps(2);
    assert_eq!(bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap().solid, vec![1], "the chosen tile is solid");
    assert!(harness.query_by_label_contains("Tiles: tile 1 of 2, solid").is_some(), "and the palette says so");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_numbered_frame_makes_a_sprite_sheet_that_updates_from_its_frames_and_plays_its_clips() {
    let (mut harness, dir) = project_harness("sequence");
    let frame = |x0: usize| {
        let mut pixels = vec![0u8; 16 * 16 * 4];
        for y in 8..16 {
            for x in x0..x0 + 4 {
                pixels[(y * 16 + x) * 4..][..4].copy_from_slice(&[40, 160, 220, 255]);
            }
        }
        bayleaf_render::Image { width: 16, height: 16, pixels }
    };
    frame(4).write_png(&dir.join("walk_0001.png")).unwrap();
    frame(6).write_png(&dir.join("walk_0002.png")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    harness.get_by_label("walk_0001, Image").click();
    harness.run();
    assert!(harness.query_by_label("Frame 1 of the sequence walk").is_some(), "the card knows the frame's sequence");
    harness.get_by_label("Stands on the frame's bottom edge").click();
    harness.run();
    harness.get_by_label("Make Sprite Sheet").click();
    harness.run_steps(2);
    let path = dir.join("walk.btileset");
    let set = bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap();
    assert_eq!(set.clips.len(), 1, "a clip for the sequence");
    assert_eq!(set.clips[0].frames.len(), 2);
    assert!(set.pivot[1].abs() < 1e-6, "standing on the bottom edge: {:?}", set.pivot);
    assert!(harness.state().inspected_file.as_ref().is_some_and(|f| f.path == path), "the sheet takes the Inspector");

    // Rendered again with a frame more.
    frame(8).write_png(&dir.join("walk_0003.png")).unwrap();
    harness.get_by_label("Update from Frames").click();
    harness.run_steps(2);
    assert_eq!(bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap().clips[0].frames.len(), 3, "made again with the new frame");
    assert!(harness.state().inspected_file.as_ref().is_some_and(|f| f.path == path), "still shown");

    // Placed, its Sprite Animation plays the sheet's clips until they are copied in to change.
    let placed = harness.state_mut().dispatch("scene.file.place", &json!({ "path": "walk.btileset" }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();
    harness.state_mut().inspected_file = None;
    harness.state_mut().select_only(Some(id));
    harness.run_steps(2);
    assert!(harness.query_by_label("Plays the sheet's clips: walk").is_some(), "the card says whose clips play");
    harness.get_by_label("Edit Here").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let animation = harness.state().session.scene().get::<bayleaf_engine::scene::components::SpriteAnimation>(id).cloned().unwrap();
    assert_eq!(animation.clips.len(), 1, "copied in, to change");
    assert!(harness.query_by_label("Plays the sheet's clips: walk").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_map_card_counts_its_cells_and_fills_a_rectangle_without_a_mouse() {
    let (mut harness, dir) = project_harness("tile-map");
    bayleaf_render::Image { width: 16, height: 16, pixels: vec![90; 16 * 16 * 4] }.write_png(&dir.join("rock.png")).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("tileset.create", &json!({ "image": "rock.png", "tileSize": [8, 8] }), None).unwrap();
    let map = json!({ "tileSet": "rock.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 0, "order": 0, "cells": [] });
    editor.dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "tileMap": map } }), None);
    editor.project.rescan_soon();
    harness.run_steps(2);
    assert!(harness.query_by_label("0 cells painted").is_some(), "the card counts the cells instead of listing them");
    assert!(harness.query_all_by_label("Tile Set").any(|n| n.value().as_deref() == Some("rock.btileset")), "the tile set is picked from the project");
    let id = harness.state().selected.unwrap();
    let editor = harness.state_mut();
    editor.tiles.brush.tile = 3;
    editor.tiles.brush.to = [2, 1];
    harness.run();
    harness.get_by_label("Fill Cells").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let cells = harness.state().session.scene().get::<bayleaf_engine::scene::components::TileMap>(id).unwrap().tile_layers[0].cells.clone();
    assert_eq!(cells.len(), 6, "every cell of the rectangle ({})", harness.state().status);
    assert!(cells.iter().all(|c| c[2] == 3), "with the chosen tile");
    assert!(harness.query_by_label("6 cells painted").is_some());
    assert!(harness.query_by_label_contains("Filled from 0, 0 to 2, 1").is_some(), "what happened is read out");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_map_card_adds_a_layer_paints_on_it_and_hides_it_by_keyboard() {
    use bayleaf_engine::scene::components::TileMap;
    use egui_kittest::kittest::NodeT as _;
    let (mut harness, dir) = project_harness("tile-layers");
    bayleaf_render::Image { width: 16, height: 16, pixels: vec![90; 16 * 16 * 4] }.write_png(&dir.join("rock.png")).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("tileset.create", &json!({ "image": "rock.png", "tileSize": [8, 8] }), None).unwrap();
    let map = json!({ "tileSet": "rock.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1] });
    editor.dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "tileMap": map } }), None);
    editor.project.rescan_soon();
    harness.run_steps(2);
    let id = harness.state().selected.unwrap();
    let press = |harness: &mut Harness<'static, Editor>, label: &str, key: egui::Key| {
        harness.get_by_label(label).focus();
        harness.run();
        harness.key_press(key);
        harness.run_steps(2);
    };
    press(&mut harness, "Add Layer", egui::Key::Enter);
    let layers = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<TileMap>(id).unwrap().tile_layers.clone();
    assert_eq!(layers(&harness).iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Layer 1", "Layer 2"]);
    assert!(harness.get_by_label("Layer 2").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True), "the new layer is the one painted on");
    harness.state_mut().tiles.brush.tile = 2;
    harness.run();
    press(&mut harness, "Fill Cells", egui::Key::Enter);
    let painted = layers(&harness);
    assert!(painted[0].cells.is_empty() && painted[1].cells == [[0, 0, 2]], "the fill went to the chosen layer: {painted:?}");
    press(&mut harness, "Visible: Layer 2", egui::Key::Space);
    assert!(!layers(&harness)[1].visible, "the checkbox hides it");
    assert_eq!(harness.get_by_label("Visible: Layer 2").accesskit_node().toggled(), Some(egui::accesskit::Toggled::False), "and says so");
    press(&mut harness, "Move Layer Down", egui::Key::Enter);
    assert_eq!(layers(&harness)[0].name, "Layer 2", "moved under the other");
    assert!(harness.get_by_label("Layer 2").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True), "and still chosen");
    press(&mut harness, "Remove Layer", egui::Key::Enter);
    assert_eq!(layers(&harness).len(), 1);
    assert!(harness.query_by_label("Remove Layer").is_some_and(|b| b.accesskit_node().is_disabled()), "the last layer stays");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_set_card_makes_a_joined_group_and_animates_the_chosen_tile_without_a_mouse() {
    use bayleaf_engine::scene::tiles::{JoinKind, TileFrame, TileSet};
    let (mut harness, dir) = project_harness("tile-rules");
    bayleaf_render::Image { width: 32, height: 32, pixels: vec![120; 32 * 32 * 4] }.write_png(&dir.join("ground.png")).unwrap();
    harness.state_mut().dispatch("tileset.create", &json!({ "image": "ground.png", "tileSize": [8, 8] }), None).unwrap();
    let path = dir.join("ground.btileset");
    harness.state_mut().inspect_file(path.clone());
    harness.run_steps(2);
    harness.get_by_label("Group name").focus();
    harness.run();
    harness.get_by_label("Group name").type_text("Grass");
    harness.run();
    harness.get_by_label("Add Group from Tile 0").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let set = TileSet::load(&path).unwrap();
    assert_eq!(set.groups.len(), 1, "{}", harness.state().status);
    assert_eq!((set.groups[0].name.as_str(), set.groups[0].kind, set.groups[0].tiles.len()), ("Grass", JoinKind::Sides, 16));
    assert!(harness.query_by_label_contains("Tiles: tile 0 of 16, in the group Grass").is_some(), "the palette names a tile's group");

    harness.get_by_label_contains("Tiles: tile 0 of 16").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    // The frame's tile steps up by one from the keyboard.
    harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Shows tile").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    harness.get_by_label("Add Frame").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let set = TileSet::load(&path).unwrap();
    let frames = set.animation(1).map(|a| a.frames.clone());
    assert_eq!(frames, Some(vec![TileFrame { tile: 1, seconds: 0.25 }]), "a frame for the chosen tile, showing the tile stepped to");
    assert!(harness.query_by_label_contains("Tiles: tile 1 of 16, animated").is_some(), "the palette says it is animated");
    harness.get_by_label("Remove frame 1").click();
    harness.run_steps(2);
    assert!(TileSet::load(&path).unwrap().animated.is_empty(), "its last frame removed, it is still");
    harness.get_by_label("Remove Grass").click();
    harness.run_steps(2);
    assert!(TileSet::load(&path).unwrap().groups.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_dragging_over_the_2d_scene_view_paints_the_selected_tile_map_in_one_step() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    let map = json!({ "tileSet": "", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 0, "order": 0, "cells": [] });
    let id = editor.dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "tileMap": map } }), None).unwrap()["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    editor.scene_view.orbit.flat = true;
    editor.tiles.brush.painting = true;
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let (from, to) = (view.center() - egui::vec2(120.0, 0.0), view.center() + egui::vec2(120.0, 0.0));
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=8 {
        harness.hover_at(from + (to - from) * (step as f32 / 8.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    let cells = |harness: &Harness<'static, Editor>| {
        harness.state().session.scene().get::<bayleaf_engine::scene::components::TileMap>(id).unwrap().tile_layers[0].cells.clone()
    };
    let painted = cells(&harness);
    assert!(painted.len() >= 2, "the drag painted a row of cells: {painted:?}");
    assert!(painted.windows(2).all(|p| p[0][1] == p[1][1] && p[1][0] == p[0][0] + 1), "side by side, with no gaps: {painted:?}");
    assert_eq!(harness.state().selected, Some(id), "painting does not change the selection");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert!(cells(&harness).is_empty(), "the stroke is one undo step");
}

#[test]
fn with_a_gpu_the_scene_palette_offers_the_selections_tools_and_edit_collider_moves_one_side() {
    use bayleaf_engine::scene::components::{Collider2d, TileMap};
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    let wall = serde_json::to_value(Collider2d { size: [2.0, 2.0], ..Collider2d::default() }).unwrap();
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Wall", "components": { "collider2d": wall } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 2.0);
    harness.run_steps(2);
    let tool = |harness: &Harness<'static, Editor>, name: &str| harness.query_by_label(name).is_some();
    assert!(["Move Tool", "Rotate Tool", "Scale Tool", "Edit Collider"].iter().all(|n| tool(&harness, n)), "the handles, and the collider's tool");
    assert!(!tool(&harness, "Paint Tiles"), "no tile tools without a tile map");
    harness.get_by_label("Edit Collider").click();
    harness.run_steps(2);
    keep_for_review(&picture(&mut harness), "scene-palette");

    // The collider's right side, on screen.
    let view = harness.get_by_label("Scene view").rect();
    let on_screen = |harness: &Harness<'static, Editor>, x: f64| {
        let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
        let clip = camera.view_proj() * camera.relative_point(bayleaf_core::math::DVec3::new(x, 0.0, 0.0)).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let (from, to) = (on_screen(&harness, 1.0), on_screen(&harness, 2.0));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    let shape = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<Collider2d>(id).unwrap().clone();
    let wider = shape(&harness);
    let (left, right) = (wider.offset[0] - wider.size[0] / 2.0, wider.offset[0] + wider.size[0] / 2.0);
    assert!(right > 1.5 && (left + 1.0).abs() < 0.05, "the right side followed the pointer and the left stayed: {wider:?}");
    assert_eq!(harness.state().selected, Some(id), "dragging a grip does not change the selection");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(shape(&harness).size, [2.0, 2.0], "the drag is one undo step");

    // A tile map brings the tile tools, and Paint Tiles turns painting on in the 2D view.
    let editor = harness.state_mut();
    let map = serde_json::to_value(TileMap::default()).unwrap();
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "tileMap": map } }), None).unwrap();
    let ground = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(ground));
    editor.scene_view.orbit.flat = false;
    harness.run_steps(2);
    assert!(!tool(&harness, "Edit Collider") && tool(&harness, "Pick Tile"), "the tools follow the selection");
    harness.get_by_label("Paint Tiles").click();
    harness.run_steps(2);
    let editor = harness.state();
    assert!(editor.tiles.brush.painting && !editor.tiles.brush.erase && editor.scene_view.orbit.flat, "painting, in the 2D view");
    harness.get_by_label("Move Tool").click();
    harness.run_steps(2);
    assert!(!harness.state().tiles.brush.painting, "a handle tool ends painting");
}

#[test]
fn with_a_gpu_the_bounds_tool_sizes_an_object_from_its_other_side_and_moves_it_from_inside() {
    use bayleaf_engine::scene::components::Transform;
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    let made = editor
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Plank", "components": { "mesh": { "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 }, "transform": { "position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [2, 1, 1] } } }),
            None,
        )
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 3.0);
    harness.run_steps(2);
    harness.get_by_label("Bounds Tool").click();
    harness.run_steps(2);
    keep_for_review(&picture(&mut harness), "scene-bounds-tool");

    let view = harness.get_by_label("Scene view").rect();
    let on_screen = |harness: &Harness<'static, Editor>, x: f64, y: f64| {
        let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
        let clip = camera.view_proj() * camera.relative_point(bayleaf_core::math::DVec3::new(x, y, 0.0)).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let drag = |harness: &mut Harness<'static, Editor>, from: egui::Pos2, to: egui::Pos2| {
        harness.hover_at(from);
        harness.run();
        harness.drag_at(from);
        harness.run();
        for step in 1..=6 {
            harness.hover_at(from + (to - from) * (step as f32 / 6.0));
            harness.run();
        }
        harness.drop_at(to);
        harness.run();
    };
    let transform = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<Transform>(id).unwrap().clone();

    // The right edge, dragged one unit right: wider, with the left edge where it was.
    let (from, to) = (on_screen(&harness, 1.0, 0.0), on_screen(&harness, 2.0, 0.0));
    drag(&mut harness, from, to);
    let wider = transform(&harness);
    let left = wider.position[0] - f64::from(wider.scale[0]) / 2.0;
    assert!(wider.scale[0] > 2.5 && (left + 1.0).abs() < 0.05, "the left edge stayed and the right one followed: {wider:?}");
    assert_eq!(wider.scale[1], 1.0, "the height is untouched");
    assert_eq!(harness.state().selected, Some(id), "dragging a grip keeps the selection");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(transform(&harness).scale, [2.0, 1.0, 1.0], "the drag is one undo step");

    // Inside, it moves.
    let (from, to) = (on_screen(&harness, 0.2, 0.1), on_screen(&harness, 0.7, 0.6));
    drag(&mut harness, from, to);
    let moved = transform(&harness);
    assert!((moved.position[0] - 0.5).abs() < 0.05 && (moved.position[1] - 0.5).abs() < 0.05, "{moved:?}");
    assert_eq!(moved.scale, [2.0, 1.0, 1.0], "moving keeps the size");

    // Flying with the right button goes on when the pointer passes over the grips.
    let outside = on_screen(&harness, -2.5, 1.2);
    let right = |harness: &Harness<'static, Editor>, pressed: bool| {
        harness.event(egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    };
    harness.hover_at(outside);
    harness.run();
    right(&harness, true);
    harness.run();
    assert!(harness.state().scene_view.flying, "the right button flies");
    for (x, y) in [(0.5, 0.5), (1.5, 0.5), (0.6, 0.4)] {
        harness.hover_at(on_screen(&harness, x, y));
        harness.run();
        assert!(harness.state().scene_view.flying, "still flying over the plank's grips at {x}, {y}");
    }
    right(&harness, false);
    harness.run();
    assert_eq!(transform(&harness), moved, "flying over the grips leaves the object alone");

    // With the view focused, W, E, R and T pick Move, Rotate, Scale and Bounds.
    harness.get_by_label("Scene view").click();
    harness.run();
    let now = |harness: &Harness<'static, Editor>| crate::scene_tools::current(&harness.state().scene_view, harness.state());
    for (key, tool) in [
        (egui::Key::W, crate::scene_tools::Tool::Handles(crate::gizmo::Tool::Move)),
        (egui::Key::E, crate::scene_tools::Tool::Handles(crate::gizmo::Tool::Rotate)),
        (egui::Key::R, crate::scene_tools::Tool::Handles(crate::gizmo::Tool::Scale)),
        (egui::Key::T, crate::scene_tools::Tool::Bounds),
    ] {
        harness.key_press(key);
        harness.run();
        assert_eq!(now(&harness), tool, "{key:?}");
    }
}

#[test]
fn with_a_gpu_holding_the_right_button_flies_the_scene_view_and_keeps_the_keys_from_the_tools() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    harness.state_mut().scene_view.tool = crate::gizmo::Tool::Rotate;
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let button = |harness: &Harness<'static, Editor>, pressed: bool| {
        harness.event(egui::Event::PointerButton { pos: view.center(), button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    };
    harness.hover_at(view.center());
    harness.run();
    button(&harness, true);
    harness.run();
    assert!(harness.state().scene_view.flying, "the right button flies");
    let eye = harness.state().scene_view.orbit.eye();
    let forward = (harness.state().scene_view.orbit.target - eye).normalize();
    harness.key_down(egui::Key::W);
    harness.run_steps(6);
    harness.key_up(egui::Key::W);
    harness.run();
    let went = harness.state().scene_view.orbit.eye() - eye;
    assert!(went.length() > 0.0 && went.normalize().dot(forward) > 0.99, "W flew forward: {went:?}");
    assert_eq!(harness.state().scene_view.tool, crate::gizmo::Tool::Rotate, "W did not pick the Move tool while flying");
    // The mouse turns the view where it stands.
    let eye = harness.state().scene_view.orbit.eye();
    let target = harness.state().scene_view.orbit.target;
    harness.hover_at(view.center() + egui::vec2(60.0, 0.0));
    harness.run();
    let orbit = harness.state().scene_view.orbit;
    assert!(orbit.eye().distance(eye) < 1e-3 && orbit.target.distance(target) > 0.01, "turned in place");

    button(&harness, false);
    harness.run();
    assert!(!harness.state().scene_view.flying, "releasing gives the keys back");
    harness.key_press(egui::Key::W);
    harness.run();
    assert_eq!(harness.state().scene_view.tool, crate::gizmo::Tool::Move, "W picks the Move tool again");
}

#[test]
fn with_a_gpu_the_scene_palette_is_dragged_to_the_top_edge_and_lays_its_tools_in_a_row() {
    use crate::personalization::Edge;
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    harness.run_steps(2);
    let tool = |harness: &Harness<'static, Editor>, name: &str| harness.get_by_label(name).rect();
    let (moving, turning) = (tool(&harness, "Move Tool"), tool(&harness, "Rotate Tool"));
    assert!(turning.top() > moving.bottom() - 1.0, "a column on the left edge");
    let view = harness.get_by_label("Scene view").rect();
    let from = harness.get_by_label("Move Palette").rect().center();
    let to = egui::pos2(view.center().x, view.top() + 12.0);
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run_steps(2);
    assert_eq!(harness.state().personalization.palette.edge, Edge::Top);
    keep_for_review(&picture(&mut harness), "scene-palette-top");
    let (moving, turning) = (tool(&harness, "Move Tool"), tool(&harness, "Rotate Tool"));
    assert!(turning.left() > moving.right() - 1.0 && (turning.center().y - moving.center().y).abs() < 1.0, "a row on the top edge");
    assert!(view.contains_rect(moving) && moving.top() < view.top() + 60.0, "at the top of the view: {moving:?} in {view:?}");
    assert!((harness.get_by_label("Move Palette").rect().center().x - to.x).abs() < 4.0, "its grip where it was let go");
    // Kept with the editor's settings.
    let mut again = Editor::default();
    again.restore_personalization(&harness.state().personalization_text());
    assert_eq!(again.personalization.palette.edge, Edge::Top);
}

#[test]
fn the_theme_follows_the_system_unless_light_or_dark_is_chosen_in_preferences() {
    let mut harness = harness();
    assert_eq!(harness.state().personalization.theme, crate::personalization::ThemeChoice::Auto, "Auto unless chosen");
    let preference = |harness: &Harness<'static, Editor>| harness.ctx.options(|o| o.theme_preference);
    assert_eq!(preference(&harness), egui::ThemePreference::System);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Preferences")))
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    harness.get_by_label("Dark").click();
    harness.run_steps(2);
    assert_eq!(preference(&harness), egui::ThemePreference::Dark);
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark, "dark colours whatever the system says");
    harness.get_by_label("Light").click();
    harness.run_steps(2);
    assert_eq!(harness.ctx.theme(), egui::Theme::Light);
    // Kept with the editor's settings, the choice comes back; settings kept before it was offered read as Auto.
    let kept = harness.state().personalization_text();
    let mut again = Editor::default();
    again.restore_personalization(&kept);
    assert_eq!(again.personalization.theme, crate::personalization::ThemeChoice::Always(crate::personalization::ThemeId::Light));
    again.restore_personalization(r#"{"treeLines": false}"#);
    assert_eq!(again.personalization.theme, crate::personalization::ThemeChoice::Auto);
    harness.get_by_label("Auto").click();
    harness.run_steps(2);
    assert_eq!(preference(&harness), egui::ThemePreference::System, "Auto follows the system again");
}

#[test]
fn a_sprite_animation_clip_is_built_from_its_sheets_tiles_by_keyboard() {
    let (mut harness, dir) = project_harness("sprite-clips");
    bayleaf_render::Image { width: 16, height: 16, pixels: vec![120; 16 * 16 * 4] }.write_png(&dir.join("hero.png")).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("tileset.create", &json!({ "image": "hero.png", "tileSize": [8, 8] }), None).unwrap();
    let animation = json!({ "sheet": "hero.btileset", "clips": [], "clip": "", "playing": true, "looping": true, "speed": 1.0 });
    let sprite = json!({ "color": [1, 1, 1, 1], "size": [1, 1] });
    editor.dispatch("scene.object.create", &json!({ "name": "Hero", "components": { "sprite": sprite, "spriteAnimation": animation } }), None);
    editor.project.rescan_soon();
    harness.run_steps(2);
    let id = harness.state().selected.unwrap();
    let clips = |harness: &Harness<'static, Editor>| {
        harness.state().session.scene().get::<bayleaf_engine::scene::components::SpriteAnimation>(id).unwrap().clips.clone()
    };
    let press = |harness: &mut Harness<'static, Editor>, label: &str| {
        harness.get_by_label(label).focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
    };

    // Choose a tile of the sheet, then make a clip of it.
    harness.get_by_label_contains("Sheet tiles: tile 0 of 4").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    press(&mut harness, "Add Clip");
    let made = clips(&harness);
    assert_eq!(made.len(), 1, "{}", harness.state().status);
    assert_eq!(made[0].frames, vec![1], "the new clip shows the chosen tile");
    assert!(harness.query_by_label_contains("Added Clip 1").is_some(), "what happened is read out");

    // The tile below it (the sheet is two by two) after it, and an event on that frame.
    harness.get_by_label_contains("Sheet tiles: tile 1 of 4").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    press(&mut harness, "Add Frame");
    press(&mut harness, "Add Event");
    let made = clips(&harness);
    assert_eq!(made[0].frames, vec![1, 3], "added after the chosen frame");
    assert_eq!(made[0].events.len(), 1);
    assert_eq!(made[0].events[0].frame, 1, "the event marks the chosen frame");
    assert!(
        harness
            .query_by_label("Frame 2: tile 3")
            .is_some_and(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).toggled() == Some(egui::accesskit::Toggled::True)),
        "the new frame is the chosen one"
    );

    // Taking the frame out takes its event with it.
    press(&mut harness, "Remove Frame");
    let made = clips(&harness);
    assert_eq!(made[0].frames, vec![1]);
    assert!(made[0].events.is_empty(), "an event on a removed frame goes with it");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn player_control_says_in_the_inspector_when_its_object_has_no_character() {
    let mut harness = harness();
    create_named(&mut harness, "Hero");
    let id = harness.state().selected.unwrap().to_hex();
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": id, "component": "playerControl" }), None).unwrap();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("no Character or Character 2D").is_some(), "the Player Control card says what it lacks");
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": id, "component": "characterBody" }), None).unwrap();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("no Character or Character 2D").is_none(), "and stops once it has one");
}

/// Three crates side by side in the 2D Scene view, with where each one shows on the screen.
fn crates_in_a_row(harness: &mut Harness<'static, Editor>) -> Vec<(bayleaf_core::StableId, egui::Pos2)> {
    let editor = harness.state_mut();
    let ids: Vec<bayleaf_core::StableId> = [-2.0, 0.0, 2.0]
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            let made = editor
                .dispatch(
                    "scene.object.create",
                    &json!({ "name": format!("Crate {i}"), "components": { "mesh": { "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 }, "transform": { "position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1] } } }),
                    None,
                )
                .unwrap();
            bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap()
        })
        .collect();
    editor.select_only(None);
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 4.0);
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
    ids.into_iter()
        .zip([-2.0, 0.0, 2.0])
        .map(|(id, x)| {
            let clip = camera.view_proj() * camera.relative_point(bayleaf_core::math::DVec3::new(x, 0.0, 0.0)).extend(1.0);
            let ndc = clip.truncate() / clip.w;
            (id, view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height()))
        })
        .collect()
}

/// A click at `pos` with `modifiers` held.
fn click_with(harness: &mut Harness<'static, Editor>, pos: egui::Pos2, modifiers: egui::Modifiers) {
    harness.hover_at(pos);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers });
        harness.run();
    }
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

#[test]
fn with_a_gpu_shift_click_in_the_scene_view_adds_to_the_selection_and_keeps_the_primary() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let crates = crates_in_a_row(&mut harness);
    let [(a, at_a), (b, at_b), (c, at_c)]: [_; 3] = crates.try_into().unwrap();
    let shift = egui::Modifiers::SHIFT;
    click_with(&mut harness, at_a, egui::Modifiers::NONE);
    assert_eq!(harness.state().selection(), vec![a]);
    click_with(&mut harness, at_b, shift);
    click_with(&mut harness, at_c, shift);
    assert_eq!(harness.state().selected, Some(a), "the first stays the primary object");
    assert_eq!(harness.state().selection(), vec![a, b, c], "Shift added the others");
    click_with(&mut harness, at_b, shift);
    assert_eq!(harness.state().selection(), vec![a, b, c], "Shift on a selected object leaves it in");
    let empty = at_a + (at_b - at_a) / 2.0;
    click_with(&mut harness, empty, shift);
    assert_eq!(harness.state().selection(), vec![a, b, c], "Shift on nothing leaves the selection");
    click_with(&mut harness, at_b, egui::Modifiers::COMMAND);
    assert_eq!(harness.state().selection(), vec![a, c], "Ctrl still takes one out");
    click_with(&mut harness, at_c, egui::Modifiers::NONE);
    assert_eq!(harness.state().selection(), vec![c], "a click without keys selects only what it hits");
}

/// A drag from `from` to `to` with `modifiers` held; `escape` presses Escape halfway.
fn drag_with(harness: &mut Harness<'static, Editor>, (from, to): (egui::Pos2, egui::Pos2), modifiers: egui::Modifiers, escape: bool) {
    harness.hover_at(from);
    harness.run();
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers });
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
        if escape && step == 3 {
            harness.key_press(egui::Key::Escape);
            harness.run();
        }
    }
    harness.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers });
    harness.run();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

#[test]
fn with_a_gpu_a_left_drag_in_the_scene_view_selects_what_lies_inside_the_rectangle() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let crates = crates_in_a_row(&mut harness);
    let [(a, at_a), (b, at_b), (c, at_c)]: [_; 3] = crates.try_into().unwrap();
    let unit = (at_b.x - at_a.x) / 2.0;
    let around = |left: egui::Pos2, right: egui::Pos2| (left + egui::vec2(-unit, -unit), right + egui::vec2(unit, unit));
    let looks = |harness: &Harness<'static, Editor>| (harness.state().scene_view.orbit.eye(), harness.state().scene_view.orbit.target);
    let view_before = looks(&harness);

    // Around the first two, not the third.
    drag_with(&mut harness, around(at_a, at_b), egui::Modifiers::NONE, false);
    let mut selection = harness.state().selection();
    selection.sort_by_key(|id| id.to_hex());
    let mut expected = vec![a, b];
    expected.sort_by_key(|id| id.to_hex());
    assert_eq!(selection, expected, "the crates inside are selected, the one outside is not");
    assert_eq!(harness.state().selected, Some(b), "the nearest to the camera, straight under it, is the primary object");
    assert_eq!(looks(&harness), view_before, "drawing the rectangle does not move the view");
    assert!(harness.query_by_label("2 objects selected").is_some(), "screen readers hear how many");

    // Shift adds; a crate only half inside is left out.
    drag_with(&mut harness, (at_c + egui::vec2(-unit, -unit), at_c + egui::vec2(0.0, unit)), egui::Modifiers::SHIFT, false);
    assert_eq!(harness.state().selection().len(), 2, "half of the third crate is not enough: {:?}", harness.state().selection());
    drag_with(&mut harness, around(at_c, at_c), egui::Modifiers::SHIFT, false);
    assert_eq!(harness.state().selection().len(), 3, "with Shift it adds");
    assert_eq!(harness.state().selected, Some(b), "and keeps the primary object");

    // Without Shift it replaces; Escape drops the rectangle.
    drag_with(&mut harness, around(at_c, at_c), egui::Modifiers::NONE, false);
    assert_eq!(harness.state().selection(), vec![c]);
    drag_with(&mut harness, around(at_a, at_c), egui::Modifiers::NONE, true);
    assert_eq!(harness.state().selection(), vec![c], "Escape left the selection as it was");
    assert_eq!(looks(&harness), view_before, "no rectangle moved the view");

    // With Alt the left drag moves the view instead (in 2D it pans), and selects nothing.
    let eye = harness.state().scene_view.orbit.eye();
    drag_with(&mut harness, around(at_a, at_c), egui::Modifiers::ALT, false);
    assert!(harness.state().scene_view.orbit.eye().distance(eye) > 1e-3, "Alt and a drag move the view");
    assert_eq!(harness.state().selection(), vec![c], "and leave the selection");
}

#[test]
fn with_a_gpu_the_right_button_orbits_as_a_turntable_when_the_preference_says_so() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    harness.state_mut().personalization.right_drag = crate::personalization::RightDrag::Turntable;
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let right_drag = |harness: &mut Harness<'static, Editor>, modifiers: egui::Modifiers| {
        harness.hover_at(view.center());
        harness.run();
        harness.event(egui::Event::ModifiersChanged(modifiers));
        harness.event(egui::Event::PointerButton { pos: view.center(), button: egui::PointerButton::Secondary, pressed: true, modifiers });
        harness.run();
        for step in 1..=6 {
            harness.hover_at(view.center() + egui::vec2(12.0 * step as f32, 0.0));
            harness.run();
            assert!(!harness.state().scene_view.flying, "a turntable does not fly");
        }
        harness.event(egui::Event::PointerButton {
            pos: view.center() + egui::vec2(72.0, 0.0),
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers,
        });
        harness.run();
        harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        harness.run();
    };
    let (eye, target) = (harness.state().scene_view.orbit.eye(), harness.state().scene_view.orbit.target);
    right_drag(&mut harness, egui::Modifiers::NONE);
    let orbit = harness.state().scene_view.orbit;
    assert!(orbit.target.distance(target) < 1e-5 && orbit.eye().distance(eye) > 0.01, "the eye circled the point it looks at");
    assert!((orbit.eye().distance(orbit.target) - eye.distance(target)).abs() < 1e-3, "at the same distance");
    let target = orbit.target;
    right_drag(&mut harness, egui::Modifiers::SHIFT);
    assert!(harness.state().scene_view.orbit.target.distance(target) > 0.01, "with Shift it pans");
}

#[test]
fn with_a_gpu_the_frame_readout_shows_over_the_game_with_the_rows_chosen_and_hides_again() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-frame-readout-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.run_steps(3);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    // The readout is a group named with its values (the status bar also says "Frame Readout: done").
    let readout = |harness: &Harness<'static, Editor>| {
        harness
            .query_all_by_label_contains("Frame Readout:")
            .find(|n| egui_kittest::kittest::NodeT::accesskit_node(n).role() == egui::accesskit::Role::Group)
            .map(|n| (n.rect(), egui_kittest::kittest::NodeT::accesskit_node(&n).label().unwrap_or_default()))
    };
    assert!(readout(&harness).is_none(), "hidden at first");

    harness.get_by_label("Frame Readout").click();
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let (shown, said) = readout(&harness).expect("the readout shows");
    assert!(
        view.contains_rect(shown) && shown.center().x > view.center().x && shown.center().y < view.center().y,
        "in the picture's top right corner: {shown:?} in {view:?}"
    );
    assert!(said.contains("Frame rate") && said.contains("slowest") && !said.contains("Draw calls"), "only the frame rows at first: {said}");
    let said = harness.state_mut().dispatch("profile.readout", &json!({}), None).unwrap();
    assert!(said["shown"] == true && said["frames"].as_u64().unwrap() > 0, "agents get the same numbers: {said}");

    harness.get_by_label("Readout Rows").click();
    harness.run_steps(2);
    harness.get_by_label("Draw calls").click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(4);
    assert!(readout(&harness).is_some_and(|(_, said)| said.contains("Draw calls")), "the row chosen joins it");
    keep_for_review(&picture(&mut harness), "game-frame-readout");

    harness.get_by_label("Frame Readout").click();
    harness.run_steps(2);
    assert!(readout(&harness).is_none() && !harness.state().session.profiler().is_watching(), "hidden again, and nothing is gathered");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_mesh_drawing_a_model_by_its_own_material_offers_that_material_as_a_graph() {
    let (mut harness, dir) = project_harness("model-material");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets/gltf-material.gltf");
    std::fs::copy(source, dir.join("leaf.gltf")).unwrap();
    let placed = harness.state_mut().dispatch("scene.file.place", &json!({ "path": "leaf.gltf" }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run();
    harness.get_by_label("Material Graph from Model").click();
    harness.run();
    let material = harness.state().session.scene().component(id, "mesh").unwrap()["material"].as_str().unwrap_or_default().to_owned();
    assert!(material.ends_with(".bmaterial") && dir.join(&material).is_file(), "the mesh uses the new graph: {material:?}");
    // With a material of its own chosen, the button is gone; the Edit button opens it instead.
    assert!(harness.query_by_label("Material Graph from Model").is_none());
    assert!(harness.query_by_label("Edit material").is_some());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_baked_light_area_s_card_bakes_its_light_into_a_file_it_then_names() {
    let (mut harness, dir) = project_harness("bake-light");
    let area = json!({"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": ""});
    let made = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Area", "components": { "bakedLightArea": area } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("yard.bscene") }), None).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Bake Light").click();
    // It bakes on a thread of its own (the status bar shows how far, drawn again as it goes); the
    // area names the file once that is done.
    harness.step();
    wait_for_bake(&mut harness);
    let baked = harness.state().session.scene().get::<bayleaf_engine::scene::components::BakedLightArea>(id).unwrap().baked.clone();
    assert!(baked.ends_with(".bbake") && dir.join(&baked).is_file(), "the area names the light it baked: {baked:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Runs the editor until the light it bakes in the background is done (a minute at most).
fn wait_for_bake(harness: &mut Harness<'static, Editor>) {
    for _ in 0..1200 {
        if harness.state().bakes.running.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        harness.step();
    }
    panic!("the bake did not finish");
}

#[test]
fn a_file_field_searches_the_whole_project_in_its_popup_and_the_keyboard_picks() {
    let (mut harness, dir) = project_harness("asset-search");
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    for path in ["art/forest/ground.png", "art/rock.png", "interface/button.png"] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::copy(files.join("flat-bc1.png"), dir.join(path)).unwrap();
    }
    harness.state_mut().project.rescan_soon();
    let made = harness
        .state_mut()
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Mark", "components": { "decal": {"color": [1, 1, 1, 1], "size": [1, 1, 1], "roughness": 0.8} } }),
            None,
        )
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run_steps(3);
    let image = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<bayleaf_engine::scene::components::Decal>(id).unwrap().image.clone();

    // The field opens a popup that lists the image files of every folder of the project.
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some("Image")))
        .next()
        .expect("the Decal card's image field")
        .click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Search the project").is_some(), "the popup searches");
    for path in ["art/forest/ground.png", "art/rock.png", "interface/button.png"] {
        assert!(harness.query_by_label(path).is_some(), "{path} is listed, from its own folder");
    }
    assert!(harness.query_by_label_contains("3 files in the project").is_some());

    // Up and Down move one row at a time, and Up from the first row goes back to the search box.
    let focused = |harness: &Harness<'static, Editor>| {
        harness
            .query_all(egui_kittest::kittest::By::new().predicate(|n| n.is_focused()))
            .next()
            .and_then(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).label())
    };
    let first_file = harness.state().project.image_files().first().cloned();
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("None (plain colour)"), "Down from the search box reaches the first row");
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    assert_eq!(focused(&harness), first_file, "the next Down reaches the next row, none skipped");
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    assert_eq!(focused(&harness).as_deref(), Some("Search the project"), "Up from the first row stays in the popup");

    // The search narrows the list to the files that hold its words, wherever in the path.
    harness.get_by_label("Search the project").type_text("forest");
    harness.run_steps(2);
    assert!(harness.query_by_label("art/rock.png").is_none(), "a file without the word is left out");
    assert!(harness.query_by_label("art/forest/ground.png").is_some(), "a file whose folder holds it stays");
    assert!(harness.query_by_label_contains("1 of 3 files").is_some(), "the count follows the search");

    // Down goes into the list and Enter picks; the popup closes and the choice is kept.
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    let focused = harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.is_focused()))
        .next()
        .and_then(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).label());
    assert_eq!(focused.as_deref(), Some("art/forest/ground.png"), "Down moves the keyboard's focus onto the first file");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(image(&harness), "art/forest/ground.png", "the file picked by keyboard is the decal's");
    assert!(harness.query_by_label("Search the project").is_none(), "picking closes the popup");

    // Focus is back on the field: Enter opens it again, and Esc closes it without a change.
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.query_by_label("Search the project").is_some(), "Enter on the field opens it");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.query_by_label("Search the project").is_none(), "Esc closes it");
    assert_eq!(image(&harness), "art/forest/ground.png");

    // A popup left open while its field goes away does not come back open with the field.
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    harness.state_mut().select_only(None);
    harness.run_steps(2);
    harness.state_mut().select_only(Some(id));
    harness.run_steps(2);
    assert!(harness.query_by_label("Search the project").is_none(), "the field comes back closed");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_navigation_area_s_card_bakes_the_walkable_ground_and_the_scene_view_draws_it() {
    let (mut harness, dir) = project_harness("bake-navigation");
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let floor = json!({"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [8, 1, 8]});
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Floor", "components": { "collider": collider, "transform": floor } }), None).unwrap();
    let made = harness
        .state_mut()
        .dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "navigationArea": {"size": [6, 2, 6]} } }), None)
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("yard.bscene") }), None).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run();
    assert!(bayleaf_engine::navigation::overlay(&harness.state().session).areas.is_empty(), "nothing baked yet");
    // The card is taller than the panel: the button is scrolled to, as a user would.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Bake Navigation").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Bake Navigation").click();
    harness.run();
    let baked = harness.state().session.scene().get::<bayleaf_engine::scene::components::NavigationArea>(id).unwrap().baked.clone();
    assert!(baked.ends_with(".bnav") && dir.join(&baked).is_file(), "the area names the ground it baked: {baked:?}");
    let overlay = bayleaf_engine::navigation::overlay(&harness.state().session);
    assert!(overlay.areas.iter().any(|a| !a.cells.is_empty()), "the baked file holds walkable ground to draw");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Navigation").click();
    harness.run();
    assert!(harness.state().scene_view.overlays.navigation, "the overlay is on and drawn");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_decal_s_card_lays_an_image_of_the_project() {
    let (mut harness, dir) = project_harness("decal");
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("flat-bc1.png"), dir.join("mark.png")).unwrap();
    harness.state_mut().project.rescan_soon();
    let made = harness
        .state_mut()
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Mark", "components": { "decal": {"color": [1, 1, 1, 1], "size": [1, 1, 1], "roughness": 0.8} } }),
            None,
        )
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run_steps(3);
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some("Image")))
        .next()
        .expect("the Decal card offers an image")
        .click();
    harness.run();
    harness.get_by_label("mark.png").click();
    harness.run();
    let image = harness.state().session.scene().get::<bayleaf_engine::scene::components::Decal>(id).unwrap().image.clone();
    assert_eq!(image, "mark.png", "the chosen image is the decal's");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_info_icon_is_named_holds_its_explanation_and_opens_by_keyboard() {
    let mut harness = harness();
    harness.run();
    let controls = "Drag: select an area";
    assert!(harness.query_by_label_contains(controls).is_none(), "the scene view's controls are not on screen");
    let described = egui_kittest::kittest::By::new()
        .predicate(|n| n.label().as_deref() == Some("About Scene view controls") && n.description().is_some_and(|d| d.contains(controls)));
    assert!(harness.query_all(described).next().is_some(), "screen readers hear the explanation");
    harness.get_by_label("About Scene view controls").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label_contains(controls).is_some(), "Enter on the icon opens the explanation");
}

#[test]
fn f1_opens_the_editor_guide() {
    let mut harness = harness();
    crate::dock::set_open(&mut harness.state_mut().dock, crate::Panel::Guide, false);
    harness.run();
    assert!(harness.query_by_label("Snapping").is_none(), "closed, the guide shows nothing");
    harness.key_press(egui::Key::F1);
    harness.run_steps(2);
    assert!(harness.query_all_by_label("Editor Guide").next().is_some(), "the guide opens as a panel");
    assert!(harness.query_by_label("Snapping").is_some(), "with its sections");
}

#[test]
fn with_a_gpu_a_locked_pointer_is_held_by_the_focused_game_view_and_esc_frees_it() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-pointer-lock-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    // Asks for the lock once; keeps whether it is locked, and counts the steps Escape is held for.
    let locker = wat::parse_str(
        r#"(module
            (import "bayleaf" "pointer_lock" (func $lock (param i32) (result i32)))
            (import "bayleaf" "pointer_locked" (func $locked (result i32)))
            (import "bayleaf" "key_down" (func $key (param i32 i32) (result i32)))
            (import "bayleaf" "state_get" (func $get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "locked")
            (data (i32.const 120) "Escape")
            (global $asked (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (i32.eqz (global.get $asked)) (then (global.set $asked (i32.const 1)) (drop (call $lock (i32.const 1)))))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 6) (f64.convert_i32_u (call $locked))))
              (if (call $key (i32.const 120) (i32.const 6))
                (then
                  (drop (call $get (i32.const 0) (i32.const 0) (i32.const 120) (i32.const 6) (i32.const 200)))
                  (drop (call $set (i32.const 0) (i32.const 0) (i32.const 120) (i32.const 6) (f64.add (f64.load (i32.const 200)) (f64.const 1))))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("locker.wasm"), locker).unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Looker", "components": { "scripts": [{ "module": "locker.wasm" }] } }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let value = |harness: &Harness<'static, Editor>, name: &str| harness.state().session.game_state().and_then(|s| s.game.get(name).copied()).unwrap_or(0.0);
    let held = |harness: &Harness<'static, Editor>| harness.state().game_view.pointer_lock.is_held();
    assert!(harness.state().session.pointer_lock_wanted(), "the game asked for the lock");
    assert!(!held(&harness) && value(&harness, "locked") == 0.0, "the view does not have the focus yet");

    // A click gives the view the focus, and it holds the pointer.
    harness.get_by_label("Game view, playing").click();
    harness.run_steps(4);
    assert!(held(&harness) && value(&harness, "locked") == 1.0, "the focused view holds it, and the game reads it");

    // Tab still moves the focus away, and the pointer goes with it; the game still wants it.
    harness.key_press(egui::Key::Tab);
    harness.run_steps(4);
    assert!(!harness.get_by_label("Game view, playing").is_focused(), "the focus left the view");
    assert!(!held(&harness) && value(&harness, "locked") == 0.0, "away from the view, the pointer is free");
    assert!(harness.state().session.pointer_lock_wanted());

    // Back in the view, Esc frees it for good; the game never sees that Esc.
    harness.get_by_label("Game view, playing").click();
    harness.run_steps(4);
    assert!(held(&harness));
    harness.key_press(egui::Key::Escape);
    harness.run_steps(4);
    assert!(!held(&harness) && !harness.state().session.pointer_lock_wanted(), "Esc frees the pointer");
    assert_eq!(value(&harness, "locked"), 0.0, "the game reads it free");
    assert_eq!(value(&harness, "Escape"), 0.0, "the Esc that freed it is not the game's");
    harness.state_mut().dispatch("play.stop", &json!({}), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn shift_ctrl_and_alt_reach_the_game_as_held_keys() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-modifiers-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    // Counts the steps Shift is held for, and those Alt is.
    let counter = wat::parse_str(
        r#"(module
            (import "bayleaf" "key_down" (func $key (param i32 i32) (result i32)))
            (import "bayleaf" "state_get" (func $get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "Shift")
            (data (i32.const 120) "Alt")
            (func $bump (param $at i32) (param $len i32)
              (drop (call $get (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (i32.const 200)))
              (drop (call $set (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (f64.add (f64.load (i32.const 200)) (f64.const 1)))))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (call $key (i32.const 100) (i32.const 5)) (then (call $bump (i32.const 100) (i32.const 5))))
              (if (call $key (i32.const 120) (i32.const 3)) (then (call $bump (i32.const 120) (i32.const 3))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("counter.wasm"), counter).unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Keys", "components": { "scripts": [{ "module": "counter.wasm" }] } }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    let value = |harness: &Harness<'static, Editor>, name: &str| harness.state().session.game_state().and_then(|s| s.game.get(name).copied()).unwrap_or(0.0);
    assert_eq!(value(&harness, "Shift"), 0.0);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    harness.run_steps(4);
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run_steps(2);
    assert!(value(&harness, "Shift") > 0.0, "Shift held reads as held: {}", harness.state().status);
    assert_eq!(value(&harness, "Alt"), 0.0, "Alt was not held");
    harness.state_mut().dispatch("play.stop", &json!({}), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_behaviour_tree_keeps_values_and_shows_what_each_node_does_while_playing() {
    let base = std::env::temp_dir().join(format!("bayleaf-ui-tree-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).unwrap();
    let mut harness = graph_harness("behaviour");
    harness.get_by_label("Add Value").click();
    harness.run();
    harness.get_by_label("Number").click();
    harness.run();
    assert_eq!(graph(&harness).variables.first().map(|v| v.name.as_str()), Some("number"));
    harness.get_by_label("Get number").click();
    harness.run();
    assert!(graph(&harness).nodes.iter().any(|n| n.kind == "value" && n.values["name"] == "number"), "Get places a Tree Value node of it");

    // Under the starting Selector, a Wait; the tree saved and run by an object.
    let find = |kind: &str| graph(&harness).nodes.iter().find(|n| n.kind == kind).map(|n| n.id).unwrap();
    let (root, selector) = (find("root"), find("selector"));
    assert!(harness.query_by_label_contains("the Root has no child").is_some(), "a Root with nothing under it says so");
    let editor = harness.state_mut();
    editor.dispatch("graph.link.add", &json!({ "from": { "node": root, "pin": "child" }, "to": { "node": selector, "pin": "parent" } }), None);
    let wait = editor.dispatch("graph.node.add", &json!({ "kind": "wait", "position": [260, 200] }), None).unwrap()["node"].clone();
    editor.dispatch("graph.link.add", &json!({ "from": { "node": selector, "pin": "children" }, "to": { "node": wait, "pin": "parent" } }), None);
    editor.dispatch("graph.save", &json!({ "path": base.join("guard.bbehaviour") }), None);
    editor.dispatch("scene.object.create", &json!({ "name": "Guard", "components": { "behaviourTree": { "tree": "guard.bbehaviour", "rate": 10 } } }), None);
    editor.dispatch("scene.saveAs", &json!({ "path": base.join("guard.bscene") }), None);
    harness.run();
    assert!(harness.query_by_label_contains(", running").is_none(), "no marks before play");

    harness.state_mut().dispatch("play.start", &serde_json::Value::Null, None);
    harness.state_mut().dispatch("play.step", &serde_json::Value::Null, None);
    // Play brings the game forward; the graph's tab comes back to watch the tree.
    harness.run_steps(1);
    let open = harness.state().session.graph().map_or(0, |g| g.id);
    harness.state_mut().show_panel(crate::Panel::Graph(open));
    harness.run_steps(2);
    assert!(harness.query_by_label(&format!("Wait node {wait}, running")).is_some(), "the Wait says it runs");
    assert!(harness.query_by_label_contains("Object whose tree to follow: Guard").is_some(), "the panel follows the object running it");
    // The Guard (selected when made) shows its own tree values in the Inspector.
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Tree Values Now").is_some() && harness.query_all_by_label("number").next().is_some(),
        "the Inspector shows the tree's values"
    );
    harness.state_mut().dispatch("play.stop", &serde_json::Value::Null, None);
    harness.run();
    assert!(harness.query_by_label_contains(", running").is_none(), "the marks go when play stops");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn packs_are_named_in_project_settings_and_files_picked_together_are_tagged_from_the_project_panel() {
    use egui_kittest::kittest::{By, NodeT};
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-packs-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(dir.join("art/a.png"), b"").unwrap();
    std::fs::write(dir.join("art/b.png"), b"").unwrap();
    harness.state_mut().dispatch("pack.create", &json!({ "name": "Forest" }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.query_all(By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Packs"))).next().unwrap().click();
    harness.run();
    let field = By::new().predicate(|n| n.role() == egui::accesskit::Role::TextInput && n.label().as_deref() == Some("Name a new pack"));
    harness.query_all(field.clone()).next().unwrap().focus();
    harness.run();
    harness.query_all(field).next().unwrap().type_text("Caves");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let packs = |harness: &mut Harness<'static, Editor>| harness.state_mut().dispatch("pack.list", &json!({}), None).unwrap()["packs"].clone();
    assert_eq!(packs(&mut harness)[1]["name"], "Caves", "the pack went through pack.create into the project file");
    // The switch's name starts with the pack shown beside it.
    harness.get_by_label("Forest, a pack Caves builds on").click();
    harness.run_steps(2);
    assert_eq!(packs(&mut harness)[1]["buildsOn"], json!(["Forest"]), "the switch went through pack.buildsOn");

    // Two files picked together (a click, then Ctrl+Space on the other) are tagged at once.
    harness.state_mut().project.current = dir.join("art");
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(2);
    harness.get_by_label("a, Image").click();
    harness.run();
    harness.get_by_label("b, Image").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Space);
    harness.run();
    harness.get_by_label("b, Image").click_secondary();
    harness.run();
    harness.get_by_label("Packs of 2 Files").click();
    harness.run();
    harness.get_by_label("Forest").click();
    harness.run_steps(2);
    let tagged =
        |harness: &mut Harness<'static, Editor>, file: &str| harness.state_mut().dispatch("pack.of", &json!({ "path": file }), None).unwrap()["tagged"].clone();
    assert_eq!((tagged(&mut harness, "art/a.png"), tagged(&mut harness, "art/b.png")), (json!(["Forest"]), json!(["Forest"])));

    // The Inspector shows a file's packs and takes a tag off.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("a, Image, in Forest").click();
    harness.run_steps(2);
    let switch = "Forest, a pack to tag this file with";
    assert_eq!(harness.get_by_label(switch).accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    harness.get_by_label(switch).click();
    harness.run_steps(2);
    assert_eq!(tagged(&mut harness, "art/a.png"), json!([]), "the switch went through pack.tag");

    // The scene's settings list the packs it needs.
    harness.get_by_label("main scene").click();
    harness.run_steps(2);
    harness.get_by_label("Caves, a pack the scene needs").click();
    harness.run();
    assert_eq!(harness.state().session.scene().settings().packs, ["Caves"], "the switch went through scene.settings.set");
    std::fs::remove_dir_all(&dir).ok();
}

/// An editor with a new project in a temporary folder that holds `art/a.png`, `art/b.png` and
/// `art/c.png` and names `packs`.
fn packs_harness(name: &str, packs: &[&str]) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-packs-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    for file in ["a", "b", "c"] {
        std::fs::write(dir.join(format!("art/{file}.png")), b"").unwrap();
    }
    for pack in packs {
        harness.state_mut().dispatch("pack.create", &json!({ "name": pack }), None);
    }
    harness.run();
    (harness, dir)
}

/// Tags `file` with `pack` the way an agent would, and has the editor read the packs again.
fn tag_with(harness: &mut Harness<'static, Editor>, file: &str, pack: &str) {
    harness.state_mut().dispatch("pack.tag", &json!({ "files": [file], "pack": pack }), None);
    harness.state_mut().packs.forget();
    harness.run();
}

fn open_pack_settings(harness: &mut Harness<'static, Editor>) {
    use egui_kittest::kittest::By;
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.query_all(By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some("Packs"))).next().unwrap().click();
    harness.run_steps(2);
}

fn pack_names(harness: &mut Harness<'static, Editor>) -> Vec<String> {
    let list = harness.state_mut().dispatch("pack.list", &json!({}), None).unwrap();
    list["packs"].as_array().map(|packs| packs.iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn tags_of(harness: &mut Harness<'static, Editor>, file: &str) -> serde_json::Value {
    harness.state_mut().dispatch("pack.of", &json!({ "path": file }), None).unwrap()["tagged"].clone()
}

#[test]
fn where_files_two_packs_hold_go_and_a_packs_version_are_chosen_in_project_settings() {
    let (mut harness, dir) = packs_harness("shared", &["Forest", "Caves"]);
    open_pack_settings(&mut harness);
    let shared = "Put it once into a shared pack: where a file two packs hold goes";
    harness.get_by_label(shared).click();
    harness.run_steps(2);
    let list = harness.state_mut().dispatch("pack.list", &json!({}), None).unwrap();
    assert_eq!(list["sharedFiles"], "sharedPack", "the choice went through pack.sharedFiles");
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label(shared)).toggled().is_some_and(|t| t != egui::accesskit::Toggled::False),
        "and shows as chosen"
    );

    // A pack's version, by keyboard: the field takes the keyboard and a step up raises it.
    let version = "Version of the pack Forest, which the game checks a pack against: raise it when the changed pack ships again";
    harness.get_by_label(version).focus();
    harness.run();
    assert!(harness.get_by_label(version).is_focused());
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    let list = harness.state_mut().dispatch("pack.list", &json!({}), None).unwrap();
    let forest = list["packs"].as_array().unwrap().iter().find(|p| p["name"] == "Forest").cloned().unwrap_or_default();
    assert!(forest["version"].as_u64().is_some_and(|v| v > 1), "the version went through pack.version: {list}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn deleting_a_pack_asks_in_place_first_and_escape_or_cancel_keeps_it() {
    let (mut harness, dir) = packs_harness("delete", &["Forest"]);
    tag_with(&mut harness, "art/a.png", "Forest");
    open_pack_settings(&mut harness);
    let delete = "Delete the pack Forest";
    let confirm = "Delete Pack Forest, which cannot be undone";

    harness.get_by_label(delete).click();
    harness.run_steps(2);
    assert_eq!(pack_names(&mut harness), ["Forest"], "Delete only asks");
    assert!(harness.query_by_label_contains("This cannot be undone").is_some(), "the question says what is lost");
    assert!(harness.get_by_label(confirm).is_focused(), "the button that deletes takes the keyboard");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.query_by_label(confirm).is_none(), "Escape closes the question");
    assert!(harness.get_by_label(delete).is_focused(), "and gives the keyboard back to Delete");
    assert_eq!((pack_names(&mut harness), tags_of(&mut harness, "art/a.png")), (vec!["Forest".to_owned()], json!(["Forest"])), "the pack and its tags stay");

    harness.get_by_label(delete).click();
    harness.run_steps(2);
    harness.get_by_label("Cancel, keep the pack Forest").click();
    harness.run_steps(2);
    assert_eq!(pack_names(&mut harness), ["Forest"], "Cancel keeps it");

    harness.get_by_label(delete).click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(pack_names(&mut harness).is_empty(), "confirming deletes it through pack.delete");
    assert_eq!(tags_of(&mut harness, "art/a.png"), json!([]));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_open_delete_question_leaves_escape_to_the_field_that_has_the_keyboard() {
    let (mut harness, dir) = packs_harness("delete-escape", &["Forest", "Caves"]);
    open_pack_settings(&mut harness);
    harness.get_by_label("Delete the pack Forest").click();
    harness.run_steps(2);
    let field = "Name of the pack Caves";
    harness.get_by_label(field).focus();
    harness.run();
    harness.get_by_label(field).type_text("Woods");
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert_eq!(pack_names(&mut harness), ["Forest", "Caves"], "Escape in the other pack's name keeps its old name");
    assert!(harness.query_by_label("Delete Pack Forest, which cannot be undone").is_some(), "and leaves the question open");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn escape_in_a_packs_name_keeps_the_old_name_and_enter_renames_it() {
    let (mut harness, dir) = packs_harness("rename", &["Forest"]);
    open_pack_settings(&mut harness);
    let field = "Name of the pack Forest";
    harness.get_by_label(field).focus();
    harness.run();
    harness.get_by_label(field).type_text("Woods");
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert_eq!(pack_names(&mut harness), ["Forest"], "Escape keeps the old name");
    assert!(harness.query_by_label(field).is_some_and(|f| !f.is_focused()), "and leaves the field");

    harness.get_by_label(field).focus();
    harness.run();
    harness.get_by_label(field).type_text("Woods");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let names = pack_names(&mut harness);
    assert!(names.len() == 1 && names[0] != "Forest", "Enter renames it: {names:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_pack_filter_follows_a_renamed_pack_and_lets_go_of_a_deleted_one() {
    let (mut harness, dir) = packs_harness("filter", &["Forest", "Caves"]);
    tag_with(&mut harness, "art/a.png", "Forest");
    harness.state_mut().project.current = dir.join("art");
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(2);
    assert!(harness.query_by_label("a, Image, in Forest").is_some(), "a tile's name says which packs hold its file, as a list row's does");
    harness.get_by_label("Every pack, the pack whose files show").click();
    harness.run();
    harness.get_by_label("Forest").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("b, Image").is_none(), "only the files Forest holds show");

    open_pack_settings(&mut harness);
    let field = "Name of the pack Forest";
    harness.get_by_label(field).focus();
    harness.run();
    harness.get_by_label(field).type_text("Woods");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let renamed = pack_names(&mut harness).into_iter().find(|n| n != "Caves").unwrap();
    assert_ne!(renamed, "Forest");
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(2);
    assert!(harness.query_by_label(&format!("{renamed}, the pack whose files show")).is_some(), "the filter follows the renamed pack");
    assert!(harness.query_by_label(&format!("a, Image, in {renamed}")).is_some() && harness.query_by_label("b, Image").is_none(), "and still shows its files");

    // Deleted by an agent: the filter lets go of it, rather than showing no files.
    harness.state_mut().dispatch("pack.delete", &json!({ "name": renamed }), None);
    harness.state_mut().packs.forget();
    harness.run_steps(2);
    assert!(harness.query_by_label("Every pack, the pack whose files show").is_some(), "every file shows again");
    assert!(harness.query_by_label("b, Image").is_some() && harness.query_by_label("No files").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn files_picked_together_that_are_then_deleted_are_left_out_when_the_rest_are_tagged() {
    let (mut harness, dir) = packs_harness("picked", &["Forest"]);
    harness.state_mut().project.current = dir.join("art");
    harness.state_mut().project.delete_permanently = true;
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(2);
    harness.get_by_label("a, Image").click();
    harness.run();
    for tile in ["b, Image", "c, Image"] {
        harness.get_by_label(tile).focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Space);
        harness.run();
    }
    // c is deleted on its own (Delete in the panel now takes every file selected), as by an agent.
    harness.state_mut().dispatch("asset.delete", &json!({ "path": "art/c.png", "permanent": true }), None);
    harness.run_steps(3);
    assert!(!dir.join("art/c.png").exists(), "c is deleted");

    harness.get_by_label("a, Image").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Packs of 3 Files").is_none(), "the deleted file is no longer picked");
    harness.get_by_label("Packs of 2 Files").click();
    harness.run();
    harness.get_by_label("Forest").click();
    harness.run_steps(2);
    assert_eq!(
        (tags_of(&mut harness, "art/a.png"), tags_of(&mut harness, "art/b.png")),
        (json!(["Forest"]), json!(["Forest"])),
        "the files still there are tagged"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_pack_check_starts_over_in_another_project() {
    let (mut harness, dir) = packs_harness("check-a", &["Forest"]);
    open_pack_settings(&mut harness);
    let found = |harness: &Harness<'static, Editor>, text: &str| harness.query_all_by_label_contains(text).count() > 0;
    assert!(found(&harness, "No scene lists the pack Forest"), "the check finds the pack no scene uses");

    let other = std::env::temp_dir().join(format!("bayleaf-ui-packs-check-b-{}", std::process::id()));
    std::fs::remove_dir_all(&other).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": other }), None);
    harness.state_mut().dispatch("pack.create", &json!({ "name": "Caves" }), None);
    harness.run_steps(2);
    assert!(found(&harness, "Name of the pack Caves"), "the other project's packs show");
    assert!(!found(&harness, "No scene lists the pack Forest"), "what the check found in the first project does not stay");
    assert!(found(&harness, "No scene lists the pack Caves"), "the check runs again for the other project");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&other).ok();
}

#[test]
fn when_what_the_packs_hold_cannot_be_worked_out_the_packs_still_show_and_say_why() {
    let (mut harness, dir) = packs_harness("problem", &["Forest"]);
    open_pack_settings(&mut harness);
    // As when a folder of the project cannot be read: the packs are read, what they hold is not.
    harness.state_mut().packs.problem = Some("cannot read art: access is denied".to_owned());
    harness.run_steps(2);
    assert!(harness.query_by_label("Name of the pack Forest").is_some(), "the packs still show, to rename, delete or tag");
    assert!(harness.query_all_by_label_contains("cannot be worked out: cannot read art").count() > 0, "with why what they hold is not shown");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_file_pickers_offer_only_what_the_element_takes() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-pickers-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("png-rgba8.png"), dir.join("picture.png")).unwrap();
    std::fs::copy(files.join("exr-rgb-half-zip.exr"), dir.join("sky.exr")).unwrap();
    let card = json!({ "format": "bayleaf.interface", "version": 1, "root": { "kind": "panel", "name": "Card" } });
    harness.state_mut().dispatch("ui.layout.set", &json!({ "path": "card.bui", "layout": card }), None);
    let menu = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "name": "Menu", "children": [
            { "kind": "image", "name": "Logo" },
            { "kind": "part", "name": "Badge", "layout": "card.bui" }
        ] }
    });
    harness.state_mut().dispatch("ui.layout.set", &json!({ "path": "menu.bui", "layout": menu }), None);
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    harness.state_mut().open_interface(&dir.join("menu.bui"));
    harness.run_steps(2);
    let field = |harness: &Harness<'static, Editor>, name: &str| {
        harness
            .query_all(egui_kittest::kittest::By::new().predicate(move |n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some(name)))
            .next()
            .expect("the file field")
            .click();
    };

    // An Image takes a PNG or a JPEG, so an EXR of the project is not offered.
    harness.get_by_label("Image: Logo").click();
    harness.run_steps(2);
    field(&harness, "Image");
    harness.run_steps(2);
    assert!(harness.query_by_label("picture.png").is_some(), "the project's PNG is offered");
    assert!(harness.query_by_label("sky.exr").is_none(), "an EXR, which an interface image cannot be, is not");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);

    // A part always names its layout, so its picker has no empty choice.
    harness.get_by_label("Part: Badge").click();
    harness.run_steps(2);
    let nones = |harness: &Harness<'static, Editor>| harness.query_all_by_label("None").count();
    let closed = nones(&harness);
    field(&harness, "Layout");
    harness.run_steps(2);
    assert!(harness.query_by_label("card.bui").is_some(), "the layouts are offered");
    assert_eq!(nones(&harness), closed, "no None row in a part's Layout picker");
    std::fs::remove_dir_all(&dir).ok();
}

/// The highest ground of object `id`'s Terrain, in world Y.
fn terrain_highest(harness: &mut Harness<'static, Editor>, id: bayleaf_core::StableId) -> f64 {
    let read = harness.state_mut().dispatch("terrain.get", &json!({ "id": id }), None).unwrap();
    read["highest"].as_f64().unwrap()
}

#[test]
fn a_terrain_card_makes_its_height_map_and_sculpts_without_a_mouse() {
    let (mut harness, dir) = project_harness("terrain-card");
    let made = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "terrain": {} } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.run_steps(2);
    harness.get_by_label("Make Height Map").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let heights = harness.state().session.scene().get::<bayleaf_engine::scene::terrain::Terrain>(id).unwrap().heights.clone();
    assert!(!heights.is_empty() && dir.join(&heights).is_file(), "a height map beside the scene: {heights:?} ({})", harness.state().status);
    assert_eq!(terrain_highest(&mut harness, id), 0.0, "flat at first");
    harness.get_by_label("Sculpt Middle").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(terrain_highest(&mut harness, id) > 0.0, "the middle is raised ({})", harness.state().status);
    assert!(harness.query_by_label_contains("Sculpted: Raise").is_some(), "what happened is read out");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(terrain_highest(&mut harness, id), 0.0, "undo flattens it again");
    std::fs::remove_dir_all(&dir).ok();
}

/// Opens the file field (a combo box) labelled `name`.
fn open_file_field(harness: &mut Harness<'static, Editor>, name: &'static str) {
    let field = move || egui_kittest::kittest::By::new().predicate(move |n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some(name));
    harness.query_all(field()).next().expect("the file field").scroll_to_me();
    // Until the scrolling has settled, so the click lands on the field.
    harness.run_steps(20);
    harness.query_all(field()).next().expect("the file field").click();
    harness.run_steps(2);
}

#[test]
fn a_terrains_height_map_is_picked_from_the_projects_files_and_its_heights_import_from_a_picture() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-terrain-pick-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None).unwrap();
    let made = editor.dispatch("terrain.create", &json!({ "resolution": 33, "size": [16, 16], "height": 8 }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.dispatch("terrain.create", &json!({ "name": "Spare", "resolution": 17, "path": "spare.bterrain" }), None).unwrap();
    // A picture brighter toward its right edge.
    let mut picture = Vec::new();
    let mut encoder = png::Encoder::new(&mut picture, 8, 2);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[0, 36, 72, 108, 144, 180, 216, 255, 0, 36, 72, 108, 144, 180, 216, 255]).unwrap();
    writer.finish().unwrap();
    std::fs::write(dir.join("hill.png"), picture).unwrap();
    editor.project.rescan_soon();
    editor.select_only(Some(id));
    harness.run_steps(3);
    let heights =
        |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<bayleaf_engine::scene::terrain::Terrain>(id).unwrap().heights.clone();
    let own = heights(&harness);

    // The map is chosen among the project's height maps, as other file fields are.
    open_file_field(&mut harness, "Height Map");
    assert!(harness.query_by_label("spare.bterrain").is_some(), "the project's other height map is offered");
    harness.get_by_label("spare.bterrain").click();
    harness.run_steps(2);
    assert_eq!(heights(&harness), "spare.bterrain");
    open_file_field(&mut harness, "Height Map");
    harness.get_by_label(own.as_str()).click();
    harness.run_steps(2);
    assert_eq!(heights(&harness), own, "and back");

    // Import Heights waits for a picture, then sets the ground from it in one step.
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Import Heights")).is_disabled(), "no picture chosen yet");
    open_file_field(&mut harness, "Height Picture");
    harness.get_by_label("hill.png").click();
    harness.run_steps(2);
    press_by_keyboard(&mut harness, "Import Heights");
    assert!(terrain_highest(&mut harness, id) > 7.0, "the picture's white edge is the top ({})", harness.state().status);
    assert_eq!(harness.state().terrain_brush.said, "Imported the heights");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(terrain_highest(&mut harness, id), 0.0, "one undo step");
    std::fs::remove_dir_all(&dir).ok();
}

/// Presses the button labelled `label` by keyboard.
fn press_by_keyboard(harness: &mut Harness<'static, Editor>, label: &str) {
    harness.get_by_label(label).focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
}

/// A whole-number field changes from the keyboard and from a screen reader, by whole steps, though
/// it drags slower than one unit a point.
#[test]
fn a_whole_number_field_steps_by_one_on_the_arrow_keys_and_a_screen_readers_increment() {
    let (mut harness, dir) = project_harness("whole-number");
    let editor = harness.state_mut();
    let made = editor.dispatch("terrain.create", &json!({ "resolution": 33, "size": [16, 16], "height": 8 }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.dispatch("scene.component.add", &json!({ "id": id, "component": "scatter" }), None).unwrap();
    editor.select_only(Some(id));
    harness.run_steps(2);
    let start = harness.state().terrain_brush.count;
    harness.get_by_label("A Dab Places").focus();
    harness.run_steps(2);
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    assert_eq!(harness.state().terrain_brush.count, start + 1, "Up adds one");
    harness.key_press(egui::Key::ArrowDown);
    harness.key_press(egui::Key::ArrowDown);
    harness.run_steps(2);
    assert_eq!(harness.state().terrain_brush.count, start - 1, "Down takes one away each time");
    harness.get_by_label("A Dab Places").increment_accesskit();
    harness.run_steps(2);
    assert_eq!(harness.state().terrain_brush.count, start, "a screen reader's Increment adds one");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_terrain_and_scatter_cards_work_at_the_objects_middle_and_say_what_really_happened() {
    let (mut harness, dir) = project_harness("terrain-middle");
    let editor = harness.state_mut();
    let made = editor.dispatch("terrain.create", &json!({ "resolution": 33, "size": [16, 16], "height": 8 }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.dispatch("scene.component.add", &json!({ "id": id, "component": "scatter" }), None).unwrap();
    // Far from the world's origin, so a dab there would miss the ground.
    let placed =
        |scale: f64| json!({ "id": id, "component": "transform", "value": { "position": [100, 0, 50], "rotation": [0, 0, 0], "scale": [scale, 1, 1] } });
    editor.dispatch("scene.component.set", &placed(1.0), None).unwrap();
    editor.select_only(Some(id));
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("the height map stays as it is").is_some(), "the card says what Chunk Cells changes");

    press_by_keyboard(&mut harness, "Sculpt Middle");
    assert!(terrain_at(&mut harness, id, [100.0, 50.0]) > 0.0, "raised at the terrain's middle ({})", harness.state().status);
    assert_eq!(harness.state().terrain_brush.said, "Sculpted: Raise");
    press_by_keyboard(&mut harness, "Place at Middle");
    let painted = harness.state().session.scene().get::<bayleaf_engine::scene::terrain::Scatter>(id).unwrap().painted.clone();
    let reach = harness.state().terrain_brush.radius + 0.01;
    assert!(!painted.is_empty(), "placed on the ground ({})", harness.state().status);
    assert!(painted.iter().all(|p| p[1].abs() <= reach && p[3].abs() <= reach), "round the object's middle: {painted:?}");

    // A command that fails is read out as failing, with its reason.
    harness.state_mut().dispatch("scene.component.set", &placed(0.0), None).unwrap();
    harness.run();
    press_by_keyboard(&mut harness, "Paint Middle");
    let said = harness.state().terrain_brush.said.clone();
    assert!(said.contains("flattens it") && !said.contains("Painted"), "read out: {said}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_dragging_sculpt_terrain_over_the_ground_raises_it_in_one_step() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-terrain-drag-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None).unwrap();
    let made = editor.dispatch("terrain.create", &json!({ "resolution": 65, "size": [32, 32], "height": 8 }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    editor.scene_view.orbit.flat = false;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 12.0);
    harness.run_steps(2);
    assert!(harness.query_by_label("Paint Terrain").is_some() && harness.query_by_label("Paint Scatter").is_none(), "a Terrain's brushes, and no Scatter's");
    harness.get_by_label("Sculpt Terrain").click();
    // A small brush, so the drag is several dabs.
    harness.state_mut().terrain_brush.radius = 0.5;
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let (from, to) = (view.center() - egui::vec2(240.0, 0.0), view.center() + egui::vec2(240.0, 0.0));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    for step in 1..=8 {
        harness.hover_at(from + (to - from) * (step as f32 / 8.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    keep_for_review(&picture(&mut harness), "scene-sculpt-terrain");
    assert!(terrain_highest(&mut harness, id) > 0.0, "the drag raised the ground ({})", harness.state().status);
    assert_eq!(harness.state().selected, Some(id), "sculpting does not change the selection");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(terrain_highest(&mut harness, id), 0.0, "the stroke is one undo step");
    harness.get_by_label("Move Tool").click();
    harness.run_steps(2);
    assert!(harness.state().scene_view.terrain_tool.is_none(), "a handle tool ends sculpting");
    std::fs::remove_dir_all(&dir).ok();
}

/// A GPU harness with a saved scene in a new folder named `name`, and a small flat Terrain object
/// selected, looked at from close by. Gives the folder and the object.
fn ground_harness(harness: &mut Harness<'static, Editor>, name: &str) -> (std::path::PathBuf, bayleaf_core::StableId) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None).unwrap();
    let made = editor.dispatch("terrain.create", &json!({ "resolution": 65, "size": [8, 8], "height": 8 }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    // After the view first frames the scene, so it stays where the test puts it.
    harness.run_steps(2);
    let editor = harness.state_mut();
    editor.scene_view.orbit.flat = false;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 15.0);
    harness.run_steps(2);
    (dir, id)
}

/// The ground of object `id`'s Terrain under world X and Z `at`.
fn terrain_at(harness: &mut Harness<'static, Editor>, id: bayleaf_core::StableId, at: [f64; 2]) -> f64 {
    let read = harness.state_mut().dispatch("terrain.sample", &json!({ "id": id, "points": [at] }), None).unwrap();
    read["samples"][0]["y"].as_f64().unwrap()
}

/// Drags in the Scene view through `path` (offsets from its middle), a frame each step between.
fn drag_through(harness: &mut Harness<'static, Editor>, path: &[egui::Vec2], mut between: impl FnMut(&mut Harness<'static, Editor>, usize)) {
    let middle = harness.get_by_label("Scene view").rect().center();
    harness.hover_at(middle + path[0]);
    harness.run();
    harness.drag_at(middle + path[0]);
    harness.run();
    for (i, pair) in path.windows(2).enumerate() {
        between(harness, i);
        for step in 1..=20 {
            harness.hover_at(middle + pair[0] + (pair[1] - pair[0]) * (step as f32 / 20.0));
            harness.run();
        }
    }
    harness.drop_at(middle + path[path.len() - 1]);
    harness.run();
}

#[test]
fn with_a_gpu_another_ground_brush_chosen_mid_drag_starts_its_own_undo_step() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let (dir, id) = ground_harness(&mut harness, "terrain-switch");
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": id, "component": "scatter" }), None).unwrap();
    harness.run_steps(2);
    harness.get_by_label("Sculpt Terrain").click();
    harness.state_mut().terrain_brush.radius = 0.5;
    harness.run_steps(2);
    let painted =
        |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<bayleaf_engine::scene::terrain::Scatter>(id).unwrap().painted.len();
    // Sculpting, then Paint Scatter chosen (as its key does) with the button still held.
    drag_through(&mut harness, &[egui::vec2(-80.0, 0.0), egui::vec2(0.0, 0.0), egui::vec2(80.0, 0.0)], |harness, segment| {
        if segment == 1 {
            harness.state_mut().scene_view.terrain_tool = Some(crate::terrain_brush::Kind::Scatter);
        }
    });
    assert!(terrain_highest(&mut harness, id) > 0.0 && painted(&harness) > 0, "both brushes did something ({})", harness.state().status);
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(painted(&harness), 0, "the first undo takes back the scattering");
    assert!(terrain_highest(&mut harness, id) > 0.0, "and not the sculpting, a step of its own");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(terrain_highest(&mut harness, id), 0.0, "the second undo flattens the ground");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_stroke_ends_when_another_tool_is_chosen_mid_drag() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let (dir, id) = ground_harness(&mut harness, "terrain-tool-off");
    harness.get_by_label("Sculpt Terrain").click();
    harness.state_mut().terrain_brush.radius = 0.5;
    harness.run_steps(2);
    // Sculpting on the left, then the Move tool chosen (as its key does) with the button still held.
    drag_through(&mut harness, &[egui::vec2(-80.0, 0.0), egui::vec2(-60.0, 0.0), egui::vec2(-40.0, 0.0)], |harness, segment| {
        if segment == 1 {
            harness.state_mut().scene_view.terrain_tool = None;
        }
    });
    assert!(terrain_highest(&mut harness, id) > 0.0, "the first stroke raised the ground ({})", harness.state().status);
    // Sculpt Terrain again, on the right: a stroke of its own, not the old one going on.
    harness.state_mut().select_only(Some(id));
    harness.state_mut().scene_view.terrain_tool = Some(crate::terrain_brush::Kind::Sculpt);
    harness.run_steps(2);
    drag_through(&mut harness, &[egui::vec2(40.0, 0.0), egui::vec2(80.0, 0.0)], |_, _| {});
    assert_eq!(terrain_at(&mut harness, id, [0.0, 0.0]), 0.0, "no line from where the first stroke stopped");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert!(terrain_highest(&mut harness, id) > 0.0, "undo takes back the second stroke only");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_stroke_that_leaves_the_ground_goes_on_where_it_comes_back() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let (dir, id) = ground_harness(&mut harness, "terrain-leave");
    harness.get_by_label("Sculpt Terrain").click();
    harness.state_mut().terrain_brush.radius = 0.5;
    harness.run_steps(2);
    // In on the left, off past the left edge, round through the sky, back in on the right.
    let path =
        [egui::vec2(-40.0, 0.0), egui::vec2(-300.0, 0.0), egui::vec2(-300.0, -250.0), egui::vec2(300.0, -250.0), egui::vec2(300.0, 0.0), egui::vec2(40.0, 0.0)];
    drag_through(&mut harness, &path, |_, _| {});
    assert!(terrain_highest(&mut harness, id) > 0.0, "the drag raised the ground ({})", harness.state().status);
    assert_eq!(terrain_at(&mut harness, id, [0.0, 0.0]), 0.0, "not between where it left the ground and where it came back");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_create_menu_makes_behaviour_trees_and_animation_states_and_opens_them_as_graphs() {
    let (mut harness, dir) = project_harness("create-graphs");
    for (item, field, name, file, domain) in [
        ("New Behaviour Tree", "Name of the new behaviour tree", "Guard", "Guard.bbehaviour", "behaviour"),
        ("New Animation States", "Name of the new animation states", "Hero", "Hero.banim", "animation"),
    ] {
        start_new(&mut harness, item);
        let typed = harness.get_by_label(field);
        assert!(typed.is_focused(), "the name field takes focus");
        typed.type_text(name);
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(dir.join(file).is_file(), "{file} is written");
        let open = harness.state().session.graph().map(|g| (g.graph.domain.clone(), g.path.clone().and_then(|p| p.file_name().map(|n| n.to_owned()))));
        assert_eq!(open, Some((domain.to_owned(), Some(file.into()))), "the new file opens as a graph of its kind");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// An object named "Path" with a straight spline from x -2 to x 2, selected.
fn spline_object(harness: &mut Harness<'static, Editor>) -> bayleaf_core::StableId {
    let spline = json!({"points": [
        {"position": [-2, 0, 0], "in": [-1, 0, 0], "out": [1, 0, 0]},
        {"position": [2, 0, 0], "in": [-1, 0, 0], "out": [1, 0, 0]}
    ]});
    let editor = harness.state_mut();
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Path", "components": { "spline": spline } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    harness.run_steps(2);
    id
}

fn spline_points(harness: &Harness<'static, Editor>, id: bayleaf_core::StableId) -> Vec<[f64; 3]> {
    harness.state().session.scene().get::<bayleaf_engine::scene::spline::Spline>(id).unwrap().points.iter().map(|p| p.position).collect()
}

#[test]
fn the_spline_card_chooses_adds_and_removes_points_by_keyboard_and_reads_out_what_it_did() {
    let mut harness = harness();
    let id = spline_object(&mut harness);
    press_by_keyboard(&mut harness, "Add Point");
    let points = spline_points(&harness, id);
    assert_eq!(points.len(), 3, "added ({})", harness.state().status);
    assert!(points[2][0] > 2.0, "with no point chosen, past the end: {points:?}");
    assert!(harness.query_by_label_contains("Point 3 added").is_some(), "what happened is read out");

    // The chosen point goes back by keyboard; a point added after it goes halfway to the next.
    harness.get_by_label("Selected Point").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowDown);
    harness.run_steps(2);
    assert_eq!(harness.state().spline.chosen(id, 3), Some(1), "point 2 chosen");
    press_by_keyboard(&mut harness, "Add Point");
    let points = spline_points(&harness, id);
    assert_eq!(points.len(), 4);
    assert!(points[2][0] > points[1][0] && points[2][0] < points[3][0], "between its neighbours: {points:?}");
    assert_eq!(harness.state().spline.chosen(id, 4), Some(2), "the new point is chosen");

    press_by_keyboard(&mut harness, "Remove Point");
    assert_eq!(spline_points(&harness, id).len(), 3);
    assert!(harness.query_by_label_contains("Point 3 removed").is_some());
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(spline_points(&harness, id).len(), 4, "each button press is one undo step");
}

#[test]
fn the_spline_card_sets_a_points_handles_and_roll_by_keyboard_and_reads_out_a_refused_snap() {
    use bayleaf_engine::scene::spline::{HandleMode, Spline};
    let mut harness = harness();
    let id = spline_object(&mut harness);
    let point = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<Spline>(id).unwrap().points[1];
    // Without a chosen point the last one's rows show; Corner points its handles at its neighbour.
    press_by_keyboard(&mut harness, "Corner");
    let corner = point(&harness);
    assert_eq!(corner.mode, HandleMode::Corner, "({})", harness.state().status);
    assert!(corner.in_handle[0] < -1.0 && corner.out_handle == [0.0; 3], "toward the point before it, none past the end: {corner:?}");
    assert!(harness.query_by_label_contains("Point 2: Corner").is_some(), "what happened is read out");

    harness.get_by_label("Roll").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    assert!(point(&harness).roll > 0.0, "the arrow keys roll the point: {:?}", point(&harness));

    // Nothing below the spline: the refusal is read out on the card and nothing moves.
    let before = harness.state().session.scene().get::<Spline>(id).cloned();
    press_by_keyboard(&mut harness, "Snap to Ground");
    assert_eq!(harness.state().session.scene().get::<Spline>(id).cloned(), before);
    let said = harness.state().spline.said.clone();
    assert!(!said.is_empty() && !said.contains("dropped"), "why it could not is read out: {said}");
}

#[test]
fn a_spreads_copies_turn_into_child_objects_from_its_card_by_keyboard() {
    let mut harness = harness();
    let path = spline_object(&mut harness);
    let editor = harness.state_mut();
    let spread = json!({ "spline": "Path", "spacing": 1, "scale": 0.5 });
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Posts", "components": { "spreadAlongSpline": spread } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    harness.run_steps(2);
    press_by_keyboard(&mut harness, "Turn Copies into Objects");
    let scene = harness.state().session.scene();
    assert_eq!(scene.children(Some(id)).len(), 5, "one object for each copy along the 4 long spline ({})", harness.state().status);
    assert!(scene.get::<bayleaf_engine::scene::spline::SpreadAlongSpline>(id).is_none());
    assert!(scene.get::<bayleaf_engine::scene::spline::Spline>(path).is_some(), "the spline stays");
}

#[test]
fn with_a_gpu_edit_spline_drags_a_point_in_one_step_and_keys_choose_add_and_remove_points() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let id = spline_object(&mut harness);
    let editor = harness.state_mut();
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 3.0);
    harness.run_steps(2);
    harness.get_by_label("Edit Spline").click();
    harness.run_steps(2);
    keep_for_review(&picture(&mut harness), "edit-spline");

    let view = harness.get_by_label("Scene view").rect();
    let on_screen = |harness: &Harness<'static, Editor>, x: f64, y: f64| {
        let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
        let clip = camera.view_proj() * camera.relative_point(bayleaf_core::math::DVec3::new(x, y, 0.0)).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let (from, to) = (on_screen(&harness, 2.0, 0.0), on_screen(&harness, 2.0, 1.0));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    let moved = spline_points(&harness, id)[1];
    assert!((moved[1] - 1.0).abs() < 0.1 && (moved[0] - 2.0).abs() < 0.1, "the point followed the pointer: {moved:?}");
    assert_eq!(harness.state().selected, Some(id), "dragging a point keeps the selection");
    assert_eq!(harness.state().spline.chosen(id, 2), Some(1), "and chooses it");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(spline_points(&harness, id)[1], [2.0, 0.0, 0.0], "the drag is one undo step");

    // By keyboard in the view: Insert adds after the chosen point, [ chooses the one before,
    // Backspace removes it; each is read out.
    harness.get_by_label("Scene view").focus();
    harness.run();
    harness.key_press(egui::Key::Insert);
    harness.run_steps(2);
    assert_eq!(spline_points(&harness, id).len(), 3, "Insert adds a point ({})", harness.state().status);
    harness.key_press(egui::Key::OpenBracket);
    harness.run_steps(2);
    assert_eq!(harness.state().spline.chosen(id, 3), Some(1));
    harness.key_press(egui::Key::Backspace);
    harness.run_steps(2);
    assert_eq!(spline_points(&harness, id).len(), 2, "Backspace removes the chosen point");
    assert!(harness.query_by_label_contains("Point 2 removed").is_some(), "read out under the view");
}

#[test]
fn a_sprite_card_picks_a_material_and_says_when_sprites_cannot_draw_it() {
    let (mut harness, dir) = project_harness("sprite-material");
    let catalog = &bayleaf_render::material::CATALOG;
    let mut lit = bayleaf_engine::graph::Graph::new(catalog);
    let out = lit.nodes[0].id;
    let light = lit.add_node(catalog, "mainLight", [0.0, 0.0]).unwrap();
    let link =
        bayleaf_engine::graph::Link { from: bayleaf_engine::graph::PinRef::new(light, "color"), to: bayleaf_engine::graph::PinRef::new(out, "baseColor") };
    lit.connect(catalog, link).unwrap();
    std::fs::write(dir.join("lit.bmaterial"), lit.to_json()).unwrap();
    std::fs::write(dir.join("plain.bmaterial"), bayleaf_engine::graph::Graph::new(catalog).to_json()).unwrap();
    let sprite = json!({ "color": [1, 1, 1, 1], "size": [1, 1], "material": "plain.bmaterial" });
    let editor = harness.state_mut();
    editor.dispatch("scene.object.create", &json!({ "name": "Glow", "components": { "sprite": sprite } }), None).unwrap();
    editor.project.rescan_soon();
    harness.run_steps(2);
    assert!(harness.query_all_by_label("Material").any(|n| n.value().as_deref() == Some("plain.bmaterial")), "the material is picked from the project");
    assert!(harness.query_all_by_label_contains("Main Light").next().is_none());

    let id = harness.state().selected.unwrap();
    let lit = json!({ "color": [1, 1, 1, 1], "size": [1, 1], "material": "lit.bmaterial" });
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": id, "component": "sprite", "value": lit }), None).unwrap();
    harness.run_steps(2);
    assert!(harness.query_all_by_label_contains("Main Light").next().is_some(), "the card says why the sprite draws without it");
    std::fs::remove_dir_all(&dir).ok();
}

/// Project Settings open at Preferences, where the Theme section is.
fn open_preferences(harness: &mut Harness<'static, Editor>) {
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Preferences").click();
    harness.run_steps(2);
}

#[test]
fn a_high_contrast_theme_is_chosen_from_its_tile_by_keyboard_and_the_editor_draws_with_it() {
    use crate::personalization::{ThemeChoice, ThemeId};
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    open_preferences(&mut harness);
    let panel_fill = |harness: &Harness<'static, Editor>| harness.ctx.style_of(harness.ctx.theme()).visuals.panel_fill;
    let before = panel_fill(&harness);
    for (tile, id, kind) in [("Ink, high contrast", ThemeId::Ink, egui::Theme::Dark), ("Snow, high contrast", ThemeId::Snow, egui::Theme::Light)] {
        assert_eq!(harness.get_by_role_and_label(Role::RadioButton, tile).accesskit_node().toggled(), Some(Toggled::False));
        harness.get_by_role_and_label(Role::RadioButton, tile).focus();
        harness.run();
        harness.key_press(egui::Key::Space);
        harness.run_steps(2);
        assert_eq!(harness.state().personalization.theme, ThemeChoice::Always(id));
        assert_eq!(harness.ctx.theme(), kind, "{tile} draws on egui's {kind:?} base, whatever the system says");
        assert_eq!(crate::theme::tokens_for(&harness.ctx).panel, id.tokens().panel, "the tokens are {tile}'s");
        assert_eq!(panel_fill(&harness), id.tokens().panel, "egui's own panels follow");
        assert_eq!(harness.get_by_role_and_label(Role::RadioButton, tile).accesskit_node().toggled(), Some(Toggled::True), "the tile reads as chosen");
    }
    assert_ne!(panel_fill(&harness), before, "the colours changed");
    // Kept with the editor's settings.
    let mut again = Editor::default();
    again.restore_personalization(&harness.state().personalization_text());
    assert_eq!(again.personalization.theme, ThemeChoice::Always(ThemeId::Snow));
}

#[test]
fn auto_goes_between_the_dark_and_the_light_theme_chosen_for_it_as_the_system_changes() {
    use crate::personalization::{ThemeChoice, ThemeId};
    use egui::accesskit::Role;
    let mut harness = harness();
    open_preferences(&mut harness);
    for (combo, option, other_kind) in [("Dark theme", "Tide", "Linen"), ("Light theme", "Linen", "Tide")] {
        harness.get_by_role_and_label(Role::ComboBox, combo).click();
        harness.run_steps(2);
        assert!(harness.query_by_role_and_label(Role::Button, other_kind).is_none(), "{combo} offers only themes of its kind");
        harness.get_by_role_and_label(Role::Button, option).click();
        harness.run_steps(2);
    }
    let mine = harness.state().personalization;
    assert_eq!((mine.theme, mine.auto.dark, mine.auto.light), (ThemeChoice::Auto, ThemeId::Tide, ThemeId::Linen));
    for (system, id) in [(egui::Theme::Dark, ThemeId::Tide), (egui::Theme::Light, ThemeId::Linen)] {
        harness.input_mut().system_theme = Some(system);
        harness.run_steps(2);
        assert_eq!(harness.ctx.theme(), system);
        assert_eq!(crate::theme::tokens_for(&harness.ctx).panel, id.tokens().panel, "Auto uses {id:?} while the system is {system:?}");
        assert_eq!(harness.ctx.style_of(harness.ctx.theme()).visuals.panel_fill, id.tokens().panel);
    }
}

#[test]
fn with_a_gpu_the_editor_is_drawn_in_the_chosen_themes_own_colours() {
    use crate::personalization::{ThemeChoice, ThemeId};
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    open_preferences(&mut harness);
    for id in ThemeId::ALL {
        harness.state_mut().personalization.theme = ThemeChoice::Always(id);
        harness.run_steps(3);
        let picture = picture(&mut harness);
        keep_for_review(&picture, &format!("theme-{}", id.key()));
        // The colour most of the window is drawn in is one of the theme's own backgrounds.
        let mut counts = std::collections::HashMap::new();
        for pixel in picture.rgba.as_chunks::<4>().0.iter().step_by(7) {
            *counts.entry([pixel[0], pixel[1], pixel[2]]).or_insert(0usize) += 1;
        }
        let (most, _) = counts.into_iter().max_by_key(|(_, n)| *n).unwrap();
        let t = id.tokens();
        let backgrounds = [t.backdrop, t.panel, t.surface, t.field].map(|c| [c.r(), c.g(), c.b()]);
        assert!(backgrounds.contains(&most), "{id:?}: the window is mostly {most:?}, not one of its backgrounds");
    }
}

/// What a test holds of an export it says is running: how far it is, its stop, and where its answer goes.
type HeldExport = (
    std::sync::Arc<std::sync::Mutex<bayleaf_engine::export::Progress>>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::sync::mpsc::Sender<Result<bayleaf_engine::export::Finished, bayleaf_engine::CommandError>>,
);

/// An export the test runs by hand: at `step`, with `done` of `total` parts.
fn running_export(harness: &mut Harness<'static, Editor>, step: bayleaf_engine::export::Step, done: usize, total: usize) -> HeldExport {
    let progress = std::sync::Arc::new(std::sync::Mutex::new(bayleaf_engine::export::Progress { step, done, total, doing: "serde".to_owned() }));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (sender, answer) = std::sync::mpsc::channel();
    harness.state_mut().exports.running = Some(crate::export_progress::Running {
        started: std::time::Instant::now(),
        progress: std::sync::Arc::clone(&progress),
        stop: std::sync::Arc::clone(&stop),
        answer,
        web: false,
    });
    (progress, stop, sender)
}

#[test]
fn an_export_says_where_the_game_went_aloud_and_opens_its_folder() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-export-done-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Game") }), None);
    harness.run();
    let player = dir.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &bayleaf_engine::export::FORMATS].concat()).unwrap();
    crate::export_progress::start(harness.state_mut(), &json!({ "folder": dir.join("out"), "player": player }));
    assert!(harness.state().exports.running.is_some(), "it writes in the background");
    for _ in 0..400 {
        // One frame at a time: the export's thread finishes when it does.
        harness.run_steps(1);
        if harness.state().exports.running.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    // The notice's first frame only sizes it.
    harness.run();
    assert!(harness.state().exports.running.is_none(), "the export finished: {}", harness.state().status);
    let said = harness.query_all_by_label_contains("Export finished").next().expect("the editor says it finished");
    let said = egui_kittest::kittest::NodeT::accesskit_node(&said);
    assert_eq!(said.live(), egui::accesskit::Live::Polite, "and screen readers read it out");
    let text = said.label().or_else(|| said.value()).unwrap_or_default();
    assert!(text.contains(&dir.join("out").join("Game").display().to_string()), "with where the game is: {text}");
    assert!(harness.query_by_label_contains("Took ").is_some(), "and how long it took");
    let out = dir.join("out").join("Game");
    let opened = harness.state().exports.opened.clone();
    assert!(opened.len() == 1 && opened[0].starts_with(&out), "the game's folder is shown once: {opened:?}");
    assert!(harness.state().session.console().iter().any(|l| l.text.starts_with("Exported")), "the console says so too");

    harness.get_by_label("Open Folder").click();
    harness.run();
    assert_eq!(harness.state().exports.opened.len(), 2, "Open Folder shows it again");
    harness.get_by_label("Dismiss").click();
    harness.run();
    assert!(harness.query_all_by_label_contains("Export finished").next().is_none(), "the notice goes when dismissed");

    // With Open the folder when done unticked, the next export opens nothing.
    harness.state_mut().personalization.open_export_folder = false;
    crate::export_progress::start(harness.state_mut(), &json!({ "folder": dir.join("again"), "player": player }));
    for _ in 0..400 {
        // One frame at a time: the export's thread finishes when it does.
        harness.run_steps(1);
        if harness.state().exports.running.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    // The notice's first frame only sizes it.
    harness.run();
    assert!(harness.query_all_by_label_contains("Export finished").next().is_some(), "{}", harness.state().status);
    assert_eq!(harness.state().exports.opened.len(), 2, "nothing more was opened");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_failed_export_says_why_with_the_build_log_to_copy_and_opens_nothing() {
    let mut harness = harness();
    let (_progress, _stop, sender) = running_export(&mut harness, bayleaf_engine::export::Step::Building, 3, 10);
    harness.run();
    let log = "the native player did not build:\nerror[E0425]: cannot find value `speed` in this scope\nerror: could not compile `mover`";
    sender.send(Err(bayleaf_engine::CommandError::Failed(log.to_owned()))).unwrap();
    harness.run();
    let said = harness.query_all_by_label_contains("Export failed: the native player did not build").next().expect("the editor says why");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&said).live(), egui::accesskit::Live::Polite);
    assert!(harness.state().exports.opened.is_empty(), "no folder opens after a failure");
    assert!(harness.query_by_label_contains("could not compile").is_none(), "the notice keeps the log for the Export window");

    harness.get_by_label("Show Log").click();
    harness.run_steps(3);
    assert!(harness.state().export_window.is_some(), "Show Log opens the Export window");
    assert!(harness.query_by_label_contains("error: could not compile `mover`").is_some(), "which shows the build's last lines");
    harness.get_by_label("Copy Log").click();
    harness.run_steps(2);
    assert!(harness.state().status.contains("copied"), "{}", harness.state().status);
}

#[test]
fn a_running_export_shows_its_step_in_the_status_bar_and_cancel_stops_it_where_it_can() {
    use bayleaf_engine::export::Step;
    let mut harness = harness();
    let (progress, stop, sender) = running_export(&mut harness, Step::Reading, 2, 5);
    harness.run();
    let bar = harness.get_by_role_and_label(egui::accesskit::Role::ProgressIndicator, "Reading the game's files: 2 of 5");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&bar).numeric_value().is_some_and(|v| v > 0.0), "the bar exposes how far it is");
    bar.click();
    harness.run_steps(3);
    assert!(harness.state().export_window.is_some(), "the status bar's progress opens the Export window");

    // While the game's folder is written, Cancel cannot stop it, and says so.
    if let Ok(mut now) = progress.lock() {
        *now = bayleaf_engine::export::Progress { step: Step::Writing, ..Default::default() };
    }
    harness.run_steps(2);
    let cancel = harness.get_by_role_and_label(egui::accesskit::Role::Button, "Cancel");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&cancel).is_disabled(), "not while the folder is written");
    if let Ok(mut now) = progress.lock() {
        *now = bayleaf_engine::export::Progress { step: Step::Building, done: 1, total: 4, doing: String::new() };
    }
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Cancel").click();
    harness.run_steps(2);
    assert!(stop.load(std::sync::atomic::Ordering::Relaxed), "Cancel asks the build to stop");
    assert!(harness.query_by_label_contains("Stopping…").is_some());
    sender.send(Err(bayleaf_engine::CommandError::Failed("the build was stopped".to_owned()))).unwrap();
    harness.run_steps(3);
    assert!(harness.query_all_by_label_contains("Export cancelled").next().is_some(), "it says it was cancelled, not that it failed");
    assert!(harness.state().exports.opened.is_empty(), "and opens nothing");
}

/// Opens the Modules window from Window > Modules….
fn open_modules_window(harness: &mut Harness<'static, Editor>) {
    harness.get_by_label("Window").click();
    harness.run();
    harness.get_by_label("Modules…").click();
    harness.run_steps(2);
    assert!(harness.state().modules_window.is_some(), "Window > Modules… opens the window");
}

/// Whether the open project has the module `id` on.
fn module_on(harness: &mut Harness<'static, Editor>, id: &str) -> bool {
    let listed = harness.state_mut().dispatch("project.modules", &json!({}), None).unwrap();
    listed["modules"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["on"] == true
}

/// A new project from the starting point `start`, with the Modules window open.
fn modules_window_harness(start: &str, name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-modules-window-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": start }), None).unwrap();
    harness.run();
    open_modules_window(&mut harness);
    (harness, dir)
}

#[test]
fn the_modules_window_switches_a_module_by_keyboard_and_says_what_changed() {
    let (mut harness, dir) = modules_window_harness("3d", "keys");
    assert!(harness.get_by_label("Search modules").is_focused(), "the search takes the keyboard as the window opens");
    // The header counts the modules on, out of every module.
    let total = format!(" of {} on", bayleaf_engine::modules::MODULES.len());
    let count = |harness: &Harness<'static, Editor>| {
        let node = harness.get_by_label_contains(&total);
        let node = egui_kittest::kittest::NodeT::accesskit_node(&node);
        node.label().or_else(|| node.value()).unwrap_or_default()
    };
    let before = count(&harness);
    let switch = harness.get_by_role_and_label(egui::accesskit::Role::Switch, "Sound");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&switch).toggled(), Some(egui::accesskit::Toggled::True), "the switch shows the module on");
    switch.focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert!(!module_on(&mut harness, "audio"), "Space on the switch turns the module off");
    let switch = harness.get_by_role_and_label(egui::accesskit::Role::Switch, "Sound");
    assert!(switch.is_focused(), "the keyboard stays on the switch");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&switch).toggled(), Some(egui::accesskit::Toggled::False), "and it shows the module off");
    let said = harness.get_by_label("Sound is off.");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&said).live(), egui::accesskit::Live::Polite, "the change is said to screen readers");
    assert_ne!(count(&harness), before, "the count of modules on changed");
    // The details follow the switch the keyboard is on: Sound's, with what it adds.
    assert!(harness.query_by_label("Off for this project").is_some(), "the details show the module switched, and that it is off");
    assert!(harness.query_all_by_label_contains("Audio Source").next().is_some(), "and its components");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(module_on(&mut harness, "audio"), "Enter turns it on again");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().modules_window.is_none(), "Esc closes the window");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn turning_off_a_module_others_need_asks_and_names_them() {
    let (mut harness, dir) = modules_window_harness("2d", "needs");
    harness.get_by_role_and_label(egui::accesskit::Role::Switch, "2D Drawing").click();
    harness.run_steps(2);
    assert!(module_on(&mut harness, "render2d"), "nothing changes before the answer");
    let asked = harness.get_by_label_contains("Turning off 2D Drawing also turns off 2D Lights, Tile Maps, Sprite Animation");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&asked).live(), egui::accesskit::Live::Polite, "the question is said to screen readers");
    assert!(harness.get_by_role_and_label(egui::accesskit::Role::Button, "Turn Off").is_focused(), "the answer takes the keyboard");
    keep_for_review(&picture(&mut harness), "modules");

    // Keep On leaves them all on and gives the keyboard back to the switch.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Keep On").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Turning off 2D Drawing").is_none(), "the question is gone");
    assert!(module_on(&mut harness, "render2d") && module_on(&mut harness, "tilemap"));
    assert!(harness.get_by_role_and_label(egui::accesskit::Role::Switch, "2D Drawing").is_focused(), "the keyboard is back on the switch");

    // Asked again and answered, it turns off with what needs it; what needs nothing stays.
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    for id in ["render2d", "lights2d", "tilemap", "animation2d"] {
        assert!(!module_on(&mut harness, id), "{id} turned off");
    }
    assert!(module_on(&mut harness, "physics2d"), "2D Physics does not need 2D Drawing and stays on");
    assert!(harness.query_by_label_contains("2D Drawing is off, with").is_some(), "the window says what turned off");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_modules_window_search_narrows_the_list_and_says_how_many_match() {
    let (mut harness, dir) = modules_window_harness("3d", "search");
    let switches = |harness: &Harness<'static, Editor>| harness.query_all_by_role(egui::accesskit::Role::Switch).count();
    let all = switches(&harness);
    harness.get_by_label("Search modules").type_text("tile");
    harness.run_steps(2);
    assert_eq!(switches(&harness), 1, "only Tile Maps is left");
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Switch, "Tile Maps").is_some());
    let said = harness.get_by_label("1 module matches");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&said).live(), egui::accesskit::Live::Polite, "the count is said as the list narrows");
    // A component's name finds its module too.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.get_by_label("Search modules").type_text("rigid body");
    harness.run_steps(2);
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Switch, "3D Physics").is_some(), "Rigid Body finds 3D Physics");
    assert!(switches(&harness) < all);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.get_by_label("Search modules").type_text("nothing like this");
    harness.run_steps(2);
    assert_eq!(switches(&harness), 0);
    assert!(harness.query_by_label("No modules match").is_some(), "the window says nothing matches");
    std::fs::remove_dir_all(&dir).ok();
}

/// A new project with an `art` folder, its files shown in the Project panel.
fn folder_style_project(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-folder-style-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    (harness, dir)
}

/// Opens the focused folder's menu with Shift+F10, then `menu` in it and `entry` in that, each by
/// moving the keyboard's focus to it and pressing Enter.
fn choose_by_keyboard(harness: &mut Harness<'static, Editor>, menu: &str, entry: &str) {
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    harness.run();
    for label in [menu, entry] {
        harness.get_by_label(label).focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
    }
}

#[test]
fn a_folder_takes_a_colour_and_a_badge_from_its_menu_by_keyboard_and_keeps_them_in_the_project() {
    let (mut harness, dir) = folder_style_project("keys");
    harness.get_by_label("art, Folder").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    harness.run();
    assert!(harness.query_by_label("Open Folder").is_some(), "Shift+F10 opens the folder's menu");
    assert!(harness.get_by_label("Open Folder").is_focused(), "Shift+F10 opens the folder's menu with focus on its first entry");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.get_by_label("art, Folder").is_focused(), "Escape gives focus back to the folder");

    choose_by_keyboard(&mut harness, "Colour", "Teal");
    let folder = harness.get_by_label("art, Folder, Teal");
    assert!(folder.is_focused(), "the folder takes the keyboard back, and its name now says its colour");
    choose_by_keyboard(&mut harness, "Badge", "Star");
    assert!(harness.get_by_label("art, Folder, Teal, Star badge").is_focused(), "and its badge");
    assert!(harness.query_by_label("art, Teal, Star badge").is_some(), "the folder tree says the same");
    harness.check_accessibility();
    let styles = harness.state_mut().dispatch("project.folder.styles", &json!({}), None).unwrap();
    assert_eq!(styles["folders"]["art"], json!({ "color": "teal", "badge": "star" }), "kept in the project file");

    // The project opened again, in another editor, draws the folder the same.
    let mut again = self::harness();
    again.state_mut().dispatch("project.open", &json!({ "path": dir }), None);
    again.run_steps(2);
    assert!(again.query_by_label("art, Folder, Teal, Star badge").is_some(), "the style is the project's, not the editor's");

    // Reset draws it as every folder again.
    again.get_by_label("art, Folder, Teal, Star badge").focus();
    again.run();
    again.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    again.run();
    again.get_by_label("Reset Colour and Badge").focus();
    again.run();
    again.key_press(egui::Key::Enter);
    again.run();
    assert!(again.get_by_label("art, Folder").is_focused());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn renaming_a_styled_folder_in_the_project_panel_keeps_its_colour() {
    let (mut harness, dir) = folder_style_project("rename");
    harness.state_mut().dispatch("project.folder.style", &json!({ "path": "art", "color": "pink" }), None).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    harness.get_by_label("art, Folder, Pink").focus();
    harness.run();
    harness.key_press(egui::Key::F2);
    harness.run();
    let field = harness.get_by_label("New name of art");
    field.type_text("pictures");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(harness.query_by_label("pictures, Folder, Pink").is_some(), "the colour went along with the new name");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_styled_folders_are_drawn_in_their_colours_with_their_badges() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-folder-look-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    let looks = [
        ("red", "heart"),
        ("orange", "flag"),
        ("yellow", "lock"),
        ("green", "tools"),
        ("teal", "image"),
        ("blue", "sound"),
        ("purple", "code"),
        ("pink", "scene"),
        ("grey", "warning"),
    ];
    for (color, badge) in looks {
        std::fs::create_dir_all(dir.join(color).join("inside")).unwrap();
        harness.state_mut().dispatch("project.folder.style", &json!({ "path": color, "color": color, "badge": badge }), None).unwrap();
    }
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let drawn = picture(&mut harness);
    keep_for_review(&drawn, "folders-icons");
    let teal = harness.get_by_label("teal, Folder, Teal, Image badge").rect();
    let t = crate::theme::tokens_for(&harness.ctx);
    let (_, front) = crate::folder_icon::shades(t, bayleaf_engine::folder_styles::FolderColor::Teal);
    let mut found = false;
    for y in teal.top() as u32..teal.bottom() as u32 {
        for x in teal.left() as u32..teal.right() as u32 {
            let at = ((y * drawn.width + x) * 4) as usize;
            found |= drawn.rgba[at..at + 3] == [front.r(), front.g(), front.b()];
        }
    }
    assert!(found, "the teal folder is drawn in the theme's teal");
    harness.get_by_label("List").click();
    harness.run_steps(2);
    keep_for_review(&picture(&mut harness), "folders-list");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_solid_tile_is_made_one_way_in_the_inspector_and_its_angle_is_set_there() {
    let (mut harness, dir) = project_harness("one-way-tile");
    bayleaf_render::Image { width: 32, height: 16, pixels: vec![180; 32 * 16 * 4] }.write_png(&dir.join("ledges.png")).unwrap();
    let path = dir.join("ledges.btileset");
    let set = bayleaf_engine::scene::tiles::TileSet::cut("ledges.png", 32, 16, [16, 16]).unwrap();
    set.save(&path).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    harness.get_by_label("ledges, Tile Set").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("One Way").is_none(), "only a solid tile can be one-way");
    harness.get_by_label("Solid").click();
    harness.run_steps(2);
    harness.get_by_label("One Way").click();
    harness.run_steps(2);
    let read = bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap();
    assert!(read.one_way(0).is_some(), "the chosen tile is one-way: {:?}", read.one_way);
    let angle = harness.get_by_label("Angle");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&angle).numeric_value().is_some(), "its angle is a number to edit");
    angle.focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    let turned = bayleaf_engine::scene::tiles::TileSet::load(&path).unwrap();
    assert!(turned.one_way(0).is_some_and(|o| o.angle > 0.0), "the arrow keys turn it: {:?}", turned.one_way);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_set_card_makes_the_chosen_tile_a_variant_and_a_group_join_another_by_keyboard() {
    use bayleaf_engine::scene::tiles::{TileSet, TileVariant};
    use egui_kittest::kittest::NodeT as _;
    let (mut harness, dir) = project_harness("tile-variants");
    // 24 tiles: Grass on 0 to 15, Water's one tile 17, tile 20 free.
    bayleaf_render::Image { width: 64, height: 24, pixels: vec![120; 64 * 24 * 4] }.write_png(&dir.join("meadow.png")).unwrap();
    harness.state_mut().dispatch("tileset.create", &json!({ "image": "meadow.png", "tileSize": [8, 8] }), None).unwrap();
    let path = dir.join("meadow.btileset");
    harness.state_mut().dispatch("tileset.group.set", &json!({ "path": path, "name": "Grass", "kind": "sides", "first": 0 }), None).unwrap();
    harness.state_mut().dispatch("tileset.group.set", &json!({ "path": path, "name": "Water", "kind": "sides", "tiles": [[0, 17]] }), None).unwrap();
    harness.state_mut().inspect_file(path.clone());
    harness.run_steps(2);
    harness.get_by_label_contains("Tiles: tile 0 of 24").focus();
    harness.run();
    // Two rows down and four along: tile 20 of the eight-wide sheet.
    for key in [egui::Key::ArrowDown, egui::Key::ArrowDown, egui::Key::ArrowRight, egui::Key::ArrowRight, egui::Key::ArrowRight, egui::Key::ArrowRight] {
        harness.key_press(key);
        harness.run();
    }
    // Tile 20 shows now and then in place of Grass's tile 0, the field's first tile.
    harness.get_by_label("Add Tile 20 as Variant").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let set = TileSet::load(&path).unwrap();
    assert_eq!(set.groups[0].variants, [TileVariant { pattern: 0, tile: 20, weight: 1.0 }], "{}", harness.state().status);
    assert!(harness.query_by_label_contains("Tile 20 is a variant in Grass").is_some(), "the card says what the tile is");
    harness.get_by_label("Remove Variant").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(TileSet::load(&path).unwrap().groups[0].variants.is_empty());

    let joins = harness.get_by_label("Water, joined by Grass");
    assert_eq!(joins.accesskit_node().toggled(), Some(egui::accesskit::Toggled::False));
    joins.focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    let set = TileSet::load(&path).unwrap();
    assert_eq!((set.groups[0].joins.as_slice(), set.groups[1].joins.as_slice()), (&["Water".to_owned()][..], &[][..]), "Grass joins Water, not the other way");
    assert_eq!(harness.get_by_label("Water, joined by Grass").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "and says so");
    std::fs::remove_dir_all(&dir).ok();
}

/// A Saved Object that keeps only some components lists the object's components as check boxes,
/// each switched from the keyboard.
#[test]
fn a_saved_objects_card_chooses_the_components_it_keeps_by_keyboard() {
    let mut harness = harness();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Hero", "components": { "savedObject": {} } }), None).unwrap();
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    let hero = harness.state().selected.expect("the new object is selected");
    let saved = |harness: &Harness<'static, Editor>| harness.state().session.scene().component(hero, "savedObject").unwrap();
    assert!(harness.query_by_label("Components to Keep").is_none(), "keeping every component, the card lists none");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "All Components").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(saved(&harness)["allComponents"], false);
    assert!(harness.query_by_label("Components to Keep").is_some(), "now it lists them");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Transform").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(saved(&harness)["components"], json!(["transform"]), "the box keeps the Transform");
    let checked = egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Transform")).toggled();
    assert_eq!(checked, Some(egui::accesskit::Toggled::True), "and reads as checked");
}

/// The Game tab's Saves section saves, lists, loads and deletes a slot, each by keyboard, and says
/// what it did in a live region.
#[test]
fn the_saves_section_saves_loads_and_deletes_a_slot_by_keyboard() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-saves-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": "empty" }), None).unwrap();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(3);
    assert!(harness.query_by_label("No saves yet.").is_some(), "the section starts empty");
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Slot").focus();
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Slot").type_text("First");
    harness.run_steps(2);
    let press = |harness: &mut Harness<'static, Editor>, label: &str| {
        harness.get_by_role_and_label(egui::accesskit::Role::Button, label).focus();
        harness.run_steps(2);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(3);
    };
    press(&mut harness, "Save");
    let file = dir.join("saves").join("slots").join("First.bsave");
    assert!(file.is_file(), "Save writes the slot");
    let live = egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Saved First.")).live();
    assert_eq!(live, egui::accesskit::Live::Polite, "what it did is read out");
    assert!(harness.query_by_label_contains("First, saved").is_some(), "the slot is listed");
    press(&mut harness, "Load");
    assert!(harness.query_by_label("Loaded First.").is_some());
    press(&mut harness, "Delete");
    assert!(!file.exists() && harness.query_by_label("Deleted First.").is_some());
    harness.get_by_label("Stop playing").click();
    harness.run_steps(2);
    assert!(!harness.state().session.is_dirty(), "saving and loading never dirty the scene");
    std::fs::remove_dir_all(&dir).ok();
}

/// A saved scene with two cameras (Near, then Far) and a Hero, the Keyframes panel showing with
/// no timeline open. Returns the folder, to remove afterwards.
fn cutscene_scene(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-cutscene-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("intro.bscene") }), None);
    let camera = json!({ "projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 1000 });
    for name in ["Near", "Far"] {
        editor.dispatch("scene.object.create", &json!({ "name": name, "components": { "camera": camera } }), None);
    }
    editor.dispatch("scene.object.create", &json!({ "name": "Hero" }), None);
    editor.dispatch("scene.save", &json!({}), None);
    editor.show_panel(crate::Panel::Keyframes);
    harness.run();
    (harness, dir)
}

fn cut_times(harness: &Harness<'static, Editor>) -> Vec<f32> {
    let doc = harness.state().session.timeline().unwrap();
    doc.timeline.cutscene.as_ref().map(|c| c.cuts.iter().map(|k| k.time).collect()).unwrap_or_default()
}

fn named(harness: &Harness<'static, Editor>, name: &str) -> bayleaf_core::StableId {
    let scene = harness.state().session.scene();
    scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some(name)).unwrap()
}

#[test]
fn a_cutscene_is_made_and_its_camera_cuts_keyed_in_the_keyframes_panel_by_keyboard() {
    let (mut harness, dir) = cutscene_scene("keys");
    harness.get_by_label("New Cutscene").click();
    harness.run();
    assert!(harness.state().session.timeline().is_some_and(|d| d.timeline.is_cutscene()), "the panel makes a cutscene for the scene");
    assert!(dir.join("intro Cutscene.btimeline").exists(), "beside the scene's file");

    // K on the Camera Cuts row cuts to a camera at the playhead.
    harness.get_by_label("Camera Cuts, 0 keys").focus();
    harness.run();
    harness.key_press(egui::Key::K);
    harness.run();
    assert_eq!(cut_times(&harness), [0.0], "K places a cut at the playhead");
    let near = named(&harness, "Near");
    let far = named(&harness, "Far");
    assert_eq!(bayleaf_render::camera_object(harness.state().session.scene()), Some(near), "the playhead shows the cut's camera");

    // A second later, Enter cuts to the other camera.
    harness.get_by_label("Playhead").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    harness.run();
    harness.get_by_label("Camera Cuts, 1 key").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(cut_times(&harness), [0.0, 1.0]);
    assert_eq!(bayleaf_render::camera_object(harness.state().session.scene()), Some(far), "the new cut goes to another camera, and shows");

    // Right goes to the key at the playhead; Alt+Right moves it, Delete deletes it, Ctrl+Z brings it back.
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("Cut to Far at 1.00 seconds").is_focused(), "Right goes to the cut at the playhead");
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowRight);
    harness.run();
    let times = cut_times(&harness);
    assert!(times[1] > 1.0 && times[1] < 1.2, "Alt+Right moves the cut later: {times:?}");
    assert!(harness.query_all_by_label_contains("Cut to Far at 1.10 seconds").next().is_some_and(|k| k.is_focused()), "the focus follows the cut");
    assert!(harness.query_by_label("Camera").is_some(), "the selected cut's settings show beside the lanes");
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(cut_times(&harness), [0.0], "Delete deletes the cut");
    assert!(harness.get_by_label("Camera Cuts, 1 key").is_focused(), "and the focus goes back to its row");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(cut_times(&harness).len(), 2, "Ctrl+Z brings it back in one step");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn selected_objects_are_bound_to_a_cutscene_and_get_an_on_off_track_from_the_toolbar() {
    let (mut harness, dir) = cutscene_scene("bind");
    crate::timeline_view::new_cutscene(harness.state_mut());
    harness.run();
    let hero = named(&harness, "Hero");
    harness.state_mut().select_only(Some(hero));
    harness.run();
    harness.get_by_label("Bind Selected Objects").click();
    harness.run();
    assert!(harness.state().session.timeline().unwrap().timeline.part(hero).is_some(), "the selected Hero takes part");
    assert!(harness.query_all_by_label_contains("1 object bound").next().is_some(), "and the panel says so");
    harness.get_by_label("Add Cutscene Track").click();
    harness.run();
    harness.get_by_label("On/Off Track for Hero").click();
    harness.run();
    harness.get_by_label("Hero On/Off, 0 keys").focus();
    harness.run();
    harness.key_press(egui::Key::K);
    harness.run_steps(2);
    let active = harness.state().session.timeline().unwrap().timeline.part(hero).and_then(|p| p.active.clone()).unwrap();
    assert_eq!(active.len(), 1, "K keys the Hero");
    assert!(!active[0].on, "the first key turns it off");
    assert!(!harness.state().session.scene().is_shown(hero), "and the playhead shows it off");
    assert!(!harness.state().session.is_dirty(), "the pose does not change the scene");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_selected_mix_on_a_plane_shows_its_points_and_a_typed_point_is_one_undo_step() {
    let mut harness = graph_harness("animation");
    let editor = harness.state_mut();
    let plane = editor.dispatch("graph.node.add", &json!({ "kind": "mixPlane", "position": [300, 40] }), None).unwrap()["node"].as_u64().unwrap();
    for (i, clip) in ["Walk", "Run"].into_iter().enumerate() {
        let node = editor.dispatch("graph.node.add", &json!({ "kind": "clip", "position": [0, 100 * i] }), None).unwrap()["node"].clone();
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "clip", "value": clip }), None).unwrap();
        let to = format!("m{}", i + 1);
        editor.dispatch("graph.link.add", &json!({ "from": { "node": node, "pin": "motion" }, "to": { "node": plane, "pin": to } }), None).unwrap();
    }
    harness.run();
    assert!(harness.query_by_label("Motion 1 X").is_none(), "nothing selected, no points");
    harness.get_by_label_contains(&format!("Mix on a Plane node {plane}")).click();
    harness.run();
    assert!(harness.query_by_label("Motion 3 X").is_none(), "only the linked motions have points");
    assert!(harness.query_by_label_contains("Points on the plane: Motion 1 at").is_some(), "the picture says where the points are");
    let steps = harness.state().session.history().len();
    harness.get_by_label("Motion 2 Y").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    let points = graph(&harness).value(plane as u32, "points").and_then(bayleaf_engine::graph::as_points).expect("the points were set");
    let start = bayleaf_engine::anim::states::PLANE_POINTS[1];
    assert!(points[1][1] > start[1] + 0.15, "two steps up from the keyboard: {points:?}");
    assert_eq!(points[0], bayleaf_engine::anim::states::PLANE_POINTS[0], "the other points stay");
    assert_eq!(harness.state().session.history().len(), steps + 1, "the steps merge into one undo step");
    harness.check_accessibility();
}

#[test]
fn skeleton_bodies_in_the_inspector_offer_to_make_the_bodies() {
    let mut harness = harness();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Figure", "components": { "skeletonBodies": { "limp": false } } }), None);
    harness.run();
    let make = harness.get_by_label("Make Bodies");
    make.click();
    harness.run_steps(2);
    // The button goes through Make Skeleton Bodies, whose outcome the status bar reports.
    let status = harness.state().status.clone();
    assert!(status.starts_with("Make Skeleton Bodies:"), "{status}");
    harness.check_accessibility();
}

#[test]
fn a_prefab_gets_a_variant_from_its_menu_which_marks_its_own_changes_and_reverts_one_by_keyboard() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-variant-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None).unwrap();
    let light = json!({ "color": [1, 1, 1], "intensity": 1, "range": 10 });
    let goblin = editor.dispatch("scene.object.create", &json!({ "name": "Goblin", "components": { "pointLight": light } }), None).unwrap()["id"].clone();
    editor.dispatch("scene.prefab.create", &json!({ "id": goblin, "path": "goblin.bprefab" }), None).unwrap();
    editor.project.current = dir.clone();
    editor.project.rescan_soon();
    harness.run_steps(2);

    // Create Variant in the prefab's menu, by keyboard.
    harness.get_by_label("goblin, Prefab").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    harness.run();
    harness.get_by_label("Create Variant").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let made = dir.join("goblin Variant.bprefab");
    let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&made).expect("the variant is beside its base")).unwrap();
    assert_eq!(file["base"], "goblin.bprefab", "{file}");

    // Opened, it says what it is made from and marks what it changes.
    let editor = harness.state_mut();
    editor.dispatch("prefab.open", &json!({ "path": made }), None).unwrap();
    let root = editor.session.scene().children(None)[0];
    let brighter = json!({ "color": [1, 1, 1], "intensity": 3, "range": 10 });
    editor.dispatch("scene.component.set", &json!({ "id": root, "component": "pointLight", "value": brighter }), None).unwrap();
    harness.run_steps(2);
    let editor = harness.state_mut();
    editor.select_only(Some(root));
    editor.show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    assert!(harness.query_by_label("Variant of goblin").is_some(), "the prefab bar names its base");
    assert!(harness.query_by_label("Changed from the base: Intensity").is_some(), "the card says in words which field is its own");

    harness.get_by_label("Revert Intensity of Point Light").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let shown = harness.state().session.scene().component(root, "pointLight").unwrap();
    assert_eq!(shown["intensity"].as_f64(), Some(1.0), "back to the base's value");
    assert!(harness.query_by_label("Changed from the base: Intensity").is_none(), "the field is not marked once it is the base's again");
    assert!(harness.query_by_label("Revert Intensity of Point Light").is_none());
    harness.check_accessibility();
    harness.state_mut().dispatch("prefab.close", &json!({ "discard": true }), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_material_variants_double_click_or_enter_selects_its_base_and_a_missing_base_is_said() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-material-variant-base-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    // Frames as close as a real display's, so two clicks can be a double click.
    let mut harness = Harness::builder()
        .renderer(lazy_renderer())
        .with_size(egui::vec2(1440.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(64)
        .build_ui_state(|ui, editor: &mut Editor| editor.ui(ui, None), Editor::default());
    harness.run();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None).unwrap();
    std::fs::create_dir_all(dir.join("materials/surfaces")).unwrap();
    std::fs::create_dir_all(dir.join("variants")).unwrap();
    editor.dispatch("asset.create", &json!({ "kind": "material", "folder": "materials/surfaces", "name": "toon" }), None).unwrap();
    let create_variant = |editor: &mut Editor, name: &str, base: &str| {
        editor.dispatch("asset.create", &json!({ "kind": "materialVariant", "folder": "variants", "name": name, "base": base }), None).unwrap();
    };
    create_variant(editor, "wood", "materials/surfaces/toon.bmaterial");
    // A variant of a variant: its own base is the variant, not the graph under both.
    create_variant(editor, "dark wood", "variants/wood.bmaterial");
    let lost = dir.join("variants").join("lost.bmaterial");
    std::fs::write(&lost, r#"{ "format": "bayleaf.materialVariant", "version": 1, "base": "materials/gone.bmaterial", "values": {} }"#).unwrap();
    editor.project.current = dir.join("variants");
    editor.project.rescan_soon();
    harness.run_steps(2);
    let inspected = |harness: &Harness<'static, Editor>| harness.state().inspected_file.as_ref().map(|f| f.path.clone());

    // Enter on a variant with the keyboard: its base is selected, has the keyboard and shows in the Inspector.
    harness.get_by_label("dark wood, Material").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let wood = dir.join("variants").join("wood.bmaterial");
    assert_eq!(harness.state().project.selected.as_deref(), Some(wood.as_path()), "{}", harness.state().status);
    assert_eq!(inspected(&harness).as_deref(), Some(wood.as_path()));
    assert!(harness.get_by_label("wood, Material").is_focused(), "the keyboard moves to the base");
    assert!(harness.state().status.contains("the base of dark wood"), "said: {}", harness.state().status);

    // A double-click on that one, a variant too: its base, in another folder, which opens.
    harness.run_steps(40);
    let graphs = harness.state().session.graphs().len();
    harness.get_by_label("wood, Material").click();
    harness.step();
    harness.get_by_label("wood, Material").click();
    harness.run();
    let toon = dir.join("materials").join("surfaces").join("toon.bmaterial");
    assert_eq!(harness.state().project.selected.as_deref(), Some(toon.as_path()), "{}", harness.state().status);
    assert_eq!(harness.state().project.current, toon.parent().unwrap(), "the base's folder opens");
    assert_eq!(inspected(&harness).as_deref(), Some(toon.as_path()), "the Inspector shows the base");
    assert!(harness.query_by_label("Open Base").is_none(), "the base is a graph, not a variant");
    assert!(harness.get_by_label("toon, Material").is_focused());
    assert_eq!(harness.state().session.graphs().len(), graphs, "selected, not opened");

    // A base that is missing is said, and the variant stays selected (it does not compile, and says so).
    harness.state_mut().project.current = dir.join("variants");
    harness.run_steps(40);
    harness.get_by_label_contains("lost, Material").click();
    harness.step();
    harness.get_by_label_contains("lost, Material").click();
    harness.run();
    assert!(harness.state().status.contains("is missing"), "said: {}", harness.state().status);
    assert_eq!(harness.state().project.selected.as_deref(), Some(lost.as_path()));
    assert_eq!(inspected(&harness).as_deref(), Some(lost.as_path()));
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_panels_add_menu_adds_a_language_menu() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-language-menu-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" }), None);
    let file = dir.join("menu.bui");
    harness.state_mut().open_interface(&file);
    harness.run_steps(2);
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("Language Menu").click();
    harness.run_steps(2);
    let layout = bayleaf_interface::Layout::load(&file).unwrap();
    let menu = layout.root.children.last().expect("an element was added");
    assert_eq!((menu.kind, menu.bind.as_str()), (bayleaf_interface::Kind::Column, bayleaf_interface::LANGUAGE_MENU), "{}", harness.state().status);
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// The sound groups in Project Settings > Sound, read by their group's name.
fn sound_groups(harness: &mut Harness<'static, Editor>) -> serde_json::Value {
    harness.state_mut().dispatch("sound.groups", &json!({}), None).unwrap()["groups"].clone()
}

#[test]
fn sound_groups_are_muted_turned_down_added_and_removed_in_project_settings_through_the_command() {
    use egui::accesskit::Role;
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-sound-groups-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Sound").click();
    harness.run_steps(2);
    for group in ["Master", "Music", "Effects", "Voices"] {
        assert!(harness.query_by_label(&format!("Volume of {group}")).is_some(), "{group} has a card whose controls name it");
    }
    harness.get_by_label("Muted of Music").click();
    harness.run();
    assert_eq!(sound_groups(&mut harness)[1]["muted"], true, "the click went through project.settings.set into the file");

    // A slider moves by the keyboard.
    harness.get_by_role_and_label(Role::Slider, "Volume of Effects").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    let volume = sound_groups(&mut harness)[2]["volume"].as_f64().unwrap();
    assert!(volume < 1.0, "{volume}");

    // The buttons below the cards, by the keyboard: they may be scrolled out of view.
    harness.get_by_label("Add Group").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(sound_groups(&mut harness).as_array().unwrap().len(), 5);
    // Its card, folded at first, unfolds from the keyboard.
    harness.get_by_label("Group 1").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.query_by_label("Remove Group of Group 1").is_some(), "the new group has a card");
    harness.get_by_label("Remove Group of Group 1").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert_eq!(sound_groups(&mut harness).as_array().unwrap().len(), 4);
    assert!(harness.query_by_label("Remove Group of Master").is_none(), "Master cannot be removed");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_audio_source_and_a_sound_area_pick_their_group_from_the_projects_groups() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::By;
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-sound-group-picker-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("sound.group.add", &json!({ "name": "Rain" }), None).unwrap();
    for component in ["audioSource", "soundArea"] {
        let id = harness.state_mut().dispatch("scene.object.create", &json!({ "name": component }), None).unwrap()["id"].clone();
        harness.state_mut().dispatch("scene.component.add", &json!({ "id": id, "component": component }), None).unwrap();
        if component == "audioSource" {
            // A source with a clip: its card keeps the clip as it changes other fields.
            let source = json!({ "clip": "hum.wav", "volume": 1, "looping": false, "playOnStart": false, "spatial": false, "range": 30 });
            harness.state_mut().dispatch("scene.component.set", &json!({ "id": id, "component": component, "value": source }), None).unwrap();
        }
        let id = bayleaf_core::StableId::parse_hex(id.as_str().unwrap()).unwrap();
        harness.state_mut().select_only(Some(id));
        harness.run_steps(2);
        let picker = By::new().predicate(|n| n.role() == Role::ComboBox && n.label().as_deref() == Some("Group"));
        assert_eq!(harness.query_all(picker).count(), 1, "{component}'s group is picked, not typed");
        harness.query_all(By::new().predicate(|n| n.role() == Role::ComboBox && n.label().as_deref() == Some("Group"))).next().unwrap().click();
        harness.run();
        harness.get_by_label("Rain").click();
        harness.run_steps(2);
        let group = harness.state().session.scene().component(id, component).unwrap()["group"].clone();
        assert_eq!(group, "Rain", "{component}: the choice went through scene.component.set ({})", harness.state().status);
        harness.check_accessibility();
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_audio_source_without_a_clip_still_changes_its_other_fields_in_the_inspector() {
    let mut harness = harness();
    let id = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Speaker" }), None).unwrap()["id"].clone();
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": id, "component": "audioSource" }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(id.as_str().unwrap()).unwrap();
    assert_eq!(harness.state().session.scene().component(id, "audioSource").unwrap()["clip"], "", "a new source has no clip");
    harness.state_mut().select_only(Some(id));
    harness.run_steps(2);
    harness.get_by_label("Looping").click();
    harness.run_steps(2);
    let source = harness.state().session.scene().component(id, "audioSource").unwrap();
    assert_eq!(source["looping"], true, "the change went through ({})", harness.state().status);
    assert_eq!(source["clip"], "", "the empty clip is kept");
    harness.check_accessibility();
}

/// A playing session with a screen interface, drawn over a plain area as the Game view draws it.
struct TouchGame {
    session: bayleaf_engine::Session,
    cache: crate::game_interface::GameInterfaces,
}

fn touch(harness: &mut Harness<'static, TouchGame>, finger: u64, phase: egui::TouchPhase, pos: egui::Pos2) {
    harness.input_mut().events.push(egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(finger), phase, pos, force: None });
    harness.run_steps(2);
}

#[test]
fn on_screen_controls_show_on_touch_answer_fingers_and_keys_and_leave_other_fingers_to_the_game() {
    let registry = bayleaf_engine::CommandRegistry::with_builtins();
    let mut session = bayleaf_engine::Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-touch-controls-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({ "path": dir })).unwrap();
    let layout = json!({ "format": "bayleaf.interface", "version": 4, "root": {
        "kind": "panel", "style": { "width": "100%", "height": "100%", "direction": "row", "justify": "spaceBetween", "alignItems": "end", "padding": "24px" },
        "children": [
            { "kind": "stick", "name": "Move" },
            { "kind": "screenButton", "name": "Jump", "text": "Jump", "shown": "always" }
        ]
    }});
    std::fs::write(dir.join("pad.bui"), layout.to_string()).unwrap();
    let components = json!({ "interface": { "layout": "pad.bui", "visible": true, "order": 0 } });
    registry.execute(&mut session, "scene.object.create", &json!({ "name": "Pad", "components": components })).unwrap();
    registry.execute(&mut session, "play.start", &serde_json::Value::Null).unwrap();
    let mut harness = Harness::builder().renderer(lazy_renderer()).with_size(egui::vec2(800.0, 600.0)).build_ui_state(
        |ui, game: &mut TouchGame| {
            let area = ui.max_rect();
            crate::game_interface::feed_touches(ui, area, &mut game.session, &mut game.cache);
            crate::game_interface::show(ui, area, &mut game.session, &mut game.cache, true);
        },
        TouchGame { session, cache: crate::game_interface::GameInterfaces::default() },
    );
    harness.run_steps(2);
    let control = |harness: &Harness<'static, TouchGame>, name: &str| harness.state().session.screen_controls().get(name).copied();
    assert!(harness.query_by_label("Move").is_none(), "a stick shown on touch devices waits for a finger");
    assert!(harness.query_by_label("Jump").is_some(), "a button shown always shows");

    // A finger on the game, away from the controls, is the game's: it shows the touch controls.
    let open = egui::pos2(400.0, 100.0);
    touch(&mut harness, 1, egui::TouchPhase::Start, open);
    assert!(harness.state().session.touches_down().contains_key(&1));
    touch(&mut harness, 1, egui::TouchPhase::End, open);
    assert!(harness.state().session.touches_down().is_empty());
    let stick = harness.get_by_label("Move").rect();

    // A finger that starts on the stick leans it, and the game does not get it.
    touch(&mut harness, 7, egui::TouchPhase::Start, stick.center());
    touch(&mut harness, 7, egui::TouchPhase::Move, egui::pos2(stick.right(), stick.center().y));
    let leaning = control(&harness, "Move").unwrap();
    assert!(leaning.value[0] > 0.9 && leaning.value[1].abs() < 0.01 && leaning.pressed, "{leaning:?}");
    assert!(!harness.state().session.touches_down().contains_key(&7), "the stick's finger is not the game's");
    touch(&mut harness, 7, egui::TouchPhase::Move, egui::pos2(stick.center().x, stick.top()));
    assert!(control(&harness, "Move").unwrap().value[1] > 0.9, "dragged up leans up");
    touch(&mut harness, 7, egui::TouchPhase::End, egui::pos2(stick.center().x, stick.top()));
    assert_eq!(control(&harness, "Move").map(|c| (c.value, c.pressed)), Some(([0.0, 0.0], false)), "let go, it springs back");

    // By keyboard: the arrow keys lean the stick that has the focus, Space holds the button.
    harness.get_by_label("Move").focus();
    harness.run();
    harness.key_down(egui::Key::ArrowLeft);
    harness.run_steps(2);
    assert_eq!(control(&harness, "Move").unwrap().value, [-1.0, 0.0]);
    harness.key_up(egui::Key::ArrowLeft);
    harness.get_by_label("Jump").focus();
    harness.run();
    harness.key_down(egui::Key::Space);
    harness.run_steps(2);
    assert!(control(&harness, "Jump").unwrap().pressed);
    assert_eq!(
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Jump")).toggled(),
        Some(egui::accesskit::Toggled::True),
        "held reads in the tree"
    );
    harness.key_up(egui::Key::Space);
    harness.run_steps(2);
    assert!(!control(&harness, "Jump").unwrap().pressed);
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_panel_adds_on_screen_controls_and_says_when_they_show() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-touch-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "pad" }), None);
    let file = dir.join("pad.bui");
    harness.state_mut().open_interface(&file);
    harness.run_steps(2);
    let read = || bayleaf_interface::Layout::load(&file).unwrap();
    harness.get_by_label("Button: Start").click();
    harness.run_steps(2);
    harness.get_by_label("Add").click();
    harness.run();
    harness.get_by_label("On-Screen Button").click();
    harness.run_steps(2);
    assert_eq!(read().root.children[2].kind, bayleaf_interface::Kind::ScreenButton);
    assert_eq!(read().version, bayleaf_interface::VERSION, "a layout holding one is written as the version that has them");
    // Shown on touch devices until told otherwise.
    harness.get_by_label("Shown").click();
    harness.run();
    harness.get_by_label("Always").click();
    harness.run_steps(2);
    assert_eq!(read().root.children[2].shown, bayleaf_interface::Shown::Always);
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_interface_panel_lays_children_in_a_grid_and_puts_an_element_over_its_parent() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-interface-arrange-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "interface", "folder": "", "name": "bag" }), None);
    let file = dir.join("bag.bui");
    harness.state_mut().open_interface(&file);
    harness.run_steps(2);
    let read = || bayleaf_interface::Layout::load(&file).unwrap();
    // The root is picked: its children go in a grid.
    harness.get_by_label("Children").click();
    harness.run();
    harness.get_by_label("In a Grid").click();
    harness.run_steps(2);
    assert_eq!(read().root.style.get("columns").map(String::as_str), Some("4"), "{}", harness.state().status);
    assert_eq!(read().version, bayleaf_interface::VERSION, "a grid is written as the version that has them");
    assert!(harness.query_by_label("Columns").is_some(), "a grid says how many columns");
    // The Start button lies over the root instead, anchored at the bottom right.
    harness.get_by_label("Button: Start").click();
    harness.run_steps(2);
    harness.get_by_label("Position").click();
    harness.run();
    harness.get_by_label("Over the Parent").click();
    harness.run_steps(2);
    assert_eq!(read().root.children[1].style.get("position").map(String::as_str), Some("overlay"), "{}", harness.state().status);
    harness.get_by_label("Anchor").click();
    harness.run();
    harness.get_by_label("Bottom Right").click();
    harness.run_steps(2);
    assert_eq!(read().root.children[1].style.get("anchor").map(String::as_str), Some("bottomRight"));
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_game_text_panel_picks_the_games_font_and_a_languages_own_through_the_command() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::By;
    let mut harness = harness();
    let (dir, _) = game_text(&mut harness, "game-fonts", &["pl"], &[("menu.start", "en", "Start")]);
    // Only the files' names matter to the choice.
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::write(dir.join("fonts/Body.ttf"), b"not read here").unwrap();
    std::fs::write(dir.join("fonts/Polish.otf"), b"not read here").unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let picker = |label: &'static str| By::new().predicate(move |n| n.role() == Role::ComboBox && n.label().as_deref() == Some(label));
    harness.query_all(picker("Game Font")).next().expect("the game's font is picked from the project's fonts").click();
    harness.run();
    harness.get_by_label("fonts/Body.ttf").click();
    harness.run_steps(2);
    harness.query_all(picker("Polski (pl)")).next().expect("a language's own font").click();
    harness.run();
    harness.get_by_label("fonts/Polish.otf").click();
    harness.run_steps(2);
    let text = bayleaf_engine::project_cmds::settings_of(&harness.state().session).text;
    assert_eq!(text.font, "fonts/Body.ttf", "{}", harness.state().status);
    assert_eq!(text.fonts.get("pl").map(String::as_str), Some("fonts/Polish.otf"));
    assert_eq!(text.font_for("en"), Some("fonts/Body.ttf"), "English draws in the game's font");
    harness.check_accessibility();
    // A language that goes takes its font with it.
    harness.state_mut().dispatch("text.language.remove", &json!({ "language": "pl" }), None).unwrap();
    assert!(bayleaf_engine::project_cmds::settings_of(&harness.state().session).text.fonts.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

/// The Game Text panel's pictures and sounds per language: a picture is added and given a Polish
/// stand-in by choosing among the project's pictures, a stand-in that is not there says so in
/// words, and Remove takes the stand-ins away.
#[test]
fn the_game_text_panel_gives_a_picture_a_stand_in_per_language() {
    let mut harness = harness();
    let (dir, _) = game_text(&mut harness, "game-text-files", &["pl"], &[("menu.start", "en", "Start")]);
    let png = |width| bayleaf_render::assets::encode_png(width, 1, &vec![90; width as usize * 4]).unwrap();
    std::fs::write(dir.join("sign.png"), png(2)).unwrap();
    std::fs::write(dir.join("sign-pl.png"), png(1)).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    let files = |harness: &Harness<'static, Editor>| bayleaf_engine::project_cmds::settings_of(&harness.state().session).text.files;

    harness.get_by_label("Add File: a picture or sound of the project").click();
    harness.run_steps(2);
    harness.get_by_label("Search the project").type_text("sign.png");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(files(&harness).contains_key("sign.png"), "{}", harness.state().status);

    harness.get_by_label("sign.png in pl").click();
    harness.run_steps(2);
    harness.get_by_label("Search the project").type_text("sign-pl");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert_eq!(files(&harness)["sign.png"].get("pl").map(String::as_str), Some("sign-pl.png"), "{}", harness.state().status);

    harness.state_mut().dispatch("text.file.set", &json!({ "file": "sign.png", "language": "en", "standIn": "gone.png" }), None);
    harness.run_steps(2);
    assert!(harness.query_by_label("sign.png in en, not there").is_some(), "a stand-in that is not there says so");
    harness.check_accessibility();

    harness.get_by_label("Remove the stand-ins of sign.png").click();
    harness.run_steps(3);
    assert!(files(&harness).is_empty(), "{}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

/// A tree value turns into a list from its type button; its start gets items, Place Node puts a
/// list node naming it, and while playing the panel and the Inspector show its items.
#[test]
fn a_tree_value_becomes_a_list_with_its_own_nodes_and_shows_its_items_while_playing() {
    let base = std::env::temp_dir().join(format!("bayleaf-ui-tree-lists-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).unwrap();
    let mut harness = graph_harness("behaviour");
    harness.get_by_label("Add Value").click();
    harness.run();
    harness.get_by_label("Text").click();
    harness.run();
    assert_eq!(graph(&harness).variables.first().map(|v| (v.name.as_str(), v.ty)), Some(("text", bayleaf_engine::graph::VariableType::Text)));
    harness.get_by_label("Type of text: Text").click();
    harness.run();
    // The type menu's List (the graph's palette names a node List too), drawn last as a popup.
    harness.query_all_by_label("List").last().unwrap().click();
    harness.run_steps(2);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(graph(&harness).variables[0].shape, bayleaf_engine::graph::Shape::List, "the type button makes it a list");
    harness.get_by_label("Add an item to text").click();
    harness.run();
    assert_eq!(graph(&harness).variables[0].start, json!([""]), "the start takes an item");
    harness.get_by_label("Place a node for text").click();
    harness.run();
    harness.get_by_label("Add to List").click();
    harness.run();
    let add = graph(&harness).nodes.iter().find(|n| n.kind == "listAdd").cloned();
    assert_eq!(
        add.map(|n| (n.values["name"].clone(), n.values["item"].clone())),
        Some((json!("text"), json!(["list:text"]))),
        "Place Node puts a list node of it"
    );
    harness.check_accessibility();

    // Under the Root, the starting Selector and a long Wait, so the tree runs and keeps its values.
    let find = |kind: &str| graph(&harness).nodes.iter().find(|n| n.kind == kind).map(|n| n.id).unwrap();
    let (root, selector) = (find("root"), find("selector"));
    let editor = harness.state_mut();
    editor.dispatch("graph.link.add", &json!({ "from": { "node": root, "pin": "child" }, "to": { "node": selector, "pin": "parent" } }), None);
    let wait = editor.dispatch("graph.node.add", &json!({ "kind": "wait", "position": [260, 200] }), None).unwrap()["node"].clone();
    editor.dispatch("graph.node.set", &json!({ "node": wait, "name": "seconds", "value": 100.0 }), None);
    editor.dispatch("graph.link.add", &json!({ "from": { "node": selector, "pin": "children" }, "to": { "node": wait, "pin": "parent" } }), None);
    editor.dispatch("graph.variable.set", &json!({ "name": "text", "start": ["door", "gate"] }), None);
    editor.dispatch("graph.save", &json!({ "path": base.join("guard.bbehaviour") }), None);
    editor.dispatch("scene.object.create", &json!({ "name": "Guard", "components": { "behaviourTree": { "tree": "guard.bbehaviour", "rate": 10 } } }), None);
    editor.dispatch("scene.saveAs", &json!({ "path": base.join("guard.bscene") }), None);
    harness.state_mut().dispatch("play.start", &serde_json::Value::Null, None);
    harness.state_mut().dispatch("play.step", &serde_json::Value::Null, None);
    harness.run_steps(1);
    let open = harness.state().session.graph().map_or(0, |g| g.id);
    harness.state_mut().show_panel(crate::Panel::Graph(open));
    harness.run_steps(2);
    assert!(harness.query_all_by_label("door; gate").next().is_some(), "the panel shows the list's items as text, not as numbers");
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    assert!(harness.query_all_by_label("door; gate").next().is_some(), "and so does the Inspector");
    harness.check_accessibility();
    harness.state_mut().dispatch("play.stop", &serde_json::Value::Null, None);
    harness.run();
    std::fs::remove_dir_all(&base).ok();
}

/// A project whose folder `art` holds the folder `dest` and the images a to d, shown in the
/// Project panel in that order.
fn multi_select_project(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-multi-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art/dest")).unwrap();
    for file in ["a", "b", "c", "d"] {
        std::fs::write(dir.join(format!("art/{file}.png")), b"").unwrap();
    }
    harness.state_mut().project.current = dir.join("art");
    harness.state_mut().project.rescan_soon();
    harness.state_mut().show_panel(crate::Panel::Project);
    harness.run_steps(2);
    (harness, dir)
}

/// Which of the images a to d are selected, as the accessibility tree says.
fn selected_images(harness: &Harness<'static, Editor>) -> Vec<&'static str> {
    use egui_kittest::kittest::NodeT;
    ["a", "b", "c", "d"].into_iter().filter(|f| harness.get_by_label(&format!("{f}, Image")).accesskit_node().is_selected() == Some(true)).collect()
}

#[test]
fn shift_click_selects_a_range_as_shown_and_ctrl_click_adds_or_takes_out_in_both_views() {
    let (mut harness, dir) = multi_select_project("clicks");
    for list in [false, true] {
        if list {
            harness.get_by_label("List").click();
            harness.run();
        }
        harness.get_by_label("a, Image").click();
        harness.run();
        assert_eq!(selected_images(&harness), ["a"]);
        harness.get_by_label("c, Image").click_modifiers(egui::Modifiers::SHIFT);
        harness.run();
        assert_eq!(selected_images(&harness), ["a", "b", "c"], "Shift selects from the anchor to it, in the order shown");
        assert!(harness.query_all_by_label("3 items selected").next().is_some(), "the panel says how many");
        assert!(harness.query_by_label_contains("Image: 3").is_some(), "the Inspector sums them up instead of one file's card");
        harness.get_by_label("b, Image").click_modifiers(egui::Modifiers::COMMAND);
        harness.run();
        assert_eq!(selected_images(&harness), ["a", "c"], "Ctrl takes a selected one out");
        harness.get_by_label("d, Image").click_modifiers(egui::Modifiers::COMMAND);
        harness.run();
        assert_eq!(selected_images(&harness), ["a", "c", "d"], "and adds one that is not");
        harness.get_by_label("b, Image").click();
        harness.run();
        assert_eq!(selected_images(&harness), ["b"], "a plain click selects only it");
    }
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_font_file_is_a_font_in_the_project_panel_and_its_import_settings_change_by_keyboard() {
    let (mut harness, dir) = project_harness("font-file");
    let file = dir.join("Title.ttf");
    std::fs::write(&file, b"not a real font").unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    harness.get_by_label("Title, Font").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Bake Atlas Now").is_some(), "the Inspector offers to bake its atlas");
    // Cyrillic letters baked ahead, chosen by keyboard.
    harness.get_by_label("Cyrillic").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(3);
    let settings = bayleaf_render::assets::import::ImportSettings::read_for(&file).unwrap().and_then(|s| s.font).unwrap_or_default();
    assert!(settings.ranges.contains(&bayleaf_render::assets::font::CharRange::Cyrillic), "{}", harness.state().status);
    assert!(settings.ranges.contains(&bayleaf_render::assets::font::CharRange::Latin), "the others stay");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_drag_on_the_space_between_the_files_draws_a_rectangle_that_selects_what_it_touches() {
    let (mut harness, dir) = multi_select_project("band");
    let space = harness.get_by_label("Folder contents").rect();
    let from = space.max - egui::vec2(8.0, 8.0);
    let to = harness.get_by_label("b, Image").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::Crosshair, "the pointer says a rectangle is drawn");
    let area = egui::Rect::from_two_pos(from, to);
    let touched: Vec<&str> = ["a", "b", "c", "d"].into_iter().filter(|f| harness.get_by_label(&format!("{f}, Image")).rect().intersects(area)).collect();
    assert!(touched.contains(&"b") && !touched.contains(&"a"));
    assert_eq!(selected_images(&harness), touched, "what the rectangle touches is selected as it grows");
    harness.drop_at(to);
    harness.run();
    assert_eq!(selected_images(&harness), touched, "and stays selected when the button is let go");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dragging_one_of_several_selected_files_onto_a_folder_moves_them_all_in_one_command() {
    let (mut harness, dir) = multi_select_project("drag");
    harness.get_by_label("a, Image").click();
    harness.run();
    harness.get_by_label("b, Image").click_modifiers(egui::Modifiers::COMMAND);
    harness.run();
    let from = harness.get_by_label("b, Image").rect().center();
    let empty = harness.get_by_label("Folder contents").rect().max - egui::vec2(8.0, 8.0);
    let to = harness.get_by_label("dest, Folder").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=4 {
        harness.hover_at(from + (empty - from) * (step as f32 / 4.0));
        harness.run();
    }
    assert!(harness.query_by_label("2 items").is_some(), "the badge by the pointer says how many are dragged");
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::Grabbing, "over no target the pointer grabs");
    for step in 1..=4 {
        harness.hover_at(empty + (to - empty) * (step as f32 / 4.0));
        harness.run();
    }
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::Move, "over a folder that takes them it says Move");
    harness.check_accessibility();
    harness.drop_at(to);
    harness.run_steps(3);
    for file in ["a", "b"] {
        assert!(dir.join(format!("art/dest/{file}.png")).is_file() && !dir.join(format!("art/{file}.png")).exists(), "{file} moved");
    }
    assert!(dir.join("art/c.png").is_file(), "the one not selected stayed");
    assert_eq!(harness.state().status, "Moved 2 items to dest", "one move for both");
    assert!(harness.query_by_label("2 items").is_none(), "the badge is gone after the drop");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dragging_several_files_onto_a_field_that_takes_one_is_refused_with_a_reason() {
    let (mut harness, dir) = multi_select_project("refused");
    harness.get_by_label("a, Image").click();
    harness.run();
    harness.get_by_label("b, Image").click_modifiers(egui::Modifiers::COMMAND);
    harness.run();
    let from = harness.get_by_label("b, Image").rect().center();
    let to = harness.get_by_label("a, Image").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run();
    for step in 1..=4 {
        harness.hover_at(from + (to - from) * (step as f32 / 4.0));
        harness.run();
    }
    // Over the files' own folder in the tree: they are already in it.
    // The row in the folder tree, below the path at the top that also names it.
    let art = harness.query_all_by_label("art").map(|n| n.rect().center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    for step in 1..=4 {
        harness.hover_at(to + (art - to) * (step as f32 / 4.0));
        harness.run();
    }
    assert_eq!(harness.output().platform_output.cursor_icon, egui::CursorIcon::NotAllowed, "a folder that does not take them says so");
    assert_eq!(harness.state().status, "Already in this folder", "and the status bar why");
    harness.drop_at(art);
    harness.run_steps(2);
    assert!(dir.join("art/a.png").is_file() && dir.join("art/b.png").is_file(), "nothing moved");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_keyboard_moves_between_files_extends_with_shift_toggles_with_space_and_selects_all() {
    let (mut harness, dir) = multi_select_project("keys");
    harness.get_by_label("a, Image").click();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("b, Image").is_focused(), "an arrow moves the keyboard to the next file");
    assert_eq!(selected_images(&harness), ["a"], "and leaves the selection");
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    harness.run();
    assert!(harness.get_by_label("c, Image").is_focused());
    assert_eq!(selected_images(&harness), ["a", "b", "c"], "Shift and an arrow select from the anchor");
    harness.key_press(egui::Key::Space);
    harness.run();
    assert_eq!(selected_images(&harness), ["a", "b"], "Space takes the one with the keyboard out");
    assert!(harness.query_all_by_label("2 items selected").next().is_some(), "the count is read out as it changes");
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    assert!(harness.get_by_label("a, Image").is_focused(), "the arrows go back too");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    assert_eq!(selected_images(&harness), ["a", "b", "c", "d"], "Ctrl+A selects every file shown");
    assert!(harness.query_all_by_label("5 items selected").next().is_some(), "the folder too");
    harness.check_accessibility();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(selected_images(&harness).is_empty() && harness.state().project.selected.is_none(), "Escape selects none");
    assert!(harness.get_by_label("a, Image").is_focused(), "and leaves the keyboard where it was");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn delete_and_duplicate_act_on_every_file_selected_and_say_how_many() {
    use egui_kittest::kittest::NodeT;
    let (mut harness, dir) = multi_select_project("menu");
    harness.state_mut().project.delete_permanently = true;
    harness.get_by_label("a, Image").click();
    harness.run();
    harness.get_by_label("b, Image").click_modifiers(egui::Modifiers::SHIFT);
    harness.run();
    harness.get_by_label("b, Image").click_secondary();
    harness.run();
    let rename = harness.query_all_by_label_contains("Rename").next().unwrap();
    assert!(rename.accesskit_node().is_disabled(), "what works on one item is off while two are selected");
    harness.query_all_by_label_contains("Duplicate 2 Items").next().unwrap().click();
    harness.run_steps(3);
    assert!(dir.join("art/a 2.png").is_file() && dir.join("art/b 2.png").is_file(), "both copied in one go");
    assert_eq!(harness.state().status, "Made 2 copies");
    assert_eq!(harness.state().project.selection_count(), 2, "the copies are selected");

    harness.get_by_label("a 2, Image").click_secondary();
    harness.run();
    harness.get_by_label("Delete 2 Items…").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Move 2 items to the Recycle Bin?").is_some(), "the question says how many");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(!dir.join("art/a 2.png").exists() && !dir.join("art/b 2.png").exists() && dir.join("art/a.png").is_file());
    assert_eq!(harness.state().status, "Moved 2 items to the Recycle Bin.");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn light_bakes_in_the_background_with_its_progress_in_the_status_bar_and_cancel_stops_it() {
    use egui_kittest::kittest::NodeT;
    let (mut harness, dir) = project_harness("bake-cancel");
    // A large area of many points, each looking many ways at a cube: long enough to cancel.
    let area = json!({"size": [60, 16, 60], "spacing": 0.25, "bounces": 4, "rays": 1024, "baked": ""});
    let made = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Area", "components": { "bakedLightArea": area } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness
        .state_mut()
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Box", "components": { "mesh": { "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 } } }),
            None,
        )
        .unwrap();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("yard.bscene") }), None).unwrap();
    harness.state_mut().dispatch("light.bake", &json!({ "id": id }), None);
    harness.step();
    harness.step();
    // The editor goes on while it bakes: the status bar shows how far it is, with Cancel.
    assert!(harness.state().bakes.running.is_some(), "the bake runs in the background: {}", harness.state().status);
    assert!(harness.query_all_by_label_contains("Baking light:").next().is_some(), "its progress shows");
    harness.check_accessibility();
    let cancel = harness.get_by_role_and_label(egui::accesskit::Role::Button, "Cancel Bake");
    assert!(!cancel.accesskit_node().is_disabled());
    cancel.click();
    harness.step();
    wait_for_bake(&mut harness);
    harness.step();
    let status = harness.state().status.clone();
    assert!(status.starts_with("Bake cancelled"), "the status bar says it was cancelled: {status}");
    let said = harness.query_all_by_label_contains("Bake cancelled").next().unwrap();
    assert!(said.accesskit_node().live() != egui::accesskit::Live::Off, "and it is read out");
    let baked = harness.state().session.scene().get::<bayleaf_engine::scene::components::BakedLightArea>(id).unwrap().baked.clone();
    assert!(baked.is_empty(), "the area stopped halfway names no file: {baked:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hide_covered_shapes_is_on_unless_turned_off_in_graphics_and_the_views_follow_it() {
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-hide-covered-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Graphics").click();
    harness.run();
    let switch = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Hide Covered Shapes");
    assert_eq!(switch.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "on in a new project");
    harness.check_accessibility();
    switch.click();
    harness.run();
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["graphics"]["hideCovered"], false, "turning it off went through project.settings.set into the file");
    assert!(!crate::project_settings::current(harness.state_mut()).graphics.hide_covered, "the views draw everything at once");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn scene_reflections_are_on_unless_turned_off_in_graphics_and_the_views_follow_them() {
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-settings-scene-reflections-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Graphics").click();
    harness.run();
    let switch = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Scene Reflections");
    assert_eq!(switch.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "on in a new project");
    harness.check_accessibility();
    // By keyboard: the switch is further down the page than the window shows.
    switch.focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    let settings = harness.state_mut().dispatch("project.settings", &json!({}), None).unwrap();
    assert_eq!(settings["settings"]["graphics"]["sceneReflections"], false, "turning them off went through project.settings.set into the file");
    assert!(!crate::project_settings::current(harness.state_mut()).graphics.scene_reflections, "the views reflect only the sky outside volumes");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_accent_colour_of_ones_own_is_chosen_by_keyboard_and_every_theme_draws_with_it() {
    use crate::personalization::{AccentHue, ThemeChoice, ThemeId};
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    open_preferences(&mut harness);
    let selection = |harness: &Harness<'static, Editor>| harness.ctx.style_of(harness.ctx.theme()).visuals.selection.bg_fill;
    let own = selection(&harness);
    assert_eq!(harness.get_by_role_and_label(Role::RadioButton, "Theme's own").accesskit_node().toggled(), Some(Toggled::True), "the theme's own at first");
    harness.get_by_role_and_label(Role::RadioButton, "Violet").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(harness.state().personalization.accent, Some(AccentHue::Violet));
    assert_eq!(harness.get_by_role_and_label(Role::RadioButton, "Violet").accesskit_node().toggled(), Some(Toggled::True), "the swatch reads as chosen");
    let accent = crate::theme::tokens_for(&harness.ctx).accent;
    assert_ne!(accent, own, "the accent changed");
    assert_eq!(selection(&harness), accent, "egui's own selections follow");
    // Another theme makes the same hue fit its own contrast rules.
    harness.state_mut().personalization.theme = ThemeChoice::Always(ThemeId::Snow);
    harness.run_steps(2);
    let snow = crate::theme::tokens_for(&harness.ctx);
    assert_eq!(snow.accent, ThemeId::Snow.tokens_with(Some(AccentHue::Violet)).accent);
    assert_ne!(snow.accent, ThemeId::Snow.tokens().accent);
    // Kept with the editor's settings; the theme's own swatch takes it back.
    let mut again = Editor::default();
    again.restore_personalization(&harness.state().personalization_text());
    assert_eq!(again.personalization.accent, Some(AccentHue::Violet));
    harness.get_by_role_and_label(Role::RadioButton, "Theme's own").click();
    harness.run_steps(2);
    assert_eq!(harness.state().personalization.accent, None);
    assert_eq!(crate::theme::tokens_for(&harness.ctx).accent, ThemeId::Snow.tokens().accent);
}

#[test]
fn a_tile_layer_gets_a_draw_depth_of_its_own_by_keyboard_and_gives_it_back() {
    use bayleaf_engine::scene::components::{TileDepth, TileMap};
    use egui_kittest::kittest::NodeT as _;
    let (mut harness, dir) = project_harness("tile-depth");
    bayleaf_render::Image { width: 16, height: 16, pixels: vec![90; 16 * 16 * 4] }.write_png(&dir.join("rock.png")).unwrap();
    let editor = harness.state_mut();
    editor.dispatch("tileset.create", &json!({ "image": "rock.png", "tileSize": [8, 8] }), None).unwrap();
    let map = json!({ "tileSet": "rock.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 2, "order": 4 });
    editor.dispatch("scene.object.create", &json!({ "name": "Ground", "components": { "tileMap": map } }), None);
    editor.project.rescan_soon();
    harness.run_steps(2);
    let id = harness.state().selected.unwrap();
    let depth = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<TileMap>(id).unwrap().tile_layers[0].depth;
    assert!(harness.query_by_label("Draw Layer").is_none(), "the map's depth at first, with no fields of its own");
    harness.get_by_label("Own Draw Depth").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(depth(&harness), Some(TileDepth { layer: 2, order: 4 }), "it starts from the map's");
    assert_eq!(harness.get_by_label("Own Draw Depth").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    harness.get_by_label("Draw Layer").focus();
    harness.run();
    harness.key_press(egui::Key::ArrowUp);
    harness.run_steps(2);
    assert_eq!(depth(&harness), Some(TileDepth { layer: 3, order: 4 }), "the arrow key steps it by one");
    harness.get_by_label("Own Draw Depth").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(depth(&harness), None, "the map's depth again");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_cut_sprites_border_line_is_dragged_with_the_bounds_tool_as_one_undo_step() {
    use bayleaf_engine::scene::components::Sprite;
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    // 4 by 2 units, its left border 50 pixels in at 100 pixels a unit: the line at x = -1.5.
    let slices = json!({ "left": 50, "right": 50, "top": 0, "bottom": 0, "pixelsPerUnit": 100, "tile": false });
    let sprite = json!({ "color": [1, 1, 1, 1], "size": [4, 2], "slices": slices });
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Frame", "components": { "sprite": sprite } }), None).unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(Some(id));
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 3.0);
    harness.run_steps(2);
    harness.get_by_label("Bounds Tool").click();
    harness.run_steps(2);
    let view = harness.get_by_label("Scene view").rect();
    let on_screen = |harness: &Harness<'static, Editor>, x: f64, y: f64| {
        let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
        let clip = camera.view_proj() * camera.relative_point(bayleaf_core::math::DVec3::new(x, y, 0.0)).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let (from, to) = (on_screen(&harness, -1.5, 0.3), on_screen(&harness, -1.0, 0.3));
    harness.hover_at(from);
    harness.run();
    harness.drag_at(from);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(from + (to - from) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
    let shown = |harness: &Harness<'static, Editor>| harness.state().session.scene().get::<Sprite>(id).unwrap().clone();
    let after = shown(&harness);
    assert!(after.slices.left > 90.0 && after.slices.left < 110.0, "the left border followed the pointer: {:?}", after.slices);
    assert_eq!((after.slices.right, after.size), (50.0, [4.0, 2.0]), "the other border and the sprite's size stay");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(shown(&harness).slices.left, 50.0, "the drag is one undo step");
}

#[test]
fn a_variants_changed_field_is_marked_in_its_own_row_and_applied_to_the_base_by_keyboard() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-variant-row-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None).unwrap();
    let light = json!({ "color": [1, 1, 1], "intensity": 1, "range": 10 });
    let lamp = editor.dispatch("scene.object.create", &json!({ "name": "Lamp", "components": { "pointLight": light } }), None).unwrap()["id"].clone();
    editor.dispatch("scene.prefab.create", &json!({ "id": lamp, "path": "lamp.bprefab" }), None).unwrap();
    editor.dispatch("prefab.variant.create", &json!({ "base": "lamp.bprefab", "path": "lamp Variant.bprefab" }), None).unwrap();
    editor.dispatch("prefab.open", &json!({ "path": dir.join("lamp Variant.bprefab") }), None).unwrap();
    let root = editor.session.scene().children(None)[0];
    let brighter = json!({ "color": [1, 1, 1], "intensity": 3, "range": 10 });
    editor.dispatch("scene.component.set", &json!({ "id": root, "component": "pointLight", "value": brighter }), None).unwrap();
    harness.run_steps(2);
    let editor = harness.state_mut();
    editor.select_only(Some(root));
    editor.show_panel(crate::Panel::Inspector);
    harness.run_steps(2);

    // The row of the changed field says so in words, the others do not.
    assert!(harness.query_by_label("Intensity, changed from the base").is_some(), "the Intensity row is marked");
    assert!(harness.query_by_label("Range, changed from the base").is_none(), "an unchanged field's row is not");
    assert!(
        harness.query_all_by_role_and_label(egui::accesskit::Role::SpinButton, "Intensity, changed from the base").next().is_some(),
        "the field itself is named with its mark"
    );

    // Its own Apply button, reached by keyboard, writes it to the base.
    harness.get_by_label("Apply Intensity to Base of Point Light").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let base: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("lamp.bprefab")).unwrap()).unwrap();
    assert!(base.to_string().contains("\"intensity\":3.0"), "the base's file has the variant's intensity: {base}");
    assert!(harness.query_by_label("Intensity, changed from the base").is_none(), "the same as the base now, the row is no longer marked");
    harness.check_accessibility();
    harness.state_mut().dispatch("prefab.close", &json!({ "discard": true }), None);
    std::fs::remove_dir_all(&dir).ok();
}

fn cutscene_keys_of(harness: &Harness<'static, Editor>, track: &str) -> Vec<serde_json::Value> {
    let doc = harness.state().session.timeline().unwrap();
    let value = serde_json::to_value(&doc.timeline).unwrap();
    let found = |tracks: &serde_json::Value| tracks.as_array().and_then(|t| t.iter().find(|t| t["value"] == track).cloned());
    let in_parts = value["parts"].as_array().and_then(|parts| parts.iter().find_map(|p| found(&p["lights"])));
    let track = in_parts.or_else(|| found(&value["cutscene"]["post"])).unwrap_or_default();
    track["keys"].as_array().cloned().unwrap_or_default()
}

#[test]
fn light_and_post_processing_tracks_are_added_from_the_toolbar_and_keyed_by_keyboard() {
    let (mut harness, dir) = cutscene_scene("light-track");
    let light = json!({ "color": [1, 1, 1], "intensity": 2, "range": 10 });
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "components": { "pointLight": light } }), None).unwrap();
    crate::timeline_view::new_cutscene(harness.state_mut());
    harness.run();
    let lamp = named(&harness, "Lamp");
    harness.state_mut().select_only(Some(lamp));
    harness.run();

    // A light track for the selected Lamp, keyed with the light's own value.
    harness.get_by_label("Add Cutscene Track").click();
    harness.run();
    harness.get_by_label("Light Track for Lamp").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Intensity").click();
    harness.run();
    assert!(harness.state().session.timeline().unwrap().timeline.part(lamp).is_some_and(|p| p.lights.len() == 1), "the Lamp takes part with a light track");
    harness.get_by_label("Lamp Light Intensity, 0 keys").focus();
    harness.run();
    harness.key_press(egui::Key::K);
    harness.run_steps(2);
    let keys = cutscene_keys_of(&harness, "intensity");
    assert_eq!(keys.len(), 1, "K keys the light");
    assert_eq!(keys[0]["value"].as_f64(), Some(2.0), "with the value it has");
    assert!(harness.query_by_label("Eases").is_some(), "the key's settings show how it eases");

    // A post-processing track, keyed with the picture as it is.
    harness.get_by_label("Add Cutscene Track").click();
    harness.run();
    harness.get_by_label("Post-processing Track").click();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Saturation").click();
    harness.run();
    harness.get_by_label("Post-processing Saturation, 0 keys").focus();
    harness.run();
    harness.key_press(egui::Key::K);
    harness.run_steps(2);
    let keys = cutscene_keys_of(&harness, "saturation");
    assert_eq!(keys.len(), 1, "K keys the picture");
    assert_eq!(keys[0]["value"].as_f64(), Some(1.0), "as it is without the track");
    assert_eq!(harness.state().session.scene().post_keys().saturation, Some(1.0), "and the playhead shows it");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_scene_view_looks_through_the_cutscenes_camera_at_the_playhead_when_asked() {
    let (mut harness, dir) = cutscene_scene("cut-camera");
    let far = named(&harness, "Far");
    let place = json!({ "position": [0, 10, 40], "rotation": [0, 0, 0], "scale": [1, 1, 1] });
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": far, "component": "transform", "value": place }), None).unwrap();
    assert!(harness.query_by_label("Cut Camera").is_none(), "without a cutscene open there is nothing to look through");
    crate::timeline_view::new_cutscene(harness.state_mut());
    harness.state_mut().dispatch("cutscene.key.set", &json!({ "track": { "kind": "cuts" }, "time": 0.0, "camera": far }), None).unwrap();
    harness.run();
    let eye = |harness: &Harness<'static, Editor>| {
        let (seen, _) = crate::scene_view::view_camera(&harness.state().scene_view, harness.state(), 1.5);
        seen.origin + seen.position.as_dvec3()
    };
    let far_at = bayleaf_core::math::DVec3::new(0.0, 10.0, 40.0);
    assert!(eye(&harness).distance(far_at) > 1.0, "off, the view keeps its own camera");

    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Cut Camera").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run();
    assert!(harness.state().scene_view.through_cut, "Space turns it on");
    assert_eq!(crate::scene_view::cut_camera(&harness.state().scene_view, harness.state()), Some(far), "it looks through the cut's camera");
    assert!(eye(&harness).distance(far_at) < 1e-3, "from where that camera is");

    harness.state_mut().dispatch("timeline.close", &json!({ "discard": true }), None).unwrap();
    harness.run();
    assert_eq!(crate::scene_view::cut_camera(&harness.state().scene_view, harness.state()), None, "with the cutscene closed the view is its own again");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn skeleton_bodies_in_the_inspector_change_each_joint_s_limits_by_keyboard() {
    let mut harness = harness();
    let editor = harness.state_mut();
    let figure =
        editor.dispatch("scene.object.create", &json!({ "name": "Figure", "components": { "skeletonBodies": { "limp": false } } }), None).unwrap()["id"]
            .clone();
    let joint = |lower: f64, upper: f64| json!({ "kind": "ball", "connected": "Hips Body", "anchor": [0, 0, 0], "axis": [0, 1, 0], "limited": true, "lower": lower, "upper": upper, "motorSpeed": 0, "motorForce": 0 });
    for (name, bone, limit) in [("Spine Body", "Spine", 20.0), ("Neck Body", "Neck", 30.0)] {
        let components = json!({ "boneBody": { "joint": bone }, "joint": joint(-limit, limit) });
        editor.dispatch("scene.object.create", &json!({ "name": name, "parent": figure, "components": components }), None).unwrap();
    }
    let figure = bayleaf_core::StableId::parse_hex(figure.as_str().unwrap()).unwrap();
    editor.select_only(Some(figure));
    harness.run_steps(2);
    let steps = harness.state().session.history().len();
    let upper = |harness: &Harness<'static, Editor>, body: usize| {
        let scene = harness.state().session.scene();
        let child = scene.children(Some(figure))[body];
        scene.get::<bayleaf_engine::scene::components::Joint>(child).unwrap().upper
    };

    // Each joint's own field, named by its joint and the column.
    harness.get_by_label("Spine Upper").focus();
    harness.run();
    for _ in 0..3 {
        harness.key_press(egui::Key::ArrowUp);
        harness.run();
    }
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(upper(&harness, 0) > 20.0, "the spine turns further: {}", upper(&harness, 0));
    assert_eq!(upper(&harness, 1), 30.0, "the neck keeps its own");
    assert_eq!(harness.state().session.history().len(), steps + 1, "the steps of one edit undo together");
    harness.check_accessibility();
}

/// A tree value turns into a map by text from its type button, with no choice of its keys' type;
/// its start gets keys, and Place Node puts a map node naming it.
#[test]
fn a_tree_value_becomes_a_map_by_text_with_its_own_nodes() {
    let mut harness = graph_harness("behaviour");
    harness.get_by_label("Add Value").click();
    harness.run();
    harness.get_by_label("Whole Number").click();
    harness.run();
    harness.get_by_label("Type of wholeNumber: Whole Number").click();
    harness.run();
    harness.query_all_by_label("Map").last().unwrap().click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Keys:").is_none(), "a tree's maps have text keys, so the menu offers no other");
    harness.key_press(egui::Key::Escape);
    harness.run();
    let declared = graph(&harness).variables[0].clone();
    assert_eq!(
        (declared.shape, declared.key),
        (bayleaf_engine::graph::Shape::Map, bayleaf_engine::graph::VariableType::Text),
        "the type button makes it a map by text"
    );
    assert!(harness.query_by_label("Type of wholeNumber: Map from Text to Whole Number").is_some(), "the button says what it holds now");
    harness.get_by_label("Add a key to wholeNumber").click();
    harness.run();
    assert_eq!(graph(&harness).variables[0].start.as_object().map(|m| m.len()), Some(1), "the start takes a key");
    harness.get_by_label("Place a node for wholeNumber").click();
    harness.run();
    harness.get_by_label("Set Map Value").click();
    harness.run();
    let set = graph(&harness).nodes.iter().find(|n| n.kind == "mapSet").cloned();
    assert_eq!(
        set.map(|n| (n.values["name"].clone(), n.values["item"].clone())),
        Some((json!("wholeNumber"), json!(["map:text:whole"]))),
        "Place Node puts a map node of it"
    );
    harness.check_accessibility();
}

/// A project with a material whose Image node (node 4) names art/stone.png, and an image nothing names.
fn usages_project(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-usages-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    std::fs::create_dir_all(dir.join("art")).unwrap();
    for image in ["stone.png", "lonely.png"] {
        std::fs::write(dir.join("art").join(image), include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
    }
    let material = r#"{"format": "bayleaf.graph", "version": 1, "domain": "material", "nodes": [
        {"id": 1, "kind": "output", "position": [400.0, 0.0]},
        {"id": 4, "kind": "texture", "position": [0.0, 0.0], "values": {"image": "art/stone.png"}}], "links": []}"#;
    std::fs::write(dir.join("materials").join("stone.bmaterial"), material).unwrap();
    harness.state_mut().usages.forget();
    harness.state_mut().project.current = dir.join("art");
    harness.state_mut().project.rescan_soon();
    harness.run_steps(2);
    (harness, dir)
}

#[test]
fn the_inspector_says_what_names_a_file_and_opens_its_graph_at_the_node() {
    let (mut harness, dir) = usages_project("inspector");
    harness.get_by_label("stone, Image").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Used by 1 file").is_some(), "the Inspector counts the files naming it");
    let usage = "materials/stone.bmaterial: node 4 (texture) > image";
    harness.get_by_label(usage).focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    let open = harness.state().session.graph().and_then(|g| g.path.clone()).unwrap_or_default();
    assert!(open.ends_with("stone.bmaterial"), "the usage opens the material: {}", open.display());
    let node = harness.query_all_by_label_contains("Image node 4").next().expect("the node is drawn");
    assert!(node.is_focused(), "the node naming the file takes the keyboard, in view");
    harness.check_accessibility();

    // A file nothing names says so.
    harness.state_mut().inspect_file(dir.join("art").join("lonely.png"));
    harness.run_steps(2);
    assert!(harness.query_by_label("No other file names it").is_some());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn find_usages_lists_the_files_naming_a_file_and_opens_the_scene_with_the_object_selected() {
    let (mut harness, dir) = usages_project("find");
    harness.state_mut().project.current = dir.join("materials");
    harness.run_steps(2);
    harness.get_by_label("ground, Material").click_secondary();
    harness.run();
    harness.get_by_label("Find Usages…").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Usages of ground.bmaterial").is_some(), "the window says whose usages it lists");
    harness.check_accessibility();
    harness.get_by_label("scenes/main.bscene: Ground > mesh.material").click();
    harness.run_steps(2);
    let editor = harness.state();
    let selected = editor.selected.and_then(|id| editor.session.scene().name(id).map(str::to_owned));
    assert_eq!(selected.as_deref(), Some("Ground"), "the object naming the material is selected");
    assert!(harness.query_by_label("Usages of ground.bmaterial").is_none(), "and the window closed");

    // Escape closes it as well, choosing nothing.
    harness.state_mut().usages.finding = Some(dir.join("materials").join("ground.bmaterial"));
    harness.run_steps(2);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().usages.finding.is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn moving_a_file_in_the_project_panel_mends_what_names_it_and_says_so() {
    let (mut harness, dir) = usages_project("mend");
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "folder", "folder": "art", "name": "rocks" }), None);
    harness.run_steps(2);
    crate::project::move_files(harness.state_mut(), vec![dir.join("art").join("stone.png")], &dir.join("art").join("rocks"));
    harness.run_steps(2);
    let material = std::fs::read_to_string(dir.join("materials").join("stone.bmaterial")).unwrap();
    assert!(material.contains("\"art/rocks/stone.png\""), "the material names the image where it went: {material}");
    assert!(harness.state().status.contains("1 file naming it was mended."), "the status bar says so: {}", harness.state().status);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unused_files_shows_only_the_files_nothing_names_and_is_reached_by_keyboard() {
    let (mut harness, dir) = usages_project("unused");
    assert!(harness.query_by_label("stone, Image").is_some() && harness.query_by_label("lonely, Image").is_some());
    harness.get_by_label("Unused Files").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert!(harness.query_by_label("lonely, Image").is_some(), "an image nothing names shows");
    assert!(harness.query_by_label("stone, Image").is_none(), "one a material names does not");
    assert!(harness.query_by_label("ground, Material").is_none(), "nor the material the scene names, from another folder");
    harness.check_accessibility();
    harness.get_by_label("Unused Files").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert!(harness.query_by_label("stone, Image").is_some(), "off again, the folder shows all its files");
    std::fs::remove_dir_all(&dir).ok();
}

/// A game interface's image drawn as in a mirror (marked `mirrorInRtl`, while the game plays in a
/// language read from right to left) reads its picture from the right; otherwise from the left.
#[test]
fn a_pointing_image_in_a_game_interface_is_drawn_as_in_a_mirror() {
    let ctx = egui::Context::default();
    let texture = ctx.load_texture("arrow", egui::ColorImage::filled([8, 4], egui::Color32::WHITE), egui::TextureOptions::default());
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(40.0, 20.0));
    let style = bayleaf_interface::Style::defaults(bayleaf_interface::Kind::Image);
    // The picture's x where the drawn image's left edge is.
    let read_at_left = |mirrored: bool| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::game_interface::draw_image(ui.painter(), &texture, rect, &style, mirrored);
        });
        // No renderer takes the pictures here.
        output.textures_delta.clear();
        let mut left = None;
        for clipped in &output.shapes {
            if let egui::Shape::Mesh(mesh) = &clipped.shape {
                for vertex in &mesh.vertices {
                    if (vertex.pos.x - rect.left()).abs() < 1e-3 {
                        left = Some(vertex.uv.x);
                    }
                }
            }
        }
        left.expect("the image is drawn")
    };
    assert!(read_at_left(false) < 0.01, "as it is: the picture's left at the left");
    assert!(read_at_left(true) > 0.99, "as in a mirror: the picture's right at the left");
}

/// A finger that touches down on a world panel's toggle flips it (the first finger drives the
/// pointer, as a touch screen's system does) and is the panel's, not the game's; a finger on the
/// game away from the panel is the game's.
#[test]
fn with_a_gpu_a_finger_on_a_world_panel_is_the_panel_s_and_not_the_game_s() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-world-touch-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "style": { "width": "100%", "height": "100%", "background": "#203040ff", "alignItems": "stretch", "justify": "center" },
            "children": [ { "kind": "toggle", "name": "Lamp", "text": "Lamp", "style": { "height": "100%", "fontSize": "28px" } } ] }
    });
    editor.dispatch("ui.layout.set", &json!({ "path": "lamp.bui", "layout": layout }), None);
    let components = json!({
        "transform": { "position": [0.0, 1.6, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] },
        "interface": { "layout": "lamp.bui", "visible": true, "order": 0, "space": "world", "size": [1.6, 0.8], "pointsPerUnit": 200, "faceCamera": true }
    });
    let panel = editor.dispatch("scene.object.create", &json!({ "name": "Switch", "components": components }), None).unwrap()["id"].clone();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let on_panel = {
        let scene = harness.state().session.scene();
        let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::shape(view.width() / view.height()));
        let world = scene.world_matrix(bayleaf_core::StableId::parse_hex(panel.as_str().unwrap()).unwrap()).unwrap().w_axis.truncate();
        let clip = camera.view_proj() * camera.relative_point(world).extend(1.0);
        let ndc = clip.truncate() / clip.w;
        view.min + egui::vec2((ndc.x + 1.0) / 2.0 * view.width(), (1.0 - ndc.y) / 2.0 * view.height())
    };
    let lamp = |harness: &mut Harness<'static, Editor>| {
        let state = harness.state_mut().dispatch("play.ui.state", &json!({ "id": panel }), None).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Lamp").unwrap()["value"].clone()
    };
    // A finger as a touch screen gives it: the touch, and the pointer the system drives with it.
    let finger = |harness: &mut Harness<'static, Editor>, id: u64, phase: egui::TouchPhase, at: egui::Pos2| {
        let events = &mut harness.input_mut().events;
        events.push(egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos: at, force: None });
        events.push(egui::Event::PointerMoved(at));
        let pressed = match phase {
            egui::TouchPhase::Start => Some(true),
            egui::TouchPhase::End => Some(false),
            _ => None,
        };
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
        harness.run_steps(2);
    };
    let before = lamp(&mut harness);
    finger(&mut harness, 3, egui::TouchPhase::Start, on_panel);
    assert!(!harness.state().session.touches_down().contains_key(&3), "the panel's finger is not the game's");
    finger(&mut harness, 3, egui::TouchPhase::End, on_panel);
    assert_ne!(lamp(&mut harness), before, "the finger flipped the toggle ({})", harness.state().status);

    // Away from the panel, a finger is the game's.
    let open = egui::pos2(view.left() + 20.0, view.bottom() - 20.0);
    finger(&mut harness, 4, egui::TouchPhase::Start, open);
    assert!(harness.state().session.touches_down().contains_key(&4), "the game has the finger off the panel");
    finger(&mut harness, 4, egui::TouchPhase::End, open);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_view_palette_chooses_a_drawing_mode_and_overlays_hides_from_the_toolbar_and_comes_back_with_the_layout() {
    use egui::accesskit::{Role, Toggled};
    let mut harness = harness();
    let toggled = |harness: &Harness<'static, Editor>, role: Role, label: &str| {
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_role_and_label(role, label)).toggled()
    };
    assert_eq!(toggled(&harness, Role::RadioButton, "Lit"), Some(Toggled::True), "lit at first");
    assert_eq!(toggled(&harness, Role::CheckBox, "Grid"), Some(Toggled::True));
    assert_eq!(toggled(&harness, Role::CheckBox, "Colliders"), Some(Toggled::False));
    harness.get_by_role_and_label(Role::RadioButton, "Wireframe").click();
    harness.run();
    harness.get_by_role_and_label(Role::CheckBox, "Grid").click();
    harness.run();
    assert_eq!(harness.state().scene_view.mode, bayleaf_render::DrawMode::Wireframe);
    assert_eq!(toggled(&harness, Role::RadioButton, "Wireframe"), Some(Toggled::True), "screen readers hear the mode chosen");
    assert_eq!(toggled(&harness, Role::RadioButton, "Lit"), Some(Toggled::False));
    assert_eq!(toggled(&harness, Role::CheckBox, "Grid"), Some(Toggled::False), "and the overlay turned off");
    assert!(harness.query_by_label("Grid hidden").is_some(), "the change is said");
    harness.check_accessibility();
    // The toolbar's button hides the palette; the layout keeps that, the mode and the overlays.
    harness.get_by_label("View Palette").click();
    harness.run();
    assert!(harness.query_by_label("Wireframe").is_none(), "hidden");
    let layout = harness.state().saved_layout().unwrap();
    let mut again = Editor::default();
    assert!(again.restore_layout(&layout));
    assert!(!again.scene_view.palette_shown && again.scene_view.mode == bayleaf_render::DrawMode::Wireframe && !again.scene_view.overlays.grid);
    harness.get_by_label("View Palette").click();
    harness.run();
    assert!(harness.query_by_label("Wireframe").is_some(), "shown again");
}

#[test]
fn arrange_aligns_the_selection_on_an_axis_as_one_undo_step() {
    let mut harness = harness();
    let mut ids = Vec::new();
    for (name, x) in [("Left", -3.0), ("Right", 4.0)] {
        let transform = json!({"position": [x, x, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
        let made = harness.state_mut().dispatch("scene.object.create", &json!({ "name": name, "components": { "transform": transform } }), None).unwrap();
        ids.push(bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap());
    }
    harness.state_mut().select_only(Some(ids[0]));
    harness.state_mut().add_to_selection(ids[1]);
    harness.run();
    harness.get_by_label("Arrange").click();
    harness.run();
    harness.get_by_label("Align Highest on Y").click();
    harness.run();
    let y = |harness: &Harness<'static, Editor>, id| harness.state().session.scene().world_matrix(id).unwrap().w_axis.y;
    assert!((y(&harness, ids[0]) - 4.0).abs() < 1e-6 && (y(&harness, ids[1]) - 4.0).abs() < 1e-6, "both at the highest");
    assert!((harness.state().session.scene().world_matrix(ids[0]).unwrap().w_axis.x + 3.0).abs() < 1e-6, "along Y only");
    harness.state_mut().dispatch("edit.undo", &serde_json::Value::Null, None);
    harness.run();
    assert!((y(&harness, ids[0]) + 3.0).abs() < 1e-6, "one undo puts it back");
    harness.check_accessibility();
}

#[test]
fn the_views_menu_keeps_the_view_s_camera_with_the_scene_and_goes_back_to_it() {
    let mut harness = harness();
    harness.state_mut().scene_view.orbit.target = bayleaf_core::math::DVec3::new(2.0, 1.0, -4.0);
    harness.state_mut().scene_view.orbit.distance = 6.0;
    let kept = harness.state().scene_view.orbit.eye();
    harness.get_by_label("Views").click();
    harness.run();
    harness.get_by_label("Name").focus();
    harness.run();
    harness.get_by_label("Name").type_text("Gate");
    harness.run();
    harness.run();
    harness.get_by_label("Save View").click();
    harness.run();
    let views = harness.state().session.scene().settings().views.clone();
    assert_eq!(views.len(), 1, "{}", harness.state().status);
    assert_eq!(views[0].name, "Gate");
    assert!(harness.state().session.is_dirty(), "kept with the scene, to save");
    harness.state_mut().scene_view.orbit.target = bayleaf_core::math::DVec3::ZERO;
    harness.state_mut().scene_view.orbit.distance = 20.0;
    harness.run();
    // The kept view's button, named for it (with its key, Ctrl+1).
    let gate = egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::Button && n.label().is_some_and(|l| l.starts_with("Gate")));
    if harness.query_all(gate.clone()).next().is_none() {
        harness.get_by_label("Views").click();
        harness.run();
    }
    harness.query_all(gate).next().unwrap().click();
    harness.run();
    assert!((harness.state().scene_view.orbit.eye() - kept).length() < 1e-3, "back where it was kept");
    harness.check_accessibility();
}

#[test]
fn with_a_gpu_the_view_palette_s_keys_change_the_picture_and_ctrl_and_a_digit_go_to_a_saved_view() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let transform = json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    let mesh = json!({"model": "shapes/Cube.glb", "color": [0.9, 0.2, 0.1, 1], "metallic": 0, "roughness": 0.5});
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Box", "components": { "transform": transform, "mesh": mesh } }), None).unwrap();
    harness.state_mut().select_only(None);
    harness.run_steps(2);
    let lit = picture(&mut harness);
    // The middle of the view, where the box is framed, away from the palettes and the toolbar.
    let middle = egui::Rect::from_center_size(harness.get_by_label("Scene view").rect().center(), egui::vec2(120.0, 120.0));
    let changed = |a: &Picture, b: &Picture| {
        let mut count = 0;
        for y in middle.top() as u32..middle.bottom() as u32 {
            for x in middle.left() as u32..middle.right() as u32 {
                let at = ((y * a.width + x) * 4) as usize;
                count += usize::from(a.rgba[at..at + 3] != b.rgba[at..at + 3]);
            }
        }
        count
    };
    harness.get_by_label("Scene view").click();
    harness.run();
    harness.key_press(egui::Key::Num3);
    harness.run_steps(2);
    assert_eq!(harness.state().scene_view.mode, bayleaf_render::DrawMode::Wireframe, "3 chooses Wireframe");
    assert!(harness.query_by_label("Drawing mode: Wireframe").is_some(), "and says so");
    let wires = picture(&mut harness);
    keep_for_review(&wires, "scene-view-wireframe");
    assert!(changed(&lit, &wires) > 500, "the box is drawn as its edges: {} pixels changed", changed(&lit, &wires));
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::G);
    harness.run();
    assert!(!harness.state().scene_view.overlays.grid, "Shift+G turns the grid off");
    // Ctrl+1 goes to the first view the scene keeps.
    let view = json!({"name": "Top", "target": [0, 0, 0], "yaw": 0, "pitch": 80, "distance": 9});
    harness.state_mut().dispatch("scene.view.save", &view, None).unwrap();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    harness.run();
    let orbit = harness.state().scene_view.orbit;
    assert!((orbit.pitch.to_degrees() - 80.0).abs() < 1e-3 && (orbit.distance - 9.0).abs() < 1e-4, "{orbit:?}");
    harness.check_accessibility();
}

#[test]
fn a_ranged_number_fills_a_bar_to_its_value_and_only_an_overridable_one_keeps_a_typed_value_past_it() {
    use bayleaf_engine::scene::components::{PropertyShape, PropertyType, PropertyValue};
    use bayleaf_engine::scene::inspector::PropertyLayout;
    use egui::accesskit::Role;
    struct Fields {
        values: [PropertyValue; 2],
        layouts: [PropertyLayout; 2],
    }
    let layout = |label: &str, overridable| PropertyLayout { label: Some(label.to_owned()), range: Some((0.0, 10.0)), overridable, ..Default::default() };
    let fields = Fields { values: [PropertyValue::Number(2.0), PropertyValue::Number(2.0)], layouts: [layout("Kept", false), layout("Free", true)] };
    let mut harness = Harness::builder().with_size(egui::vec2(480.0, 200.0)).build_ui_state(
        |ui, fields: &mut Fields| {
            for (i, (value, layout)) in fields.values.iter_mut().zip(&fields.layouts).enumerate() {
                let row = crate::value_editor::PropertyRow {
                    name: "speed",
                    ty: PropertyType::Number,
                    shape: PropertyShape::Single,
                    changed: false,
                    objects: &[],
                    files: &[],
                    layout: Some(layout),
                    text_limit: bayleaf_engine::scene::components::MAX_PROPERTY_TEXT,
                };
                crate::value_editor::named_property(ui, &row, value, i);
            }
        },
        fields,
    );
    harness.run();
    // The bars painted in the fields' backgrounds, top first, by their widths.
    fn walk(shape: &egui::Shape, fill: egui::Color32, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, fill, out)),
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
            _ => {}
        }
    }
    let bars = |harness: &Harness<'_, Fields>| {
        let fill = crate::theme::range_bar(crate::theme::tokens_for(&harness.ctx));
        let mut out = Vec::new();
        harness.output().shapes.iter().for_each(|c| walk(&c.shape, fill, &mut out));
        out.sort_by(|a, b| a.top().total_cmp(&b.top()));
        out.iter().map(|r| r.width()).collect::<Vec<f32>>()
    };
    let field = |harness: &Harness<'_, Fields>, label: &str| harness.get_by_role_and_label(Role::SpinButton, label).rect();
    let before = bars(&harness);
    assert_eq!(before.len(), 2, "each ranged field has its bar: {before:?}");
    assert!(before[0] > 0.0 && before[0] < field(&harness, "Kept").width() / 2.0, "a low value fills a little: {before:?}");

    harness.state_mut().values[0] = PropertyValue::Number(8.0);
    harness.run();
    let after = bars(&harness);
    assert!(after[0] > before[0] && after[0] < field(&harness, "Kept").width(), "a higher value fills more: {before:?} {after:?}");

    // A value typed past the range stays on the overridable field and is kept to it on the other.
    for label in ["Kept", "Free"] {
        harness.get_by_role_and_label(Role::SpinButton, label).focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.get_by_label(label).type_text("25");
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
    }
    let numbers: Vec<f32> = harness.state().values.iter().filter_map(PropertyValue::number).collect();
    assert_eq!(numbers.len(), 2);
    assert!((numbers[0] - 10.0).abs() < 1e-6, "a plain range keeps a typed value to its top: {numbers:?}");
    assert!(numbers[1] > 10.0, "an overridable range takes a typed value past it: {numbers:?}");
    let full = bars(&harness);
    assert!(full[1] >= field(&harness, "Free").width() - 0.5, "a value past the range fills the bar: {full:?}");
    let free = harness.get_by_role_and_label(Role::SpinButton, "Free");
    let said = egui_kittest::kittest::NodeT::accesskit_node(&free).description().map(|d| d.to_string()).unwrap_or_default();
    assert!(said.contains("Past its range"), "it says so, not only by the bar: {said:?}");
    harness.check_accessibility();
}

/// Drags the Project panel entry `from` to `to` on the screen, in small steps.
fn drag_entry_to(harness: &mut Harness<'static, Editor>, from: &str, to: egui::Pos2) {
    let start = harness.get_by_label(from).rect().center();
    harness.hover_at(start);
    harness.drag_at(start);
    harness.run();
    for step in 1..=6 {
        harness.hover_at(start + (to - start) * (step as f32 / 6.0));
        harness.run();
    }
    harness.drop_at(to);
    harness.run();
}

#[test]
fn files_dropped_on_a_graph_make_the_nodes_that_use_them_and_add_to_graph_reaches_the_same_menu() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-graph-drop-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    harness.state_mut().dispatch("scene.saveAs", &json!({ "path": dir.join("level.bscene") }), None);
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Goblin" }), None);
    let goblin = harness.state().session.scene().children(None)[0];
    harness.state_mut().dispatch("scene.prefab.create", &json!({ "id": goblin, "path": dir.join("goblin.bprefab") }), None);
    std::fs::write(dir.join("stone.bmaterial"), material_text(Some([0.5, 0.5, 0.5]))).unwrap();
    harness.state_mut().dispatch("graph.new", &json!({ "domain": "script" }), None);
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    // Low on the canvas, left of its middle: away from the nodes a new script starts with.
    let canvas = harness.get_by_label("Graph canvas").rect();
    let empty = egui::pos2(canvas.left() + canvas.width() * 0.3, canvas.bottom() - 40.0);
    let made = |harness: &Harness<'static, Editor>, kind: &str| graph(harness).nodes.iter().find(|n| n.kind == kind).map(|n| n.id);

    // One node fits a prefab: it is made at once, naming the prefab, as one undo step.
    let steps = harness.state().session.history().len();
    drag_entry_to(&mut harness, "goblin, Prefab", empty);
    let spawn = made(&harness, "spawn").unwrap_or_else(|| panic!("a Spawn Prefab is made: {}", harness.state().status));
    assert_eq!(graph(&harness).value(spawn, "prefab").and_then(|v| v.as_str()), Some("goblin.bprefab"));
    assert_eq!(harness.state().session.history().len(), steps + 1, "one undo step");

    // Two fit a scene: a menu at the pointer offers them, the likeliest first.
    drag_entry_to(&mut harness, "level, Scene", empty);
    let load = harness.get_by_label("Load Scene").rect();
    let unload = harness.get_by_label("Unload Scene").rect();
    assert!(load.top() < unload.top(), "loading is offered first");
    assert!(harness.query_by_label_contains("2 nodes use level.bscene").is_some(), "the menu says what it is for");
    harness.get_by_label("Unload Scene").click();
    harness.run();
    let unloading = made(&harness, "unloadScene").expect("the choice is made");
    assert_eq!(graph(&harness).value(unloading, "scene").and_then(|v| v.as_str()), Some("level.bscene"));
    assert!(harness.query_by_label("Load Scene").is_none(), "the menu closes");

    // A file no node of the graph uses yet is refused, saying why, and nothing changes.
    let before = graph(&harness);
    drag_entry_to(&mut harness, "stone, Material", empty);
    assert_eq!(graph(&harness), before, "a material makes no node in a visual script");
    assert!(harness.state().status.contains("Set Component"), "the status bar says why: {}", harness.state().status);
    // Escape closes the menu without a node.
    drag_entry_to(&mut harness, "level, Scene", empty);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Load Scene").is_none());
    assert_eq!(graph(&harness), before);

    // From the keyboard: the file's menu in the Project panel offers the same, and Enter takes the first.
    harness.get_by_label("level, Scene").focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
    harness.run();
    harness.get_by_label("Add to Graph\u{2026}").click();
    harness.run_steps(3);
    assert!(harness.get_by_label("Load Scene").is_focused(), "the menu's first choice takes the keyboard");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let loading = made(&harness, "loadScene").unwrap_or_else(|| panic!("Enter makes the first choice: {}", harness.state().status));
    assert_eq!(graph(&harness).value(loading, "scene").and_then(|v| v.as_str()), Some("level.bscene"));
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_visual_script_shows_what_it_runs_and_a_breakpoint_stops_play_there_all_by_keyboard() {
    use bayleaf_engine::graph::{Graph, Link, PinRef};
    let (mut harness, dir) = project_harness("script-debug");
    // On Update → Move By (X: the step's seconds, through a Vector) → Log.
    let catalog = &bayleaf_engine::script::visual::CATALOG;
    let mut walker = Graph::empty(catalog);
    let mut node = |kind: &str, x: f32| walker.add_node(catalog, kind, [x, 0.0]).unwrap();
    let (update, vector, mover, log) = (node("update", 0.0), node("vector", 260.0), node("moveBy", 520.0), node("log", 780.0));
    for (from, from_pin, to, to_pin) in
        [(update, "dt", vector, "x"), (vector, "vector", mover, "offset"), (update, "then", mover, "run"), (mover, "then", log, "run")]
    {
        walker.connect(catalog, Link { from: PinRef::new(from, from_pin), to: PinRef::new(to, to_pin) }).unwrap();
    }
    std::fs::write(dir.join("walker.bscript"), walker.to_json()).unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Walker", "components": { "scripts": [{ "module": "walker.bscript" }] } }), None);
    harness.state_mut().dispatch("graph.open", &json!({ "path": dir.join("walker.bscript") }), None);
    {
        let open = harness.state().session.graph().map_or(0, |g| g.id);
        harness.state_mut().show_panel(crate::Panel::Graph(open));
    }
    harness.run_steps(2);

    // F9 on a node that runs sets a breakpoint, kept for this user beside the project, not in the script.
    let script = std::fs::read(dir.join("walker.bscript")).unwrap();
    harness.get_by_label_contains("Move By node").focus();
    harness.run();
    harness.key_press(egui::Key::F9);
    harness.run();
    assert!(harness.query_by_label_contains(&format!("Move By node {mover}, breakpoint")).is_some(), "the node's name says so");
    assert!(dir.join(".user").join("breakpoints.json").exists());
    assert_eq!(std::fs::read(dir.join("walker.bscript")).unwrap(), script);

    // Play runs to the breakpoint: play pauses, the node is marked and takes the keyboard, and the
    // bar says where it stopped.
    harness.state_mut().dispatch("play.start", &json!({}), None);
    harness.run_steps(3);
    // The Game view comes forward on play; stopping brings the script's graph back.
    assert!(harness.query_by_label_contains("Watch Object: Walker").is_some(), "the only object running it is followed");
    assert!(harness.state().session.is_paused());
    let stopped_name = format!("Move By node {mover}, breakpoint, stopped here");
    assert!(harness.get_by_label_contains(&stopped_name).is_focused(), "the node stopped at has the keyboard");
    assert!(harness.query_by_label_contains("Stopped at Move By").is_some());
    // A pin tells the value it read.
    let offset = format!("Input Offset (Vector) of Move By {mover}");
    assert!(
        harness
            .query_all_by_label_contains(&offset)
            .any(|pin| egui_kittest::kittest::NodeT::accesskit_node(&pin).label().is_some_and(|l| l.contains("last value ("))),
        "the Offset pin of Move By tells the vector it read"
    );

    // F11 steps to the next node of the step; F5 plays on, to the breakpoint again.
    let time = harness.state().session.play_time();
    harness.key_press(egui::Key::F11);
    harness.run_steps(2);
    assert!(harness.query_by_label_contains(&format!("Log node {log}, stopped here")).is_some());
    assert!((harness.state().session.play_time() - time).abs() < 1e-9, "within the step play does not go on");
    harness.key_press(egui::Key::F5);
    harness.run_steps(3);
    assert!(harness.state().session.play_time() > time, "Continue plays on");
    assert!(harness.query_by_label_contains(&format!("Move By node {mover}, breakpoint, stopped here")).is_some());
    harness.check_accessibility();
    harness.state_mut().dispatch("play.stop", &json!({}), None);
    harness.run();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_game_view_size_menu_letterboxes_a_resolution_says_it_and_keeps_ones_own_sizes() {
    let mut harness = harness();
    // Play brings the Game tab to the front; without a GPU the view is placed all the same.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(3);
    let free = harness.state().game_view.placement.unwrap();
    assert_eq!(free.rect, free.room, "Free fills the view");

    harness.get_by_label("Size: Free").click();
    harness.run_steps(2);
    // By keyboard: the size lies down the menu's list, which scrolls to the focus.
    harness.get_by_label("Phone, upright (390 × 844)").focus();
    harness.run_steps(2);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let phone = harness.state().game_view.placement.unwrap();
    assert_eq!(phone.pixels, (390, 844), "the game is drawn at the phone's size, not the view's");
    assert!(phone.room.contains_rect(phone.rect) && phone.rect.width() < phone.room.width(), "letterboxed inside the view: {phone:?}");
    let shape = phone.rect.width() / phone.rect.height();
    assert!((shape - 390.0 / 844.0).abs() < 0.01, "with the phone's shape: {shape}");
    assert!(harness.query_by_label_contains("390 × 844 px at").is_some(), "the readout gives the pixels and the scale");
    let said = harness.get_by_label("Game size: Phone, upright (390 × 844)");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&said).live(), egui::accesskit::Live::Polite, "the change is said");

    // A smaller scale shows it smaller; the game keeps its pixels.
    harness.get_by_label("Scale: Fit").click();
    harness.run_steps(2);
    harness.get_by_label("25%").click();
    harness.run_steps(2);
    let quarter = harness.state().game_view.placement.unwrap();
    assert!(quarter.rect.height() < phone.rect.height() && quarter.pixels == phone.pixels, "{quarter:?}");

    // A size of one's own: named, as an aspect ratio, added and chosen.
    harness.get_by_label("Size: Phone, upright (390 × 844)").click();
    harness.run_steps(2);
    let field = egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::TextInput && n.label().as_deref() == Some("Name"));
    harness.query_all(field.clone()).next().unwrap().click();
    harness.run_steps(2);
    harness.query_all(field).next().unwrap().type_text("Kiosk");
    harness.run_steps(2);
    harness.get_by_label("Aspect ratio").click();
    harness.run_steps(2);
    harness.get_by_label("Add Size").click();
    harness.run_steps(2);
    let kiosk = harness.state().game_view.placement.unwrap();
    assert!((kiosk.rect.width() / kiosk.rect.height() - 16.0 / 9.0).abs() < 0.01, "the new size is chosen: {kiosk:?}");
    assert!(harness.query_by_label("Size: Kiosk (1920:1080)").is_some(), "{:?}", harness.state().game_view.sizes.kept);
    harness.check_accessibility();

    // Kept with the layout: another editor reads it back.
    let layout = harness.state().saved_layout().unwrap();
    let mut other = Editor::default();
    assert!(other.restore_layout(&layout));
    assert_eq!(other.game_view.sizes.kept, harness.state().game_view.sizes.kept, "the size and one's own sizes come back");

    // Removed again from the menu.
    harness.get_by_label("Size: Kiosk (1920:1080)").click();
    harness.run_steps(2);
    harness.get_by_label("Remove Kiosk (1920:1080)").focus();
    harness.run_steps(2);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().game_view.sizes.kept.own.is_empty(), "the size is gone");
}

#[test]
fn an_interface_shown_smaller_lays_out_at_the_game_s_size_and_fingers_reach_it_in_game_points() {
    let registry = bayleaf_engine::CommandRegistry::with_builtins();
    let mut session = bayleaf_engine::Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-scaled-interface-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({ "path": dir })).unwrap();
    // A button half as wide as a phone held upright, by points, not by share.
    let layout = json!({ "format": "bayleaf.interface", "version": 4, "root": {
        "kind": "panel", "style": { "width": "100%", "height": "100%" },
        "children": [{ "kind": "button", "name": "Half", "text": "Half", "style": { "width": "195px", "height": "60px" } }]
    }});
    std::fs::write(dir.join("half.bui"), layout.to_string()).unwrap();
    let components = json!({ "interface": { "layout": "half.bui", "visible": true, "order": 0 } });
    registry.execute(&mut session, "scene.object.create", &json!({ "name": "Screen", "components": components })).unwrap();
    registry.execute(&mut session, "play.start", &serde_json::Value::Null).unwrap();
    let game = [390.0_f32, 844.0];
    let mut widths = Vec::new();
    for scale in [1.0_f32, 0.5] {
        let area = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(game[0] * scale, game[1] * scale));
        let mut harness = Harness::builder().renderer(lazy_renderer()).with_size(egui::vec2(800.0, 900.0)).build_ui_state(
            move |ui, game: &mut TouchGame| {
                crate::game_interface::feed_touches_scaled(ui, area, scale, &mut game.session, &mut game.cache);
                crate::game_interface::show_scaled(ui, area, scale, &mut game.session, &mut game.cache, true);
            },
            TouchGame { session: std::mem::take(&mut session), cache: crate::game_interface::GameInterfaces::default() },
        );
        harness.run_steps(2);
        let button = harness.get_by_label("Half").rect();
        let share = button.width() / area.width();
        assert!((share - 0.5).abs() < 0.02, "at {scale} the button is half the game's width: {share}");
        widths.push(button.width());
        // A finger on the middle of the picture is on the middle of the game, in the game's points.
        touch(&mut harness, 3, egui::TouchPhase::Start, area.center());
        let at = harness.state().session.touches_down().get(&3).copied().unwrap();
        assert!((at[0] - game[0] / 2.0).abs() < 1.0 && (at[1] - game[1] / 2.0).abs() < 1.0, "at {scale}: {at:?}");
        touch(&mut harness, 3, egui::TouchPhase::End, area.center());
        harness.check_accessibility();
        session = std::mem::take(&mut harness.state_mut().session);
    }
    assert!(widths[1] < widths[0], "shown smaller, the interface shrinks with the picture: {widths:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_the_game_view_draws_an_aspect_ratio_inside_its_panel() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-game-sizes-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let free = harness.get_by_label("Game view, playing").rect();
    harness.get_by_label("Size: Free").click();
    harness.run_steps(2);
    harness.get_by_label("4:3").click();
    harness.run_steps(3);
    let view = harness.get_by_label("Game view, playing").rect();
    assert!(free.expand(1.0).contains_rect(view), "inside the room the view had: {free:?} {view:?}");
    assert!((view.width() / view.height() - 4.0 / 3.0).abs() < 0.01, "shaped 4:3: {view:?}");
    let playing = picture(&mut harness);
    keep_for_review(&playing, "editor-game-4-3");
    assert!(colours_in(&playing, view) > 12, "the game is drawn in the box");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// A map dragged from the script's panel onto the canvas: the menu at the pointer offers its nodes,
/// and Set Map Value comes with a Get Map of it linked in, to its left, in one undo step. The node
/// shows no Map field: it works on the map linked in.
#[test]
fn a_map_dragged_from_the_script_panel_makes_set_map_value_with_a_get_map_linked_in() {
    let mut harness = graph_harness("script");
    harness.state_mut().dispatch("graph.variable.add", &json!({ "name": "ammo", "type": "wholeNumber", "shape": "map" }), None);
    harness.run_steps(2);
    let canvas = harness.get_by_label("Graph canvas").rect();
    let empty = egui::pos2(canvas.left() + canvas.width() * 0.6, canvas.bottom() - 60.0);
    let steps = harness.state().session.history().len();
    drag_entry_to(&mut harness, "Drag ammo onto the graph", empty);
    assert!(harness.query_by_label("Get Map: ammo").is_some(), "the menu offers Get Map alone: {}", harness.state().status);
    harness.get_by_label("Set Map Value: ammo").click();
    harness.run_steps(2);
    let g = graph(&harness);
    let set = g.nodes.iter().find(|n| n.kind == "mapSet").cloned().unwrap_or_else(|| panic!("Set Map Value is made: {}", harness.state().status));
    let get = g.link_into(set.id, "map").and_then(|l| g.node(l.from.node)).cloned().expect("a Get Map is linked into its Map pin");
    assert_eq!((get.kind.as_str(), get.values.get("name")), ("getMap", Some(&json!("ammo"))));
    assert!(get.position[0] < set.position[0], "the Get Map is to its left");
    assert_eq!(harness.state().session.history().len(), steps + 1, "one undo step");
    assert!(harness.query_by_label_contains(&format!("Map of node {}", set.id)).is_none(), "Set Map Value has no Map field");
    assert!(harness.query_by_label_contains(&format!("Map of node {}", get.id)).is_some(), "its Get Map names the map");
    harness.check_accessibility();
}

#[test]
fn script_drawings_show_in_the_scene_view_and_behind_a_toggle_in_the_game_view() {
    use bayleaf_engine::drawings::Shape;
    use egui::accesskit::{Role, Toggled};
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-drawings-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    // The Scene view's overlay, on at first, turns off from the palette and says so.
    let toggled = |harness: &Harness<'static, Editor>| {
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_role_and_label(Role::CheckBox, "Script Drawings")).toggled()
    };
    assert_eq!(toggled(&harness), Some(Toggled::True));
    harness.get_by_role_and_label(Role::CheckBox, "Script Drawings").click();
    harness.run();
    assert_eq!(toggled(&harness), Some(Toggled::False));
    assert!(!harness.state().scene_view.overlays.scripts);
    assert!(harness.query_by_label("Script Drawings hidden").is_some(), "the change is said");
    harness.check_accessibility();

    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // A visual script that draws a wire sphere, and a label while its object is selected.
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let mut node = |kind: &str| editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": [0, 0] }), None).unwrap()["node"].as_u64().unwrap();
    let (draw, sphere, selected, label) = (node("draw"), node("drawWireSphere"), node("drawSelected"), node("drawText"));
    let link = |from: u64, to: u64| json!({ "from": { "node": from, "pin": "then" }, "to": { "node": to, "pin": "run" } });
    editor.dispatch("graph.link.add", &link(draw, sphere), None).unwrap();
    editor.dispatch("graph.link.add", &link(selected, label), None).unwrap();
    editor.dispatch("graph.node.set", &json!({ "node": label, "name": "text", "value": "Guard" }), None).unwrap();
    editor.dispatch("graph.save", &json!({ "path": dir.join("guard.bscript") }), None).unwrap();
    let made = editor.dispatch("scene.object.create", &json!({ "name": "Guard", "components": { "scripts": [{ "module": "guard.bscript" }] } }), None);
    let id = bayleaf_core::StableId::parse_hex(made.unwrap()["id"].as_str().unwrap()).unwrap();
    // Made objects come selected; the first look is with nothing selected.
    harness.state_mut().selected = None;
    harness.state_mut().also_selected.clear();
    harness.run();
    let ctx = harness.ctx.clone();
    let shapes = |harness: &mut Harness<'static, Editor>| {
        let drawn = crate::script_drawings::this_frame(harness.state_mut(), &ctx);
        drawn.iter().map(|d| d.shape.clone()).collect::<Vec<_>>()
    };
    let first = shapes(&mut harness);
    assert!(matches!(&first[..], [Shape::WireSphere { .. }]), "outside play, without starting the script: {first:?}");
    harness.state_mut().selected = Some(id);
    harness.run();
    assert!(matches!(&shapes(&mut harness)[..], [Shape::WireSphere { .. }, Shape::Text { .. }]), "selected, its label too");

    // While the game plays, the Game view draws them only behind its own toggle, off at first.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(3);
    assert!(harness.state().session.is_playing());
    assert_eq!(toggled(&harness), Some(Toggled::False), "the Game view's toggle");
    harness.get_by_role_and_label(Role::CheckBox, "Script Drawings").click();
    harness.run_steps(2);
    assert!(harness.state().game_view.show_drawings);
    assert!(shapes(&mut harness).iter().any(|s| matches!(s, Shape::WireSphere { .. })), "the game's scripts draw while it plays");
    harness.check_accessibility();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_reflection_volume_s_card_captures_it_now_and_warns_when_it_draws_every_frame() {
    let mut harness = harness();
    let made = harness
        .state_mut()
        .dispatch("scene.object.create", &json!({ "name": "Room", "components": { "reflectionVolume": {"size": [8, 4, 8]} } }), None)
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run();
    let warning = "Every Frame draws the scene six times more each frame for this volume: keep it for volumes where things move, and their resolution low.";
    assert!(harness.query_by_label(warning).is_none(), "a volume drawn once costs nothing each frame");
    let before = harness.state().session.scene().reflection_captures(id);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Capture Now").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Capture Now").click();
    harness.run();
    assert_ne!(harness.state().session.scene().reflection_captures(id), before, "the button asks the volume to draw again");
    let volume = json!({"size": [8, 4, 8], "blendDistance": 1, "intensity": 1, "resolution": 128, "update": "everyFrame"});
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": made["id"], "component": "reflectionVolume", "value": volume }), None).unwrap();
    harness.run();
    assert!(harness.query_by_label(warning).is_some(), "drawing it every frame is said to be costly");
    harness.check_accessibility();
}

#[test]
fn a_variable_holds_a_component_of_a_type_from_the_panel_s_component_menu() {
    let mut harness = graph_harness("script");
    harness.get_by_label("Add Variable").click();
    harness.run();
    // Components are a menu of their own: any component, then each built-in type and script.
    harness.get_all_by_label("Component").last().expect("the Component menu").click();
    harness.run();
    assert!(harness.query_by_label("Any Component").is_some(), "any component is offered first");
    harness.get_all_by_label("Character").last().expect("the Character type").click();
    harness.run();
    let character = bayleaf_engine::graph::VariableType::from_code("component/Character");
    assert_eq!(graph(&harness).variable("component").map(|v| v.ty), character);
    assert!(harness.query_by_label("Type of component: Character").is_some(), "the button says which type it holds");
    harness.get_by_label("Get component").click();
    harness.run();
    let g = graph(&harness);
    let node = g.nodes.iter().find(|n| n.kind == "variable").expect("Get places a Variable node");
    let value = bayleaf_engine::script::visual::CATALOG.def_of(node).and_then(|d| d.output("value")).map(|p| p.ty);
    assert_eq!(value.and_then(|ty| ty.component_type()).map(|ty| ty.label()), Some("Character"), "its Value pin gives a Character");
    assert!(harness.query_by_label_contains("this visual script compiles").is_some(), "{}", harness.state().status);
}

#[test]
fn a_component_pin_offers_its_type_s_own_nodes_and_links_the_one_chosen() {
    let mut harness = graph_harness("script");
    let get = harness
        .state_mut()
        .dispatch("graph.node.add", &json!({ "kind": "getComponent", "position": [300, 200], "values": { "component": "Character" } }), None)
        .unwrap()["node"]
        .as_u64()
        .unwrap() as u32;
    harness.run();
    // Start a link on the Character pin (by keyboard as well as by a click), then Add Node.
    harness.get_by_label_contains(&format!("Output Component (Character) of Get Component {get}")).focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label("Add Node").click();
    harness.run();
    harness.run();
    for own in ["On Ground", "Walk", "Character Height", "As Character"] {
        assert!(harness.query_by_label(own).is_some(), "a Character's own node {own} is offered");
    }
    assert!(harness.query_by_label("Set Character Height").is_none(), "physics reads a Character's fields when play starts");
    assert!(harness.query_by_label("Destroy Object").is_none(), "only nodes that take a component or the type's own are offered");
    harness.get_by_label("On Ground").click();
    harness.run();
    let g = graph(&harness);
    let on_ground = g.nodes.iter().find(|n| n.kind == "onGround").expect("On Ground is added");
    assert!(g.links.iter().any(|l| l.from.node == get && l.to.node == on_ground.id && l.to.pin == "target"), "and linked from the Character");
}

/// The Scene view draws the part of an overlay a surface covers fainter and dashed: a collider
/// behind a wall shows weaker than one in front of it, once the picture of what covers what has
/// come back from the GPU, a frame or so after the scene was drawn.
#[test]
fn with_a_gpu_a_collider_behind_a_wall_shows_fainter_in_the_scene_view_than_one_in_front() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    let transform = |position: [f32; 3], scale: [f32; 3]| json!({ "position": position, "rotation": [0, 0, 0], "scale": scale });
    let wall = json!({ "model": "shapes/Cube.glb", "color": [0.5, 0.5, 0.5, 1], "metallic": 0, "roughness": 0.8 });
    editor
        .dispatch("scene.object.create", &json!({ "name": "Wall", "components": { "mesh": wall, "transform": transform([0.0; 3], [12.0, 12.0, 0.2]) } }), None)
        .unwrap();
    let collider = json!({ "shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false });
    // One in front of the wall, in the top half of the view; one behind it, in the bottom half.
    for (name, at) in [("Front", [0.0, 1.0, 1.5]), ("Behind", [0.0, -1.2, -2.0])] {
        editor
            .dispatch("scene.object.create", &json!({ "name": name, "components": { "collider": collider, "transform": transform(at, [1.0; 3]) } }), None)
            .unwrap();
    }
    // Every collider drawn without a selection, whose handles would draw over them, and no grid.
    editor.select_only(None);
    editor.scene_view.overlays.colliders = true;
    editor.scene_view.overlays.grid = false;
    editor.scene_view.orbit = crate::scene_view::Orbit { target: bayleaf_core::math::DVec3::ZERO, yaw: 0.0, pitch: 0.0, distance: 6.0, flat: false };
    // The picture of what covers what comes back from the GPU a frame or more later, later still
    // while other work keeps the GPU busy: wait until the one for the drawn frame is in.
    let mut waited = 0;
    while waited < 12 || !harness.state().scene_view.covering_settled() {
        assert!(waited < 400, "the picture of what covers what never came back");
        harness.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(15));
        waited += 1;
    }
    harness.run_steps(1);
    let shot = picture(&mut harness);
    keep_for_review(&shot, "hidden-colliders");
    let view = harness.get_by_label("Scene view").rect();
    // How much greener than grey each half's lines are on average, in a band down the middle
    // clear of the palettes: the colliders' colour, which lines crossing at corners strengthen.
    let green = |top: f32, bottom: f32| {
        let mut greens = Vec::new();
        for y in top as u32..bottom as u32 {
            for x in (view.center().x - view.width() * 0.2) as u32..(view.center().x + view.width() * 0.2) as u32 {
                let at = ((y * shot.width + x) * 4) as usize;
                let [r, g, b] = [shot.rgba[at], shot.rgba[at + 1], shot.rgba[at + 2]].map(i32::from);
                if g - (r + b) / 2 > 8 {
                    greens.push(g - (r + b) / 2);
                }
            }
        }
        (greens.iter().sum::<i32>() / greens.len().max(1) as i32, greens.len())
    };
    let ((front, seen), (behind, covered)) = (green(view.top(), view.center().y), green(view.center().y, view.bottom()));
    assert!(seen > 20 && covered > 20, "both colliders show: {seen} and {covered} pixels");
    assert!(front > behind * 3 / 2, "the collider behind the wall is fainter: {front} against {behind}");
    harness.check_accessibility();
}

/// The tools' handles are controls drawn on top: the move tool's arrow behind a wall shows whole,
/// without dashes, while a collider behind the same wall still shows in the covered look, dashed.
#[test]
fn with_a_gpu_a_move_handle_behind_a_wall_shows_solid_while_a_collider_there_shows_dashed() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let editor = harness.state_mut();
    let transform = |position: [f32; 3], scale: [f32; 3]| json!({ "position": position, "rotation": [0, 0, 0], "scale": scale });
    let wall = json!({ "model": "shapes/Cube.glb", "color": [0.5, 0.5, 0.5, 1], "metallic": 0, "roughness": 0.8 });
    editor
        .dispatch("scene.object.create", &json!({ "name": "Wall", "components": { "mesh": wall, "transform": transform([0.0; 3], [12.0, 12.0, 0.2]) } }), None)
        .unwrap();
    // Behind the wall: the selected object, up and right, and a collider, down and left.
    let marker = editor
        .dispatch("scene.object.create", &json!({ "name": "Marker", "components": { "transform": transform([0.8, 0.6, -2.0], [1.0; 3]) } }), None)
        .unwrap()["id"]
        .clone();
    let collider = json!({ "shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false });
    let box_at = [-1.6, -1.2, -2.0];
    editor
        .dispatch("scene.object.create", &json!({ "name": "Crate", "components": { "collider": collider, "transform": transform(box_at, [1.0; 3]) } }), None)
        .unwrap();
    let marker = bayleaf_core::StableId::parse_hex(marker.as_str().unwrap()).unwrap();
    editor.select_only(Some(marker));
    // The view frames the scene the first time it draws one: the view below comes after.
    harness.run_steps(1);
    let editor = harness.state_mut();
    editor.scene_view.tool = crate::gizmo::Tool::Move;
    editor.scene_view.overlays.colliders = true;
    editor.scene_view.overlays.grid = false;
    editor.scene_view.orbit = crate::scene_view::Orbit { target: bayleaf_core::math::DVec3::ZERO, yaw: 0.0, pitch: 0.0, distance: 6.0, flat: false };
    let mut waited = 0;
    while waited < 12 || !harness.state().scene_view.covering_settled() {
        assert!(waited < 400, "the picture of what covers what never came back");
        harness.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(15));
        waited += 1;
    }
    harness.run_steps(1);
    let shot = picture(&mut harness);
    keep_for_review(&shot, "solid-handles");
    let view = harness.get_by_label("Scene view").rect();
    let camera = harness.state().scene_view.orbit.view(view.width() / view.height());
    let projector = crate::gizmo::Projector { view_proj: camera.view_proj(), rect: view, eye: camera.position, origin: camera.origin, depth: None };
    let world = harness.state().session.scene().world_matrix(marker).unwrap();
    let arrow = crate::gizmo::handle_world_points(&projector, projector.relative(world), crate::gizmo::Handle::new(crate::gizmo::Tool::Move, 0));
    let on_screen = |p: bayleaf_core::math::Vec3| projector.project(p).unwrap();
    let (arrow_from, arrow_to) = (on_screen(arrow[0]), on_screen(*arrow.last().unwrap()));
    // The crate's front top edge, toward the camera.
    let edge = |x: f32| on_screen(camera.relative_point(bayleaf_core::math::DVec3::new(f64::from(box_at[0] + x), -0.7, -1.5)));
    let (edge_from, edge_to) = (edge(-0.5), edge(0.5));
    // Along the middle of a horizontal screen line, the share of pixels where its colour (how much
    // `strength` finds in a pixel) is under half its strongest: the gaps between dashes.
    let gaps = |from: egui::Pos2, to: egui::Pos2, strength: &dyn Fn([i32; 3]) -> i32| {
        let along: Vec<i32> = ((from.x + (to.x - from.x) * 0.2) as u32..(from.x + (to.x - from.x) * 0.8) as u32)
            .map(|x| {
                let y = from.y + (to.y - from.y) * ((x as f32 - from.x) / (to.x - from.x));
                (y as u32 - 3..=y as u32 + 3)
                    .map(|y| {
                        let at = ((y * shot.width + x) * 4) as usize;
                        strength([shot.rgba[at], shot.rgba[at + 1], shot.rgba[at + 2]].map(i32::from))
                    })
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let strongest = along.iter().copied().max().unwrap_or(0);
        assert!(strongest > 20, "the line shows at all: {strongest}");
        along.iter().filter(|s| **s * 2 < strongest).count() as f32 / along.len().max(1) as f32
    };
    let red = |[r, g, b]: [i32; 3]| r - (g + b) / 2;
    let green = |[r, g, b]: [i32; 3]| g - (r + b) / 2;
    let (handle, crate_edge) = (gaps(arrow_from, arrow_to, &red), gaps(edge_from, edge_to, &green));
    assert!(crate_edge > 0.15, "the collider behind the wall is dashed: {crate_edge}");
    assert!(handle < crate_edge / 4.0, "the handle behind the wall is not: {handle} against {crate_edge}");
    harness.check_accessibility();
}

/// Call Function with a Health linked in lists Health's functions; choosing one names the script
/// and the node takes the function's inputs. A behaviour tree's Run Function lists them too.
#[test]
fn call_function_on_a_script_s_component_picks_from_that_script_s_functions() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-call-function-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None);
    // Health declares hurt(amount).
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    editor.dispatch("graph.function.add", &json!({ "name": "hurt" }), None);
    editor.dispatch("graph.function.set", &json!({ "name": "hurt", "inputs": [{ "name": "amount", "type": "number" }] }), None);
    editor.dispatch("graph.save", &json!({ "path": dir.join("health.bscript") }), None);
    editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
    let id = |v: Option<serde_json::Value>| v.unwrap()["node"].as_u64().unwrap() as u32;
    let get = id(editor.dispatch(
        "graph.node.add",
        &json!({ "kind": "getComponent", "position": [40, 260], "values": { "component": "Health", "fields": [] } }),
        None,
    ));
    let call = id(editor.dispatch("graph.node.add", &json!({ "kind": "callFunction", "position": [340, 260] }), None));
    editor.dispatch("graph.link.add", &json!({ "from": { "node": get, "pin": "component" }, "to": { "node": call, "pin": "component" } }), None).unwrap();
    editor.project.rescan_soon();
    harness.run_steps(2);
    harness.get_by_label_contains(&format!("Function of node {call}:")).focus();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.query_by_label("No functions yet: Add Function in the panel beside the graph").is_none(), "not this script's own functions");
    harness.get_by_label("hurt").click();
    harness.run();
    let g = graph(&harness);
    assert_eq!(g.value(call, "script").and_then(serde_json::Value::as_str), Some("Health"));
    assert_eq!(g.value(call, "inputs"), Some(&json!(["amount:number"])), "the node takes hurt's inputs");
    assert!(harness.query_by_label_contains(&format!("Input Amount (Number) of Call Function {call}")).is_some(), "as pins");

    let editor = harness.state_mut();
    editor.dispatch("graph.new", &json!({ "domain": "behaviour" }), None);
    let run = id(editor.dispatch("graph.node.add", &json!({ "kind": "runFunction", "position": [340, 260] }), None));
    harness.run_steps(2);
    harness.get_by_label(&format!("Functions of the scripts for node {run}")).click();
    harness.run();
    harness.get_by_label("hurt").click();
    harness.run();
    assert_eq!(graph(&harness).value(run, "function").and_then(serde_json::Value::as_str), Some("hurt"), "a tree's Run Function picks it too");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_plugin_is_turned_on_in_project_settings_and_its_component_is_added_and_edited_in_the_inspector() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-plugins-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": "empty" }), None).unwrap();
    // The example plugin's manifest, with a crate beside it: isolated and not built, it is described but does not run.
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(&folder).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    std::fs::copy(example, folder.join("plugin.json")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Modules").click();
    harness.run();
    harness.get_by_label("Plugin folder, from the project folder or a full path").click();
    harness.run();
    harness.get_by_label("Plugin folder, from the project folder or a full path").type_text("plugins/spinner");
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Add Plugin").click();
    harness.run_steps(2);
    harness.get_by_label("Spinner: use this plugin").click();
    harness.run_steps(2);
    let listed = harness.state_mut().dispatch("project.plugins", &json!({}), None).unwrap();
    assert_eq!(listed["plugins"][0]["on"], true, "the switch turns it on through the command: {listed}");
    assert!(harness.query_by_label_contains("Not running: it is not built yet").is_some(), "it says why it does not run");
    harness.get_by_label("Built in: how Spinner runs in the editor").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Trust it only if you trust who made it").is_some(), "built in asks for trust first");
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_none(), "nothing asks to rebuild before it is trusted");

    // The network it asks for: granted by its switch, then the hosts typed in, through the command.
    harness.get_by_label("The network (to the hosts listed): Spinner").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("No hosts are listed").is_some(), "it says requests are refused until hosts are listed");
    harness.get_by_label("Hosts Spinner may reach, separated by commas").click();
    harness.run();
    harness.get_by_label("Hosts Spinner may reach, separated by commas").type_text("API.example.com, *.tiles.example.org");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let listed = harness.state_mut().dispatch("project.plugins", &json!({}), None).unwrap();
    let granted = &listed["plugins"][0]["granted"];
    assert_eq!((granted["network"].clone(), granted["hosts"].clone()), (json!(true), json!(["api.example.com", "*.tiles.example.org"])), "{listed}");

    // Its component, from its description: offered in Add Component, then edited in its card.
    create_named(&mut harness, "Top");
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(2);
    harness.get_by_label("Add Component").click();
    harness.run();
    harness.get_by_label("Search components").type_text("spin");
    harness.run();
    harness.get_by_label("Spin, in Motion").click();
    harness.run_steps(2);
    let top = harness.state().selected.unwrap();
    let spin = harness.state().session.scene().component(top, "example.spinner.spin").unwrap();
    assert_eq!(spin["axis"], "y", "added with its fields' defaults");
    assert!(harness.query_by_label("Spin").is_some(), "its card is titled by its label");

    // A list of records gets Add Record, which adds one at its fields' defaults through the
    // command; a long list of numbers shows how many entries it holds.
    harness.get_by_label("Add Component").click();
    harness.run();
    harness.get_by_label("Search components").type_text("plan");
    harness.run();
    harness.get_by_label("Spin Plan, in Motion").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("0 entries").is_some(), "the trail is shown by its count");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Add Record").click();
    harness.run_steps(2);
    let plan = harness.state().session.scene().component(top, "example.spinner.plan").unwrap();
    assert_eq!(plan["steps"], json!([{"after": 1.0, "speed": 90.0, "axis": "y"}]), "{plan}");
    assert!(harness.query_by_label("Record 1").is_some(), "each record is headed by its place");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_plugins_material_field_is_picked_from_the_projects_materials_and_edit_opens_it() {
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-plugin-files-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir }), None);
    // The example plugin's manifest with a material field, described but not run.
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(&folder).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    let mut manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(example).unwrap()).unwrap();
    // A material and a visual script on Spin Plan, whose card shows its fields as they are.
    let plan = manifest["components"].as_array_mut().unwrap().iter_mut().find(|c| c["name"] == "plan").unwrap();
    let fields = plan["fields"].as_array_mut().unwrap();
    fields.push(json!({"name": "skin", "type": "file", "files": ["bmaterial"], "default": ""}));
    fields.push(json!({"name": "look", "type": "file", "files": ["bscript"], "default": ""}));
    std::fs::write(folder.join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    harness.state_mut().dispatch("project.plugin.add", &json!({ "path": folder, "on": true }), None).unwrap();
    create_named(&mut harness, "Top");
    let top = harness.state().selected.unwrap().to_string();
    harness.state_mut().dispatch("scene.component.add", &json!({ "id": top, "component": "example.spinner.plan" }), None).unwrap();
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(3);
    assert!(harness.query_by_label("Edit skin").is_none() && harness.query_by_label("Edit look").is_none(), "no Edit while no file is chosen");
    let set = json!({ "id": top, "component": "example.spinner.plan", "value": { "skin": "materials/ground.bmaterial", "look": "scripts/spin.bscript" } });
    harness.state_mut().dispatch("scene.component.set", &set, None).unwrap();
    harness.run_steps(3);
    for (field, kind) in [("skin", "the material"), ("look", "the visual script")] {
        let graphs = harness.state().session.graphs().len();
        harness.get_by_label(&format!("Edit {field}")).click();
        harness.run_steps(3);
        assert!(harness.state().session.graphs().len() > graphs, "Edit opened {kind} in the graph editor");
    }
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// The card a plugin describes, while the plugin is isolated and not built: its fields take each
/// change from the value they have now, and its button and value, which need the plugin's code, are
/// shown as unavailable with the reason.
#[test]
fn a_plugins_card_edits_its_fields_and_disables_its_button_with_the_reason_while_it_is_not_built() {
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-plugin-unbuilt-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": "empty" }), None).unwrap();
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(&folder).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    std::fs::copy(example, folder.join("plugin.json")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    let editor = harness.state_mut();
    editor.dispatch("project.plugin.add", &json!({ "path": folder, "on": true }), None).unwrap();
    editor.dispatch("scene.object.create", &json!({ "name": "Top", "components": { "example.spinner.spin": { "speed": 90 } } }), None).unwrap();
    let top = named(&harness, "Top");
    harness.state_mut().select_only(Some(top));
    harness.state_mut().show_panel(crate::Panel::Inspector);
    harness.run_steps(3);
    let speed = |harness: &Harness<'static, Editor>| harness.state().session.scene().component(top, "example.spinner.spin").unwrap()["speed"].as_f64().unwrap();

    // Arrow keys on the field, one after another: each goes on from the last.
    harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Speed").focus();
    harness.run_steps(3);
    let mut before = speed(&harness);
    for _ in 0..3 {
        harness.key_press(egui::Key::ArrowUp);
        harness.step();
        harness.step();
        assert!(speed(&harness) > before, "each press raises the speed: {before}, then {}", speed(&harness));
        before = speed(&harness);
    }
    // A change made elsewhere shows at once.
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": top, "component": "example.spinner.spin", "value": { "speed": -30 } }), None);
    harness.step();
    harness.step();
    let field = harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Speed").accesskit_node().numeric_value();
    assert_eq!(field, Some(-30.0), "the field shows the component's value now");

    let button = harness.get_by_role_and_label(egui::accesskit::Role::Button, "Reverse");
    let node = button.accesskit_node();
    assert!(node.is_disabled(), "the button needs the plugin's code");
    assert!(node.description().is_some_and(|d| d.contains("not built")), "and says why: {:?}", node.description());
    assert!(harness.query_by_label("Turns: Not available").is_some(), "so does the value");
    assert!(harness.query_by_label_contains("This part's plugin does not run").is_some());
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// A project with the example plugin added, on and isolated, built to WebAssembly in the plugins'
/// own build folder; `None` when this computer cannot build it (a failure instead with
/// `BAYLEAF_PLUGIN_WASM_REQUIRED=1`).
fn spinner_project(harness: &mut Harness<'static, Editor>, name: &str) -> Option<std::path::PathBuf> {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    harness.state_mut().dispatch("project.new", &json!({ "path": dir, "start": "empty" }), None).unwrap();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner");
    let out = bayleaf_engine::plugins::wasm_path(&dir, "example.spinner");
    if let Err(why) = bayleaf_engine::plugins::build::build_wasm(&folder, &folder.join("../target"), &out) {
        assert!(!std::env::var("BAYLEAF_PLUGIN_WASM_REQUIRED").is_ok_and(|v| v == "1"), "the example plugin did not build: {why}");
        eprintln!("skipped: the example plugin does not build to WebAssembly here: {why}");
        return None;
    }
    let added = harness.state_mut().dispatch("project.plugin.add", &json!({ "path": folder, "on": true }), None).unwrap();
    assert_eq!(added["running"], true, "{added}");
    harness.run_steps(2);
    Some(dir)
}

#[test]
fn a_plugins_card_and_panel_are_drawn_from_what_it_describes_and_change_the_scene_through_its_commands() {
    let mut harness = harness();
    let Some(dir) = spinner_project(&mut harness, "plugin-parts") else { return };
    let spin =
        |harness: &Harness<'static, Editor>, name: &str| harness.state().session.scene().component(named(harness, name), "example.spinner.spin").unwrap();
    let editor = harness.state_mut();
    editor.dispatch("scene.object.create", &json!({ "name": "Fast", "components": { "example.spinner.spin": { "speed": 90 } } }), None).unwrap();
    editor.dispatch("scene.object.create", &json!({ "name": "Slow", "components": { "example.spinner.spin": { "speed": -45, "axis": "x" } } }), None).unwrap();
    harness.run();
    let fast = named(&harness, "Fast");
    let editor = harness.state_mut();
    editor.select_only(Some(fast));
    editor.show_panel(crate::Panel::Inspector);
    harness.run_steps(3);

    // The card: the plugin's rows in place of the field list, a value read from its command.
    assert!(harness.query_by_label("Turns: 0").is_some(), "a value row is named by its label and value");
    assert!(harness.query_by_label("Turns count up while the game plays.").is_some(), "its help, as the plugin gives it");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Reverse").click();
    harness.run_steps(2);
    assert_eq!(spin(&harness, "Fast")["speed"], -90.0, "the button ran the plugin's command");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert_eq!(spin(&harness, "Fast")["speed"], 90.0, "as one undo step");
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() == egui::accesskit::Role::ComboBox && n.label().as_deref() == Some("Axis")))
        .next()
        .unwrap()
        .click();
    harness.run();
    // The choice in the open list, not the Position, Rotation or Scale field named Z.
    harness
        .query_all(egui_kittest::kittest::By::new().predicate(|n| n.role() != egui::accesskit::Role::SpinButton && n.label().as_deref() == Some("Z")))
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    assert_eq!(spin(&harness, "Fast")["axis"], "z", "a field row edits the component's field");
    harness.check_accessibility();

    // The panel: opened from the Window menu, by the title its plugin gives it.
    harness.get_by_label("Window").click();
    harness.run();
    harness.get_by_label("Spinners").click();
    harness.run_steps(3);
    assert!(crate::dock::is_open(&harness.state().dock, crate::Panel::Plugin(bayleaf_engine::plugins::editor_parts::panel_key("example.spinner", "spinners"))));
    assert!(harness.query_by_label("Spinners: 2").is_some(), "its values come from the plugin's refresh command");
    // A list item that names an object selects it.
    harness.get_by_label_contains("Slow: -45 degrees").click();
    harness.run_steps(2);
    let slow = named(&harness, "Slow");
    assert_eq!(harness.state().selected, Some(slow), "the list selected the object it names");
    // The panel's own field goes to its button's command.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Set Every Speed").click();
    harness.run_steps(2);
    assert_eq!((spin(&harness, "Fast")["speed"].as_f64(), spin(&harness, "Slow")["speed"].as_f64()), (Some(90.0), Some(90.0)));
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Slow: 90 degrees").is_some(), "the panel shows the change");
    harness.check_accessibility();
    if std::env::var_os("BAYLEAF_REVIEW_DIR").is_some() {
        keep_for_review(&picture(&mut harness), "plugin-card-and-panel");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn with_a_gpu_a_plugins_tool_is_on_the_palette_and_gives_spin_where_it_is_pressed_or_by_keyboard() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let Some(dir) = spinner_project(&mut harness, "plugin-tool") else { return };
    let editor = harness.state_mut();
    let cube = json!({ "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 });
    let made = editor
        .dispatch(
            "scene.object.create",
            &json!({ "name": "Target", "components": { "mesh": cube, "transform": { "position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [2, 2, 2] } } }),
            None,
        )
        .unwrap();
    let target = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    editor.select_only(None);
    editor.scene_view.orbit.flat = true;
    editor.scene_view.orbit.frame(bayleaf_core::math::DVec3::ZERO, 3.0);
    harness.run_steps(2);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Give Spin").click();
    harness.run_steps(2);
    assert!(crate::plugin_parts::tool_in_use(&harness.state().scene_view, harness.state()).is_some(), "the palette's button picks it");
    assert!(harness.query_by_label("Objects that spin already take the new speed and axis.").is_some(), "its options are shown beside the palette");
    if std::env::var_os("BAYLEAF_REVIEW_DIR").is_some() {
        keep_for_review(&picture(&mut harness), "plugin-tool");
    }
    harness.check_accessibility();

    // Pressed on the cube: it gets the plugin's component, as one undo step.
    let view = harness.get_by_label("Scene view").rect();
    harness.hover_at(view.center());
    harness.run();
    harness.drag_at(view.center());
    harness.run();
    harness.drop_at(view.center());
    harness.run_steps(2);
    let has_spin = |harness: &Harness<'static, Editor>| harness.state().session.scene().has_component(target, "example.spinner.spin");
    assert!(has_spin(&harness), "the press gave the object under the pointer the spin: {}", harness.state().status);
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run();
    assert!(!has_spin(&harness), "press and release are one undo step");

    // By keyboard: Enter on the focused view uses the tool in its middle, and says so.
    harness.get_by_label("Scene view").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(has_spin(&harness), "Enter used the tool: {}", harness.state().status);
    assert!(harness.query_by_label_contains("Give Spin used in the middle of the view").is_some(), "the use is announced");
    std::fs::remove_dir_all(&dir).ok();
}

/// A new project in `dir`, with an image beside it (outside it); the material its main scene uses
/// and the image's full path.
fn project_with_outside_image(harness: &mut Harness<'static, Editor>, dir: &std::path::Path) -> (String, String) {
    std::fs::remove_dir_all(dir).ok();
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("logo.png"), include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
    let image = elsewhere.join("logo.png").to_string_lossy().replace('\\', "/");
    harness.state_mut().dispatch("project.new", &json!({ "path": dir.join("Game") }), None).unwrap();
    let used = harness.state_mut().dispatch("asset.uses", &json!({ "path": "scenes/main.bscene" }), None).unwrap();
    let material = used["uses"].as_array().unwrap().iter().filter_map(serde_json::Value::as_str).find(|u| u.ends_with(".bmaterial")).unwrap().to_owned();
    harness.run();
    (material, image)
}

/// The image a material's first texture node names.
fn material_image(dir: &std::path::Path, material: &str) -> Option<String> {
    let graph: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("Game").join(material)).ok()?).ok()?;
    graph["nodes"].as_array()?.iter().find(|n| n["kind"] == "texture")?["values"]["image"].as_str().map(str::to_owned)
}

/// The Export window warns of a file the project names outside its folder, and its button copies
/// the file in through the command, saying so in a live region.
#[test]
fn the_export_window_warns_of_an_outside_file_and_copies_it_in() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-export-outside-{}", std::process::id()));
    let mut harness = harness();
    let (material, image) = project_with_outside_image(&mut harness, &dir);
    // Written as an older editor left it, a texture node naming the image where it is.
    let path = dir.join("Game").join(&material);
    let mut graph: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    graph["nodes"].as_array_mut().unwrap().push(json!({ "id": 999, "kind": "texture", "position": [0.0, 0.0], "values": { "image": image } }));
    std::fs::write(&path, graph.to_string()).unwrap();

    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("Export Game…").next().expect("File > Export Game").click();
    harness.run_steps(3);
    // The tab says how many errors the check found, when it found any.
    let tab = harness
        .query_all_by_role(egui::accesskit::Role::Tab)
        .find(|t| egui_kittest::kittest::NodeT::accesskit_node(t).label().is_some_and(|l| l.starts_with("Check")));
    tab.expect("the Check tab").click();
    harness.run_steps(2);
    let warned = |harness: &Harness<'static, Editor>| {
        harness.query_all_by_label_contains("outside the project").any(|n| {
            // A label's text is its value.
            let node = egui_kittest::kittest::NodeT::accesskit_node(&n);
            node.value().or(node.label()).is_some_and(|l| l.starts_with("Warning") && l.contains("logo.png"))
        })
    };
    assert!(warned(&harness), "the outside image is a warning, named as one");
    harness.check_accessibility();
    let button = harness
        .query_all_by_role(egui::accesskit::Role::Button)
        .find(|b| egui_kittest::kittest::NodeT::accesskit_node(b).label().is_some_and(|l| l.starts_with("Copy Into Project") && l.contains("logo.png")));
    button.expect("a button that copies it in, named for the file").click();
    harness.run_steps(3);
    let named = material_image(&dir, &material).unwrap();
    assert!(dir.join("Game").join(&named).is_file(), "the image is in the project and the material names it there: {named}");
    assert!(!warned(&harness), "the check looked again and the warning is gone");
    let said = harness
        .query_all_by_label_contains("into the project")
        .find(|n| egui_kittest::kittest::NodeT::accesskit_node(n).live() == egui::accesskit::Live::Polite);
    assert!(said.is_some(), "what it did is read out");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// A file from outside the project named in a graph edit: the editor asks first. Copy, which has
/// the keyboard, copies it in and names the copy; Link Anyway names the file where it is.
#[test]
fn a_file_picked_from_outside_the_project_is_offered_to_copy_in_first() {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-outside-offer-{}", std::process::id()));
    let mut harness = harness();
    let (material, image) = project_with_outside_image(&mut harness, &dir);
    harness.state_mut().dispatch("graph.open", &json!({ "path": dir.join("Game").join(&material) }), None).unwrap();
    let node = harness.state_mut().dispatch("graph.node.add", &json!({ "kind": "texture", "position": [0, 0] }), None).unwrap()["node"].as_u64().unwrap();
    harness.run();
    let set = json!({ "node": node, "name": "image", "value": image });
    let value = |harness: &Harness<'static, Editor>| {
        let graph = harness.state().session.graph().unwrap();
        graph.graph.nodes.iter().find(|n| u64::from(n.id) == node).and_then(|n| n.values.get("image").and_then(serde_json::Value::as_str).map(str::to_owned))
    };

    assert!(harness.state_mut().dispatch("graph.node.set", &set, None).is_none(), "the edit waits for the answer");
    harness.run_steps(3);
    assert!(harness.query_by_label("Copy the file into the project?").is_some(), "the editor asks");
    assert_eq!(value(&harness), None, "nothing changed yet");
    harness.check_accessibility();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    let named = value(&harness).expect("Copy, the default, named the copy");
    assert!(dir.join("Game").join(&named).is_file() && !named.contains(":/"), "the copy is in the project: {named}");

    // Link Anyway names the file where it is.
    harness.state_mut().dispatch("graph.node.set", &set, None);
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Link Anyway").click();
    harness.run_steps(3);
    assert_eq!(value(&harness).as_deref(), Some(image.as_str()));

    // Esc drops the edit.
    harness.state_mut().dispatch("graph.node.set", &json!({ "node": node, "name": "image", "value": named }), None).unwrap();
    harness.state_mut().dispatch("graph.node.set", &set, None);
    harness.run_steps(3);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(harness.query_by_label("Copy the file into the project?").is_none());
    assert_eq!(value(&harness), Some(named));
    std::fs::remove_dir_all(&dir).ok();
}

/// Another program writes `name`'s scene to `path`, keeping the file's time, as a second write
/// within one tick of a coarse clock does.
fn scene_written_by_another(path: &std::path::Path, name: &str) {
    let registry = bayleaf_engine::CommandRegistry::with_builtins();
    let mut other = bayleaf_engine::Session::default();
    registry.execute(&mut other, "scene.object.create", &json!({ "name": name })).unwrap();
    let time = std::fs::metadata(path).unwrap().modified().unwrap();
    std::fs::write(path, other.scene().to_text()).unwrap();
    std::fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

fn root_names(harness: &Harness<'static, Editor>) -> Vec<String> {
    let scene = harness.state().session.scene();
    scene.children(None).iter().filter_map(|id| scene.name(*id).map(str::to_owned)).collect()
}

/// The open scene written by another program: with no unsaved changes it is read again and the
/// status bar says so; with them the editor asks, and Keep Mine has the keyboard. A save over a
/// file changed since asks Overwrite, Reload from Disk or Cancel, which has the keyboard.
#[test]
fn a_scene_changed_on_disk_is_reloaded_or_asked_about() {
    let (mut harness, dir) = project_harness("disk-changes");
    let file = dir.join("s.bscene");
    let look_now = |harness: &mut Harness<'static, Editor>| {
        harness.state_mut().disk.next = 0.0;
        harness.run_steps(3);
    };

    scene_written_by_another(&file, "Theirs");
    look_now(&mut harness);
    assert_eq!(root_names(&harness), ["Theirs"], "no unsaved changes: read again");
    assert!(harness.query_by_label("s.bscene changed on disk and was reloaded").is_some(), "the status bar says so");

    create_named(&mut harness, "Mine");
    scene_written_by_another(&file, "Others");
    look_now(&mut harness);
    assert!(harness.query_by_label("s.bscene changed on disk").is_some(), "unsaved changes: the editor asks");
    assert_eq!(root_names(&harness), ["Theirs", "Mine"], "nothing is lost while it asks");
    harness.check_accessibility();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    assert!(harness.query_by_label("s.bscene changed on disk").is_none());
    assert!(harness.state().session.is_dirty() && root_names(&harness) == ["Theirs", "Mine"], "Keep Mine keeps them");
    assert!(std::fs::read_to_string(&file).unwrap().contains("Others"), "and writes nothing yet");

    // Saving over a file changed since: Cancel (Esc) writes nothing.
    scene_written_by_another(&file, "Again");
    assert!(harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None).is_none(), "the save waits for the answer");
    harness.run_steps(3);
    assert!(harness.query_by_role_and_label(egui::accesskit::Role::Button, "Overwrite").is_some());
    harness.check_accessibility();
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Again"));

    // Overwrite writes over it.
    harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None);
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Overwrite").click();
    harness.run_steps(3);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Mine") && !harness.state().session.is_dirty());

    // Reload from Disk takes theirs.
    create_named(&mut harness, "More");
    scene_written_by_another(&file, "Last");
    harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None);
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Reload from Disk").click();
    harness.run_steps(3);
    assert_eq!(root_names(&harness), ["Last"]);
    assert!(!harness.state().session.is_dirty() && !harness.state().session.can_undo());
    std::fs::remove_dir_all(&dir).ok();
}

/// A Terrain's height map another program wrote, saved with the scene: read again quietly while it
/// has no unsaved sculpting; asked about while it has, and a save of the scene asks about the map,
/// whose Reload from Disk takes theirs.
#[test]
fn a_height_map_changed_on_disk_is_reloaded_or_asked_about() {
    let (mut harness, dir) = project_harness("disk-terrain");
    let made = harness.state_mut().dispatch("terrain.create", &json!({ "resolution": 17, "size": [16, 16], "height": 8 }), None).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let map = dir.join(made["heights"].as_str().unwrap());
    let file = map.file_name().unwrap().to_string_lossy().into_owned();
    let look_now = |harness: &mut Harness<'static, Editor>| {
        harness.state_mut().disk.next = 0.0;
        harness.run_steps(3);
    };
    let height = |harness: &mut Harness<'static, Editor>| {
        let read = harness.state_mut().dispatch("terrain.sample", &json!({ "id": id, "points": [[0, 0]] }), None).unwrap();
        read["samples"][0]["y"].as_f64().unwrap()
    };
    let raise = |harness: &mut Harness<'static, Editor>| {
        let stroke = json!({ "id": id, "tool": "raise", "points": [[0, 0]], "radius": 4, "strength": 1, "falloff": 0 });
        harness.state_mut().dispatch("terrain.sculpt", &stroke, None).unwrap();
    };
    harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None).unwrap();
    let flat = std::fs::read(&map).unwrap();
    raise(&mut harness);
    harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None).unwrap();
    let theirs = std::fs::read(&map).unwrap();
    std::fs::write(&map, &flat).unwrap();
    look_now(&mut harness);
    assert_eq!(height(&mut harness), 0.0, "no unsaved sculpting: read again");
    assert!(harness.query_by_label(&format!("{file} changed on disk and was reloaded")).is_some(), "the status bar says so");

    raise(&mut harness);
    std::fs::write(&map, &theirs).unwrap();
    look_now(&mut harness);
    assert!(harness.query_by_label(&format!("{file} changed on disk")).is_some(), "unsaved sculpting: the editor asks");
    harness.check_accessibility();
    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);

    // Saving the scene asks about the map, and Reload from Disk takes theirs.
    assert!(harness.state_mut().dispatch("scene.save", &serde_json::Value::Null, None).is_none(), "the save waits for the answer");
    harness.run_steps(3);
    assert!(harness.query_by_label(&format!("{file} changed on disk")).is_some(), "the question names the map");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Reload from Disk").click();
    harness.run_steps(3);
    assert_eq!(std::fs::read(&map).unwrap(), theirs, "nothing written over");
    assert!(height(&mut harness) > 0.5, "their heights");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_camera_picture_s_card_offers_its_picture_files_and_draws_it_now() {
    let (mut harness, dir) = project_harness("camera-picture");
    harness.state_mut().dispatch("asset.create", &json!({ "kind": "cameraPicture", "folder": dir, "name": "monitor" }), None).unwrap();
    harness.state_mut().project.rescan_soon();
    harness.run_steps(3);
    let lens = json!({ "projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100 });
    let made = harness
        .state_mut()
        .dispatch("scene.object.create", &json!({ "name": "Security Camera", "components": { "camera": lens, "cameraPicture": {} } }), None)
        .unwrap();
    let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(id));
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Choose the Camera Picture it draws into").is_some(), "a camera without a picture says what it lacks");
    let note = harness.query_by_label_contains("Up to 4 Camera Pictures draw a frame");
    assert!(note.is_some(), "the card says what the picture costs and how it shows itself");
    // The file is chosen from the project's Camera Pictures.
    harness.get_by_label("Picture").scroll_to_me();
    harness.run();
    harness.get_by_label("Picture").click();
    harness.run();
    harness.get_by_label("monitor.bpicture").click();
    harness.run();
    let picture = harness.state().session.scene().get::<bayleaf_engine::scene::components::CameraPicture>(id).cloned().unwrap();
    assert_eq!(picture.picture, "monitor.bpicture");
    assert!(harness.query_by_label_contains("Choose the Camera Picture it draws into").is_none(), "no longer missing");
    // How many frames apart shows only while it is drawn every few frames, and keeps its number.
    let every = |harness: &Harness<'static, Editor>| harness.query_by_role_and_label(egui::accesskit::Role::SpinButton, "Every").is_some();
    assert!(!every(&harness), "drawn every frame, Every does nothing");
    let set = |harness: &mut Harness<'static, Editor>, refresh: &str| {
        let value = json!({ "on": true, "picture": "monitor.bpicture", "refresh": refresh, "every": 7 });
        harness.state_mut().dispatch("scene.component.set", &json!({ "id": id, "component": "cameraPicture", "value": value }), None).unwrap();
        harness.run_steps(2);
    };
    set(&mut harness, "everyFewFrames");
    assert!(every(&harness), "every few frames, it says how many");
    set(&mut harness, "whenAsked");
    assert!(!every(&harness), "nor when asked");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "On").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "On").click();
    harness.run();
    let picture = harness.state().session.scene().get::<bayleaf_engine::scene::components::CameraPicture>(id).cloned().unwrap();
    assert!(!picture.on && picture.every == 7, "a change to another field keeps the number: {picture:?}");
    set(&mut harness, "whenAsked");
    // Drawn again on request, by the button as by picture.refresh.
    let before = harness.state().session.scene().picture_refreshes(id);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Draw Now").scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Draw Now").click();
    harness.run();
    assert_ne!(harness.state().session.scene().picture_refreshes(id), before, "the button asks for the picture again");
    harness.check_accessibility();
    std::fs::remove_dir_all(&dir).ok();
}

/// A camera drawing into a picture: the Scene view shows it on a plane while editing, an interface
/// standing in the world shows it there and in `scene.render`'s picture, and a game interface's
/// image shows it over the game in play.
#[test]
fn with_a_gpu_a_camera_picture_shows_in_the_scene_view_while_editing_and_in_an_interface_in_play() {
    let Some((_turn, mut harness)) = gpu_harness() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-camera-picture-gpu-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir }), None).unwrap();
    editor.dispatch("asset.create", &json!({ "kind": "cameraPicture", "folder": dir, "name": "monitor" }), None).unwrap();
    // A material whose own light is the picture.
    editor.dispatch("graph.new", &json!({ "domain": "material" }), None).unwrap();
    let output = u64::from(editor.session.graph().unwrap().graph.nodes[0].id);
    let image = editor.dispatch("graph.node.add", &json!({ "kind": "texture", "position": [0, 0] }), None).unwrap()["node"].as_u64().unwrap();
    editor.dispatch("graph.node.set", &json!({ "node": image, "name": "image", "value": "monitor.bpicture" }), None).unwrap();
    editor.dispatch("graph.node.set", &json!({ "node": output, "name": "baseColor", "value": [0, 0, 0] }), None);
    editor.dispatch("graph.link.add", &json!({ "from": { "node": image, "pin": "color" }, "to": { "node": output, "pin": "emissive" } }), None).unwrap();
    editor.dispatch("graph.save", &json!({ "path": dir.join("screen.bmaterial") }), None).unwrap();
    editor.dispatch("graph.close", &json!({}), None).unwrap();
    // Far above the starter scene: a security camera looking at a red cube, and a monitor.
    let transform = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({ "position": position, "rotation": rotation, "scale": scale });
    let lens = json!({ "projection": "perspective", "fov": 40, "size": 5, "near": 0.1, "far": 200 });
    let drawn = json!({ "on": true, "picture": "monitor.bpicture", "refresh": "everyFrame", "every": 2 });
    let camera = json!({ "camera": lens, "cameraPicture": drawn, "transform": transform([0.0, 100.0, -30.0], [0.0; 3], [1.0; 3]) });
    editor.dispatch("scene.object.create", &json!({ "name": "Security Camera", "components": camera }), None).unwrap();
    let cube = json!({ "model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9 });
    let cube = json!({ "mesh": cube, "transform": transform([0.0, 100.0, -36.0], [0.0; 3], [3.0; 3]) });
    editor.dispatch("scene.object.create", &json!({ "name": "Red Cube", "components": cube }), None).unwrap();
    let screen = json!({ "model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "screen.bmaterial" });
    let screen = json!({ "mesh": screen, "transform": transform([0.0, 100.0, 0.0], [90.0, 0.0, 0.0], [3.0; 3]) });
    editor.dispatch("scene.object.create", &json!({ "name": "Monitor", "components": screen }), None).unwrap();
    editor.select_only(None);
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Scene").click();
    harness.run_steps(2);
    let orbit = crate::scene_view::Orbit { target: bayleaf_core::math::DVec3::new(0.0, 100.0, 0.0), yaw: 0.0, pitch: 0.0, distance: 4.0, flat: false };
    harness.state_mut().scene_view.orbit = orbit;
    harness.run_steps(4);
    let red = |picture: &Picture, rect: egui::Rect| {
        let mut count = 0;
        for y in (rect.top().max(0.0) as u32..rect.bottom().min(picture.height as f32) as u32).step_by(2) {
            for x in (rect.left().max(0.0) as u32..rect.right().min(picture.width as f32) as u32).step_by(2) {
                let at = ((y * picture.width + x) * 4) as usize;
                let [r, g, b] = [picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]].map(u32::from);
                count += usize::from(r > g + 60 && r > b + 60);
            }
        }
        count
    };
    let view = harness.get_by_label("Scene view").rect();
    let editing = picture(&mut harness);
    keep_for_review(&editing, "camera-picture-scene-view");
    assert!(red(&editing, view) > 500, "the monitor shows the red cube in the Scene view while editing: {} red", red(&editing, view));

    // An interface image showing the picture, over the game in play.
    let layout = json!({
        "format": "bayleaf.interface", "version": 7, "styles": [],
        "root": { "kind": "panel", "style": { "width": "100%", "height": "100%" }, "children": [
            { "kind": "image", "name": "Monitor", "image": "monitor.bpicture", "style": { "width": "240px", "height": "180px" } }
        ] }
    });
    std::fs::write(dir.join("hud.bui"), layout.to_string()).unwrap();
    // On a panel standing in the world where the monitor was: in the Scene view while editing, and in
    // the picture scene.render writes.
    let monitor = named(&harness, "Monitor");
    harness.state_mut().dispatch("scene.object.setActive", &json!({ "ids": [monitor], "active": false }), None).unwrap();
    let sign = json!({ "layout": "hud.bui", "visible": true, "order": 0, "space": "world", "size": [3, 3], "pointsPerUnit": 80 });
    let sign = json!({ "interface": sign, "transform": transform([0.0, 100.0, 0.0], [0.0; 3], [1.0; 3]) });
    let sign = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Sign", "components": sign }), None).unwrap()["id"].clone();
    let viewer = json!({ "camera": lens, "transform": transform([0.0, 100.0, 5.0], [0.0; 3], [1.0; 3]) });
    let viewer = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Viewer", "components": viewer }), None).unwrap()["id"].clone();
    harness.state_mut().select_only(None);
    harness.run_steps(3);
    let editing = picture(&mut harness);
    keep_for_review(&editing, "camera-picture-world-panel");
    assert!(red(&editing, view) > 500, "the panel shows the red cube in the Scene view: {} red", red(&editing, view));
    let shot = dir.join("shot.png");
    harness.state_mut().dispatch("scene.render", &json!({ "path": shot, "camera": viewer, "width": 320, "height": 320 }), None).unwrap();
    let shot = bayleaf_render::assets::load_image(&shot).unwrap();
    let reds = shot.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 150 && p[1] < 90 && p[2] < 90).count();
    assert!(reds > 1000, "the panel shows the red cube in scene.render's picture: {reds} red");
    harness.state_mut().dispatch("scene.object.delete", &json!({ "id": sign }), None).unwrap();
    harness.state_mut().dispatch("scene.object.delete", &json!({ "id": viewer }), None).unwrap();

    let hud = json!({ "interface": { "layout": "hud.bui", "visible": true, "order": 0 } });
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "HUD", "components": hud }), None).unwrap();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
    harness.run_steps(4);
    let view = harness.get_by_label("Game view, playing").rect();
    let playing = picture(&mut harness);
    keep_for_review(&playing, "camera-picture-interface");
    assert!(red(&playing, view) > 500, "the interface image shows the red cube over the game: {} red", red(&playing, view));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_play_menu_turns_play_with_packs_as_exported_on_as_a_checkbox() {
    let mut harness = harness();
    // The menu bar's Play, above the Scene view's button.
    let open_play = |harness: &mut Harness<'static, Editor>| {
        harness.query_all_by_label("Play").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
        harness.run();
    };
    open_play(&mut harness);
    let toggle = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Play with Packs as Exported");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&toggle).toggled(), Some(egui::accesskit::Toggled::False), "off at first, and says so");
    toggle.click();
    harness.run();
    assert!(harness.state().session.packs_as_exported(), "it turns on through play.packsAsExported");
    if harness.query_by_label("Play with Packs as Exported").is_none() {
        open_play(&mut harness);
    }
    let toggle = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Play with Packs as Exported");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&toggle).toggled(), Some(egui::accesskit::Toggled::True));
}

/// The Active switch: in each Hierarchy row, and before the name in the Inspector. Flipped from the
/// keyboard, it switches the object and dims what is under it, which says so in words; the status
/// bar reads the change out, and one undo puts it back.
#[test]
fn the_active_switch_in_the_hierarchy_and_the_inspector_turns_an_object_and_what_is_under_it_off() {
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    create_named(&mut harness, "Room");
    let room = harness.state().selected.unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "parent": room }), None);
    harness.state_mut().select_only(Some(room));
    harness.run_steps(2);
    let toggled = |harness: &Harness<'static, Editor>, label: &str| harness.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled();
    assert_eq!(toggled(&harness, "Active: Room"), Some(Toggled::True));

    // The Hierarchy's switch, by the keyboard.
    harness.get_by_role_and_label(Role::CheckBox, "Active: Room").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert!(!harness.state().session.scene().is_active(room), "Space switches the Room off");
    assert_eq!(toggled(&harness, "Active: Room"), Some(Toggled::False));
    assert_eq!(toggled(&harness, "Active: Lamp"), Some(Toggled::True), "the Lamp's own switch stays on");
    assert!(harness.query_by_label("Room off").is_some(), "the Room's row says it is off");
    assert!(harness.query_by_label("Lamp parent off").is_some(), "and the Lamp's, that it is off by its parent");
    let said = harness.get_by_label("Room switched off, with what is under it");
    assert_eq!(said.accesskit_node().live(), egui::accesskit::Live::Polite, "the change is read out");
    assert_eq!(toggled(&harness, "Active"), Some(Toggled::False), "the Inspector's switch shows it off");
    harness.check_accessibility();

    // The Inspector's switch puts it back on; one undo switches it off again.
    harness.get_by_role_and_label(Role::CheckBox, "Active").click();
    harness.run_steps(2);
    assert!(harness.state().session.scene().is_active(room));
    assert!(harness.query_by_label("Lamp").is_some(), "the Lamp's row is plain again");
    harness.state_mut().dispatch("edit.undo", &json!({}), None);
    harness.run_steps(2);
    assert!(!harness.state().session.scene().is_active(room), "undo switches it off again");
    harness.check_accessibility();
}

/// The Hierarchy's row controls stand in columns at its left edge: the Active switches line up
/// for every object whatever its depth, before the indent and the fold arrows. The Columns menu above
/// the list, from the keyboard, takes a column away and brings it back, and the editor's settings
/// keep the choice.
#[test]
fn the_hierarchys_active_switches_line_up_in_a_column_that_the_columns_menu_shows_or_hides() {
    use egui::accesskit::Role;
    let mut harness = harness();
    create_named(&mut harness, "Room");
    let room = harness.state().selected.unwrap();
    let shelf = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Shelf", "parent": room }), None).unwrap();
    harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "parent": shelf["id"] }), None).unwrap();
    harness.state_mut().select_only(None);
    harness.run_steps(2);
    let left = |harness: &Harness<'static, Editor>, label: &str| harness.get_by_label(label).rect().left();
    let name = left(&harness, "Room");
    assert_eq!(left(&harness, "Active: Room"), left(&harness, "Active: Shelf"), "the switches line up whatever the depth");
    assert_eq!(left(&harness, "Active: Room"), left(&harness, "Active: Lamp"));
    assert!(left(&harness, "Active: Lamp") < left(&harness, "Room"), "and stand before every row's name");
    assert!(left(&harness, "Room") < left(&harness, "Lamp"), "the names keep their indent");
    harness.check_accessibility();

    // The Columns menu, by the keyboard: the eyes go, and the switches take their place at the edge.
    harness.get_by_label("Hierarchy Columns").focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let eyes = harness.get_by_role_and_label(Role::CheckBox, "Hidden in Scene View");
    assert_eq!(egui_kittest::kittest::NodeT::accesskit_node(&eyes).toggled(), Some(egui::accesskit::Toggled::True), "both columns show at first");
    let switches = left(&harness, "Active: Room");
    eyes.click();
    harness.run_steps(2);
    assert!(!harness.state().personalization.hierarchy_columns.hidden_in_scene_view, "the editor keeps the choice");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.query_by_label("Hidden in Scene View: Room").is_none(), "no eyes while their column is off");
    assert!(left(&harness, "Active: Room") < switches, "the switches move to the edge");
    assert_eq!(left(&harness, "Active: Lamp"), left(&harness, "Active: Room"), "still lined up");
    let name_without_eyes = left(&harness, "Room");
    assert!(name_without_eyes < name, "the tree moves up to the switches");
    let mut again = Editor::default();
    again.restore_personalization(&harness.state().personalization_text());
    assert!(!again.personalization.hierarchy_columns.hidden_in_scene_view, "remembered with the editor's settings");
    harness.check_accessibility();

    // Without the switches too, the names move up to the edge; an object off still says so.
    harness.state_mut().personalization.hierarchy_columns.active = false;
    harness.state_mut().dispatch("scene.object.setActive", &json!({ "ids": [room], "active": false }), None).unwrap();
    harness.run_steps(2);
    assert!(harness.query_by_label("Active: Room").is_none());
    assert!(left(&harness, "Room off") < left(&harness, "Lamp parent off"), "the names keep their indent");
    assert!(left(&harness, "Room off") < name_without_eyes, "the tree moves up to the edge");
    assert!(harness.query_by_label("Lamp parent off").is_some(), "the rows still say in words what is off");
    harness.check_accessibility();
}

/// Hidden in Scene View: the eye on each Hierarchy row, in a column at the panel's left edge
/// whatever the row's depth. Flipped from the keyboard, it hides the object and what is under it in the Scene view only: the rows say so in
/// words, the status bar reads it out, the object stays selected, and the scene is neither changed
/// nor given an undo step. Show All, above the tree, brings everything back.
#[test]
fn the_eye_in_a_hierarchy_row_hides_an_object_and_what_is_under_it_in_the_scene_view_only() {
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::NodeT;
    let mut harness = harness();
    create_named(&mut harness, "Room");
    let room = harness.state().selected.unwrap();
    let lamp = harness.state_mut().dispatch("scene.object.create", &json!({ "name": "Lamp", "parent": room }), None).unwrap();
    let lamp = bayleaf_core::StableId::parse_hex(lamp["id"].as_str().unwrap()).unwrap();
    harness.state_mut().select_only(Some(room));
    harness.run_steps(2);
    let (doc, steps) = (harness.state().session.scene().to_doc(), harness.state().session.history().len());
    let toggled = |harness: &Harness<'static, Editor>, label: &str| harness.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled();
    assert_eq!(toggled(&harness, "Hidden in Scene View: Room"), Some(Toggled::False));
    assert!(harness.query_by_label_contains("hidden in the Scene view").is_none(), "no Show All line while nothing is hidden");
    // The eyes line up at the left whatever the depth; the Lamp's row, under the Room, is indented.
    let left = |harness: &Harness<'static, Editor>, label: &str| harness.get_by_label(label).rect().left();
    assert_eq!(left(&harness, "Hidden in Scene View: Room"), left(&harness, "Hidden in Scene View: Lamp"));
    assert!(left(&harness, "Hidden in Scene View: Lamp") < left(&harness, "Active: Room"), "the eyes come before the switches");

    harness.get_by_role_and_label(Role::CheckBox, "Hidden in Scene View: Room").focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    let session = &harness.state().session;
    assert!(session.is_hidden_in_scene_view(room) && session.is_hidden_in_scene_view(lamp), "Space hides the Room and the Lamp under it");
    assert_eq!((session.scene().to_doc(), session.history().len()), (doc, steps), "the scene is not changed and no undo step is made");
    assert_eq!(toggled(&harness, "Hidden in Scene View: Room"), Some(Toggled::True));
    assert_eq!(toggled(&harness, "Hidden in Scene View: Lamp"), Some(Toggled::False), "the Lamp is not hidden itself");
    assert!(harness.query_by_label("Room hidden").is_some(), "the Room's row says it is hidden");
    assert!(harness.query_by_label("Lamp parent hidden").is_some(), "and the Lamp's, that it is hidden by its parent");
    let said = harness.get_by_label("Room hidden in the Scene view, with what is under it");
    assert_eq!(said.accesskit_node().live(), egui::accesskit::Live::Polite, "the change is read out");
    assert_eq!(harness.state().selected, Some(room), "it stays selected, for the Inspector");
    assert!(harness.query_by_label("1 object hidden in the Scene view").is_some());
    harness.check_accessibility();

    harness.get_by_label("Show All in Scene View").click();
    harness.run_steps(2);
    assert!(!harness.state().session.is_hidden_in_scene_view(lamp), "Show All brings everything back");
    assert_eq!(toggled(&harness, "Hidden in Scene View: Room"), Some(Toggled::False));
    assert!(harness.query_by_label("Lamp").is_some(), "the Lamp's row is plain again");
    harness.check_accessibility();
}

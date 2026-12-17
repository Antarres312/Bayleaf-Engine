//! Placing comfort in the Scene view: while the Move tool drags, snapping to a corner of another
//! object (with V held) or laying the object on the surface under the pointer (Snap to Surfaces);
//! the Arrange menu that aligns and spreads the selection (`scene.object.align`,
//! `scene.object.spread`); and the Views menu of Scene view cameras kept with the scene
//! (`scene.view.*`), which Ctrl+1 to Ctrl+9 go to.

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Quat, Vec2, Vec3};
use bayleaf_render::Frame;
use bayleaf_render::surface;
use serde_json::json;

use crate::gizmo::{self, Drag, Projector};
use crate::i18n::{tf, tl};
use crate::personalization::SnapSteps;
use crate::scene_view::{Orbit, SceneView};
use crate::{Editor, theme};

/// Points from the pointer a corner is snapped to within.
pub(crate) const CORNER_REACH: f32 = 24.0;

/// The key held while dragging that snaps to corners.
pub(crate) const CORNER_KEY: egui::Key = egui::Key::V;

/// Whether `id` is one of the dragged objects or inside one.
fn dragged(drag: &Drag, scene: &bayleaf_engine::scene::Scene, id: StableId) -> bool {
    drag.objects.iter().any(|s| s.object == id || scene.is_inside(id, s.object))
}

/// The corner of another object nearest to `pointer` on screen, within [`CORNER_REACH`], in the
/// frame's space.
pub(crate) fn corner_under(frame: &Frame, projector: &Projector, pointer: egui::Pos2, skip: &dyn Fn(StableId) -> bool) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for item in frame.items.iter().filter(|i| i.text.is_none() && !skip(i.object)) {
        for corner in surface::corners(item) {
            let Some(at) = projector.project(corner) else { continue };
            let distance = at.distance(pointer);
            if distance <= CORNER_REACH && best.is_none_or(|b| distance < b.0) {
                best = Some((distance, corner));
            }
        }
    }
    best.map(|b| b.1)
}

/// The dragged objects' new transforms when the Move tool snaps: to the corner under the pointer
/// with `corner_key` held (the dragged objects' corner nearest to it lands on it), or, with Snap to
/// Surfaces and the middle dot, onto the surface under the pointer. `None` when it does not snap,
/// and the drag moves as the pointer says.
pub(crate) fn snapped_move(
    frame: &Frame,
    projector: &Projector,
    drag: &Drag,
    pointer: egui::Pos2,
    corner_key: bool,
    snap: SnapSteps,
    scene: &bayleaf_engine::scene::Scene,
) -> Option<Vec<(StableId, bayleaf_engine::scene::components::Transform)>> {
    if drag.handle.tool != gizmo::Tool::Move {
        return None;
    }
    let primary = drag.objects.first()?;
    let origin = frame.camera.origin;
    let start = primary.world.w_axis.truncate();
    // Where the primary object is now (the frame shows the drag so far), in the frame's space.
    let now = (scene.world_matrix(primary.object)?.w_axis.truncate() - origin).as_vec3();
    let skip = |id: StableId| dragged(drag, scene, id);
    let mine: Vec<Vec3> = frame.items.iter().filter(|i| i.text.is_none() && skip(i.object)).flat_map(surface::corners).collect();
    if corner_key {
        let target = corner_under(frame, projector, pointer, &skip)?;
        let anchor = mine.iter().min_by(|a, b| a.distance_squared(target).total_cmp(&b.distance_squared(target))).copied().unwrap_or(now);
        let pivot = target - (anchor - now);
        return Some(gizmo::placed(drag, origin + pivot.as_dvec3() - start, None));
    }
    if !(snap.surface && drag.handle.free) {
        return None;
    }
    let local = (pointer - projector.rect.min) / projector.rect.size();
    let ray = frame.camera.ray(Vec2::new(local.x * 2.0 - 1.0, 1.0 - local.y * 2.0));
    let hit = surface::surface_hit(&frame.items, ray, &skip)?;
    // Turned so the object's up (as the drag started) follows the surface; its shape as it is now,
    // turned the same way, rests on the surface.
    let (_, start_rotation, _) = primary.world.to_scale_rotation_translation();
    let start_rotation = start_rotation.as_quat();
    let turn = snap.turn_to_surface.then(|| Quat::from_rotation_arc((start_rotation * Vec3::Y).normalize_or(Vec3::Y), hit.normal).to_axis_angle());
    let (_, now_rotation, _) = scene.world_matrix(primary.object)?.to_scale_rotation_translation();
    let rotation = turn.map_or(start_rotation, |(axis, angle)| Quat::from_axis_angle(axis, angle) * start_rotation);
    let change = rotation * now_rotation.as_quat().inverse();
    let lift = mine.iter().map(|c| -(change * (*c - now)).dot(hit.normal)).fold(0.0f32, f32::max);
    let pivot = hit.point + hit.normal * lift;
    Some(gizmo::placed(drag, origin + pivot.as_dvec3() - start, turn))
}

/// The Arrange menu: lines the selection up, or spaces it evenly, along an axis.
pub(crate) fn arrange_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let ids = editor.selection_roots();
    let enabled = ids.len() >= 2;
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(tl("Arrange"), |ui| {
            let t = theme::tokens(ui);
            for (axis, name) in [("x", "X"), ("y", "Y"), ("z", "Z")] {
                ui.label(egui::RichText::new(tf("Along {axis}", &[("axis", name)])).color(t.text_muted));
                ui.horizontal(|ui| {
                    // Each button's name says its axis too: the rows' buttons look alike.
                    let named = |response: egui::Response, label: &str| {
                        let name = tf("{action} on {axis}", &[("action", tl(label)), ("axis", name)]);
                        let enabled = response.enabled();
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
                        response
                    };
                    for (to, label) in [("min", "Align Lowest"), ("center", "Align Middles"), ("max", "Align Highest")] {
                        if named(ui.button(tl(label)), label).clicked() {
                            editor.dispatch("scene.object.align", &json!({ "ids": ids, "axis": axis, "to": to }), None);
                            ui.close();
                        }
                    }
                    let spread = named(ui.add_enabled(ids.len() >= 3, egui::Button::new(tl("Spread"))), "Spread")
                        .on_hover_text(tl("Move the objects between the first and the last so the gaps between them are the same"))
                        .on_disabled_hover_text(tl("Select three or more objects to spread"));
                    if spread.clicked() {
                        editor.dispatch("scene.object.spread", &json!({ "ids": ids, "axis": axis }), None);
                        ui.close();
                    }
                });
            }
        })
        .response
        .on_hover_text(tl("Align the selected objects by the boxes around their shapes, or spread them evenly"))
        .on_disabled_hover_text(tl("Select two or more objects to arrange"));
    });
}

/// The views the scene keeps.
fn saved_views(editor: &Editor) -> Vec<bayleaf_engine::scene::lighting::SavedView> {
    editor.session.scene().settings().views.clone()
}

/// Moves the view's camera to a saved view.
pub(crate) fn go_to(view: &mut SceneView, saved: &bayleaf_engine::scene::lighting::SavedView) {
    view.orbit =
        Orbit { target: DVec3::from(saved.target), yaw: saved.yaw.to_radians(), pitch: saved.pitch.to_radians(), distance: saved.distance, flat: saved.flat };
}

/// Keeps the view's camera with the scene under `name` (through `scene.view.save`).
pub(crate) fn save_view(view: &SceneView, editor: &mut Editor, name: &str) {
    let o = view.orbit;
    let range = bayleaf_engine::scene::lighting::VIEW_DISTANCE;
    let pitch = bayleaf_engine::scene::lighting::VIEW_PITCH;
    let params = json!({
        "name": name,
        "target": o.target.to_array(),
        "yaw": o.yaw.to_degrees().rem_euclid(360.0),
        "pitch": o.pitch.to_degrees().clamp(-pitch, pitch),
        "distance": o.distance.clamp(*range.start(), *range.end()),
        "flat": o.flat,
    });
    editor.dispatch("scene.view.save", &params, None);
}

/// Ctrl+1 to Ctrl+9, while the view has focus: go to the first nine saved views.
pub(crate) fn keys(view: &mut SceneView, editor: &Editor, ui: &egui::Ui) {
    const DIGITS: [egui::Key; 9] = [
        egui::Key::Num1,
        egui::Key::Num2,
        egui::Key::Num3,
        egui::Key::Num4,
        egui::Key::Num5,
        egui::Key::Num6,
        egui::Key::Num7,
        egui::Key::Num8,
        egui::Key::Num9,
    ];
    let views = saved_views(editor);
    for (n, key) in DIGITS.iter().enumerate() {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, *key)) {
            match views.get(n) {
                Some(saved) => {
                    go_to(view, saved);
                    view.say(tf("Went to view {name}", &[("name", &saved.name)]), ui.input(|i| i.time));
                }
                None => view.say(tf("No view {number} kept: Views > Save View keeps one", &[("number", &(n + 1).to_string())]), ui.input(|i| i.time)),
            }
        }
    }
}

/// The Views menu: go to a view the scene keeps, keep the view's camera under a name, or forget one.
pub(crate) fn views_menu(ui: &mut egui::Ui, view: &mut SceneView, editor: &mut Editor) {
    ui.menu_button(tl("Views"), |ui| {
        let views = saved_views(editor);
        if views.is_empty() {
            ui.label(egui::RichText::new(tl("No views kept yet")).weak());
        }
        let mut forget = None;
        for (n, saved) in views.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut button = egui::Button::new(&saved.name);
                if n < 9 {
                    button = button.shortcut_text(format!("Ctrl+{}", n + 1));
                }
                if ui.add(button).on_hover_text(tl("Move the view's camera here")).clicked() {
                    go_to(view, saved);
                    ui.close();
                }
                let delete = ui.small_button("×").on_hover_text(tf("Forget {name}", &[("name", &saved.name)]));
                let name = tf("Forget {name}", &[("name", &saved.name)]);
                delete.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if delete.clicked() {
                    forget = Some(saved.name.clone());
                }
            });
        }
        if let Some(name) = forget {
            editor.dispatch("scene.view.delete", &json!({ "name": name }), None);
        }
        ui.separator();
        let id = egui::Id::unique("bayleaf saved view name");
        let mut name: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let mut save = false;
        ui.horizontal(|ui| {
            let label = ui.label(tl("Name"));
            let field = ui
                .add(egui::TextEdit::singleline(&mut name).char_limit(bayleaf_engine::scene::lighting::MAX_VIEW_NAME).desired_width(140.0))
                .labelled_by(label.id);
            save |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            save |= ui
                .add_enabled(!name.trim().is_empty(), egui::Button::new(tl("Save View")))
                .on_hover_text(tl("Keep the view's camera with the scene under this name; a view of the same name is replaced"))
                .clicked();
        });
        if save && !name.trim().is_empty() {
            save_view(view, editor, name.trim());
            name.clear();
        }
        ui.data_mut(|d| d.insert_temp(id, name));
    })
    .response
    .on_hover_text(tl("Scene view cameras kept with the scene: Ctrl+1 to Ctrl+9 go to the first nine"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bayleaf_core::math::DMat4;
    use bayleaf_engine::scene::Scene;
    use bayleaf_engine::scene::components::Transform;

    fn cube(scene: &mut Scene, position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]) -> StableId {
        let id = scene.create_object(None, "Cube").unwrap();
        scene.add_component(id, "mesh").unwrap();
        scene.set_component(id, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5})).unwrap();
        scene.set_component(id, "transform", json!({"position": position, "rotation": rotation, "scale": scale})).unwrap();
        id
    }

    /// The frame and projector of a view from `eye` at the origin, and a drag of `id` by `handle`.
    fn setup(scene: &Scene, eye: Vec3, id: StableId, handle: gizmo::Handle) -> (Frame, Projector<'static>, Drag) {
        let options = bayleaf_render::FrameOptions {
            show_grid: false,
            selected: None,
            time: 0.0,
            shadows: bayleaf_render::ShadowSettings::DEFAULT,
            effects: bayleaf_render::Effects::DEFAULT,
        };
        let frame = bayleaf_render::extract(scene, bayleaf_render::CameraView::look_at(eye, Vec3::ZERO, 50.0, 1.0), options);
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let projector = Projector { view_proj: frame.camera.view_proj(), rect, eye: frame.camera.position, origin: frame.camera.origin, depth: None };
        let start =
            gizmo::Start { object: id, local: scene.get::<Transform>(id).unwrap().clone(), world: scene.world_matrix(id).unwrap(), parent: DMat4::IDENTITY };
        let drag = Drag { handle, objects: vec![start], start: egui::pos2(200.0, 200.0) };
        (frame, projector, drag)
    }

    fn on_screen(projector: &Projector, frame: &Frame, world: Vec3) -> egui::Pos2 {
        projector.project(world - frame.camera.origin.as_vec3()).unwrap()
    }

    #[test]
    fn with_v_held_the_nearest_corner_lands_on_the_corner_under_the_pointer() {
        let mut scene = Scene::new();
        cube(&mut scene, [0.0; 3], [0.0; 3], [1.0; 3]);
        let mover = cube(&mut scene, [3.0, 0.0, 0.0], [0.0; 3], [1.0; 3]);
        let (frame, projector, drag) = setup(&scene, Vec3::new(1.0, 2.0, 10.0), mover, gizmo::Handle::new(gizmo::Tool::Move, 0));
        let pointer = on_screen(&projector, &frame, Vec3::new(0.5, 0.5, 0.5)) + egui::vec2(3.0, -2.0);
        let moved = snapped_move(&frame, &projector, &drag, pointer, true, SnapSteps::default(), &scene).unwrap();
        let at = moved[0].1.position;
        // Its corner (2.5, 0.5, 0.5), the nearest to the other cube's (0.5, 0.5, 0.5), is on it.
        assert!((at[0] - 1.0).abs() < 1e-3 && at[1].abs() < 1e-3 && at[2].abs() < 1e-3, "{at:?}");
        let far = egui::pos2(5.0, 5.0);
        assert!(snapped_move(&frame, &projector, &drag, far, true, SnapSteps::default(), &scene).is_none(), "no corner within reach");
        assert!(snapped_move(&frame, &projector, &drag, pointer, false, SnapSteps::default(), &scene).is_none(), "without V it moves as the pointer says");
    }

    #[test]
    fn with_snap_to_surfaces_the_middle_dot_lays_the_object_on_the_surface_and_turns_it_to_it() {
        let mut scene = Scene::new();
        cube(&mut scene, [0.0; 3], [0.0, 0.0, 30.0], [10.0, 1.0, 10.0]);
        let mover = cube(&mut scene, [0.0, 6.0, 0.0], [0.0; 3], [1.0; 3]);
        let (frame, projector, drag) = setup(&scene, Vec3::new(0.0, 10.0, 10.0), mover, gizmo::Handle::free());
        let normal = Vec3::new(-30f32.to_radians().sin(), 30f32.to_radians().cos(), 0.0);
        let on_top = normal * 0.5 + Vec3::new(normal.y, -normal.x, 0.0) * 1.0;
        let pointer = on_screen(&projector, &frame, on_top);
        let snap = SnapSteps { surface: true, turn_to_surface: true, ..SnapSteps::default() };
        let moved = snapped_move(&frame, &projector, &drag, pointer, false, snap, &scene).unwrap();
        let t = &moved[0].1;
        let at = DVec3::from(t.position).as_vec3();
        // Turned so its up is the slope's, and standing on it: its middle half a unit above.
        assert!((t.rotation[2] - 30.0).abs() < 0.5 && t.rotation[0].abs() < 0.5, "{:?}", t.rotation);
        assert!(((at - on_top).dot(normal) - 0.5).abs() < 1e-2 && (at - on_top - normal * 0.5).length() < 1e-2, "{at:?}");
        // Without turning, its lowest corner rests on the slope instead.
        let level = SnapSteps { turn_to_surface: false, ..snap };
        let moved = snapped_move(&frame, &projector, &drag, pointer, false, level, &scene).unwrap();
        assert_eq!(moved[0].1.rotation, [0.0; 3]);
        let lift = (DVec3::from(moved[0].1.position).as_vec3() - on_top).dot(normal);
        assert!(lift > 0.55 && lift < 0.71, "a turned cube's corner reaches further than its face: {lift}");
        // An arrow does not lay it on surfaces.
        let (_, _, arrow) = setup(&scene, Vec3::new(0.0, 10.0, 10.0), mover, gizmo::Handle::new(gizmo::Tool::Move, 1));
        assert!(snapped_move(&frame, &projector, &arrow, pointer, false, snap, &scene).is_none());
    }

    #[test]
    fn a_saved_view_puts_the_camera_back_where_it_was() {
        let orbit = Orbit { target: DVec3::new(3.0, 1.0, -2.0), yaw: 1.2, pitch: 0.3, distance: 7.5, flat: false };
        let saved = bayleaf_engine::scene::lighting::SavedView {
            name: "A".into(),
            target: orbit.target.to_array(),
            yaw: orbit.yaw.to_degrees(),
            pitch: orbit.pitch.to_degrees(),
            distance: orbit.distance,
            flat: false,
        };
        let mut view = SceneView::new();
        go_to(&mut view, &saved);
        assert!((view.orbit.eye() - orbit.eye()).length() < 1e-4, "the same eye");
        // The engine's camera for the view (what scene.render looks through) stands there too.
        let camera = bayleaf_engine::view_camera(&saved, 1.0);
        assert!((camera.eye() - orbit.eye()).length() < 1e-3, "scene.render sees what the view saw: {:?} {:?}", camera.eye(), orbit.eye());
    }
}

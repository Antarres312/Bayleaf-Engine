//! Selecting by a rectangle in the Scene view: a left drag, started off a handle, draws one, and
//! releasing the button selects every object whose drawn shape (or camera and light icon) lies
//! inside it, the nearest becoming the primary object. With Shift too it adds to the selection.
//! Escape drops the rectangle. Each object counts by its own shapes, so children are selected for
//! themselves, not through their parent.

use std::collections::HashMap;

use bayleaf_core::StableId;
use bayleaf_core::math::Vec3;
use egui::{Pos2, Rect};

use crate::Editor;
use crate::gizmo::Projector;
use crate::theme;

/// A rectangle being drawn: where the drag started, and whether it adds to the selection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AreaDrag {
    from: Pos2,
    adds: bool,
}

/// Starts, draws and finishes a rectangle selection. `icons` are the camera and light icons, by
/// object, where they show; `blocked` while the press is on a handle or grip. Alt leaves the drag
/// to orbit the view.
/// Returns how many objects a finished rectangle selected.
pub(crate) fn update(
    drag: &mut Option<AreaDrag>,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    (projector, frame): (&Projector, &bayleaf_render::Frame),
    icons: &[(StableId, Pos2)],
    blocked: bool,
) -> Option<usize> {
    let modifiers = ui.input(|i| i.modifiers);
    if drag.is_none()
        && !blocked
        && !modifiers.alt
        && response.drag_started_by(egui::PointerButton::Primary)
        && let Some(from) = ui.input(|i| i.pointer.press_origin())
    {
        *drag = Some(AreaDrag { from, adds: modifiers.shift });
    }
    let current = (*drag)?;
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *drag = None;
        return None;
    }
    let to = response.interact_pointer_pos().or_else(|| response.hover_pos()).unwrap_or(current.from);
    let area = Rect::from_two_pos(current.from, to);
    if response.dragged() {
        let t = theme::tokens(ui);
        let painter = ui.painter_at(response.rect);
        painter.rect_filled(area, 0.0, t.accent.gamma_multiply(0.15));
        painter.rect_stroke(area, 0.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
        return None;
    }
    *drag = None;
    // A press that barely moved is a click, which the click handles.
    if area.width().max(area.height()) < 5.0 {
        return None;
    }
    let found = inside(area, projector, frame, icons, editor);
    if !current.adds {
        editor.select_only(None);
    }
    for id in &found {
        editor.add_to_selection(*id);
    }
    Some(found.len())
}

/// The objects whose every drawn shape lies inside `area` on screen, and the icons inside it,
/// nearest the camera first.
fn inside(area: Rect, projector: &Projector, frame: &bayleaf_render::Frame, icons: &[(StableId, Pos2)], editor: &Editor) -> Vec<StableId> {
    // Each object's shapes: whether all are inside, and how near the nearest is.
    let mut shapes: HashMap<StableId, (bool, f32)> = HashMap::new();
    for item in &frame.items {
        let (min, max) = item.local_bounds();
        let corners = (0..8).map(|i| Vec3::new([min.x, max.x][i & 1], [min.y, max.y][(i >> 1) & 1], [min.z, max.z][(i >> 2) & 1]));
        let within = corners.map(|c| projector.project(item.model.transform_point3(c))).all(|p| p.is_some_and(|p| area.contains(p)));
        let distance = item.model.w_axis.truncate().distance(projector.eye);
        let entry = shapes.entry(item.object).or_insert((true, f32::INFINITY));
        *entry = (entry.0 && within, entry.1.min(distance));
    }
    let scene = editor.session.scene();
    for (id, center) in icons {
        if area.contains(*center) {
            let distance = scene.world_matrix(*id).map_or(f32::INFINITY, |world| projector.relative(world).w_axis.truncate().distance(projector.eye));
            let entry = shapes.entry(*id).or_insert((true, f32::INFINITY));
            entry.1 = entry.1.min(distance);
        }
    }
    let mut found: Vec<(StableId, f32)> = shapes.into_iter().filter(|(_, (all, _))| *all).map(|(id, (_, near))| (id, near)).collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.to_hex().cmp(&b.0.to_hex())));
    found.into_iter().map(|(id, _)| id).collect()
}

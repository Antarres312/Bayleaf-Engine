//! Border grips for a sprite cut in nine: with the Bounds tool in the 2D view, the selected
//! Sprite's four borders show as lines across it, where its corners end and its edges begin.
//! Dragging a line moves that border, in the image's pixels by the Slices' pixels per unit, up to
//! the opposite one; each drag changes the Sprite through `scene.component.set`, as one undo step.
//! The Sprite card's Slices fields do the same by keyboard.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, Vec3};
use bayleaf_engine::scene::components::{MAX_SLICE, Slices, Sprite};
use egui::{Pos2, Stroke};

use crate::Editor;
use crate::gizmo::Projector;
use crate::scene_view::SceneView;
use crate::theme;

/// One of a sprite's four borders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];
}

/// A border line being dragged.
#[derive(Clone, Debug)]
pub(crate) struct SliceDrag {
    object: StableId,
    side: Side,
}

/// How near the pointer must be to a border line to take it, in points.
const REACH: f32 = 6.0;

/// The borders' scale: the share of their size they are drawn at, less than 1 when the borders
/// across are wider than the sprite (they shrink alike, as the sprite shader draws them).
fn shrink(slices: &Slices, size: [f32; 2]) -> f32 {
    let ppu = slices.pixels_per_unit.max(f32::EPSILON);
    let across = [(slices.left + slices.right) / ppu, (slices.top + slices.bottom) / ppu];
    let mut k = 1.0f32;
    for (need, have) in across.into_iter().zip(size) {
        if need > have.abs() && need > 0.0 {
            k = k.min(have.abs() / need);
        }
    }
    k
}

/// Where border `side` lies across a sprite `size` wide and high, centred on its object: an X for
/// left and right, a Y for top and bottom, in the object's own space.
pub(crate) fn line(slices: &Slices, size: [f32; 2], side: Side) -> f32 {
    let ppu = slices.pixels_per_unit.max(f32::EPSILON);
    let k = shrink(slices, size);
    let [w, h] = size.map(|s| s.abs() / 2.0);
    match side {
        Side::Left => -w + slices.left / ppu * k,
        Side::Right => w - slices.right / ppu * k,
        Side::Top => h - slices.top / ppu * k,
        Side::Bottom => -h + slices.bottom / ppu * k,
    }
}

/// `slices` with border `side` moved to `at` (an X or a Y in the object's own space), in whole
/// pixels, from 0 to where it meets the opposite border.
pub(crate) fn dragged(slices: &Slices, size: [f32; 2], side: Side, at: f32) -> Slices {
    let ppu = slices.pixels_per_unit.max(f32::EPSILON);
    let [w, h] = size.map(|s| s.abs() / 2.0);
    let (from_edge, room, other) = match side {
        Side::Left => (at + w, 2.0 * w * ppu, slices.right),
        Side::Right => (w - at, 2.0 * w * ppu, slices.left),
        Side::Top => (h - at, 2.0 * h * ppu, slices.bottom),
        Side::Bottom => (at + h, 2.0 * h * ppu, slices.top),
    };
    let most = (room - other).clamp(0.0, MAX_SLICE);
    let pixels = (from_edge * ppu).round().clamp(0.0, most);
    let mut moved = *slices;
    match side {
        Side::Left => moved.left = pixels,
        Side::Right => moved.right = pixels,
        Side::Top => moved.top = pixels,
        Side::Bottom => moved.bottom = pixels,
    }
    moved
}

/// The selected Sprite cut in nine, when the Bounds tool is chosen in the 2D view outside play.
pub(crate) fn target(view: &SceneView, editor: &Editor) -> Option<(StableId, Sprite, DMat4)> {
    if editor.session.is_playing() || !view.orbit.flat || crate::scene_tools::current(view, editor) != crate::scene_tools::Tool::Bounds {
        return None;
    }
    let id = editor.selected?;
    let scene = editor.session.scene();
    let sprite = scene.get::<Sprite>(id).filter(|s| s.slices.cut())?.clone();
    Some((id, sprite, scene.world_matrix(id)?))
}

/// The ends of border `side`'s line, in the object's own space.
fn ends(sprite: &Sprite, side: Side) -> [Vec3; 2] {
    let at = line(&sprite.slices, sprite.size, side);
    let [w, h] = sprite.size.map(|s| s.abs() / 2.0);
    match side {
        Side::Left | Side::Right => [Vec3::new(at, -h, 0.0), Vec3::new(at, h, 0.0)],
        Side::Top | Side::Bottom => [Vec3::new(-w, at, 0.0), Vec3::new(w, at, 0.0)],
    }
}

/// The border line under `pointer`, the nearest within reach.
fn side_at(projector: &Projector, world: DMat4, sprite: &Sprite, pointer: Pos2) -> Option<Side> {
    let m = projector.relative(world);
    Side::ALL
        .into_iter()
        .filter_map(|side| {
            let [a, b] = ends(sprite, side).map(|p| projector.project(m.transform_point3(p)));
            let (a, b) = (a?, b?);
            let along = b - a;
            let t = ((pointer - a).dot(along) / along.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
            Some((side, (a + along * t).distance(pointer)))
        })
        .filter(|(_, d)| *d <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(side, _)| side)
}

/// Where `pointer` meets the sprite's plane, in the object's own space.
fn on_sprite(projector: &Projector, world: DMat4, pointer: Pos2) -> Option<Vec3> {
    let m = projector.relative(world);
    let normal = m.transform_vector3(Vec3::X).cross(m.transform_vector3(Vec3::Y)).normalize_or_zero();
    if normal == Vec3::ZERO {
        return None;
    }
    let local = m.inverse().transform_point3(projector.on_plane(pointer, m.transform_point3(Vec3::ZERO), normal)?);
    local.is_finite().then_some(local)
}

/// The border lines of the selected Sprite; dragging one moves that border, as one undo step.
/// Returns whether a line is held or under the pointer, so the view neither moves nor selects and
/// the Bounds tool's own grips wait.
pub(crate) fn edit(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &Projector,
    (id, sprite, world): (StableId, Sprite, DMat4),
) -> bool {
    let pointer = if response.drag_started() { ui.input(|i| i.pointer.press_origin()) } else { response.hover_pos() };
    let near = pointer.and_then(|p| side_at(projector, world, &sprite, p));
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(side) = near
    {
        view.slice_drag = Some(SliceDrag { object: id, side });
    }
    if let Some(drag) = view.slice_drag.clone() {
        if let Some(pointer) = response.interact_pointer_pos().or_else(|| response.hover_pos())
            && drag.object == id
            && let Some(at) = on_sprite(projector, world, pointer)
        {
            let along = if matches!(drag.side, Side::Left | Side::Right) { at.x } else { at.y };
            let slices = dragged(&sprite.slices, sprite.size, drag.side, along);
            if slices != sprite.slices {
                let mut value = sprite.clone();
                value.slices = slices;
                let key = format!("slices {}", editor.gesture);
                editor.dispatch("scene.component.set", &serde_json::json!({ "id": id, "component": "sprite", "value": value }), Some(&key));
            }
        }
        if !response.dragged() {
            view.slice_drag = None;
            editor.gesture += 1;
        }
    }
    let lit = view.slice_drag.as_ref().map(|d| d.side).or(near);
    paint(ui, response.rect, projector, editor, id, lit);
    if let Some(side) = lit {
        ui.ctx().set_cursor_icon(if matches!(side, Side::Left | Side::Right) { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
    }
    view.slice_drag.is_some() || near.is_some()
}

/// The border lines where the sprite is now, dashed so they read apart from the Bounds outline;
/// `lit` is the one held or under the pointer.
fn paint(ui: &egui::Ui, clip: egui::Rect, projector: &Projector, editor: &Editor, id: StableId, lit: Option<Side>) {
    let scene = editor.session.scene();
    let (Some(world), Some(sprite)) = (scene.world_matrix(id), scene.get::<Sprite>(id)) else { return };
    let m = projector.relative(world);
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(clip);
    for side in Side::ALL {
        let [a, b] = ends(sprite, side).map(|p| m.transform_point3(p));
        let on = lit == Some(side);
        let stroke = Stroke::new(if on { 2.5 } else { 1.5 }, if on { t.accent } else { t.axis_x });
        if on {
            // The line held or under the pointer shows whole.
            if let (Some(a), Some(b)) = (projector.project(a), projector.project(b)) {
                painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 6.0, 4.0));
            }
        } else {
            crate::overlay::dashed(&painter, projector, (a, b), stroke, (6.0, 4.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut() -> Slices {
        Slices { left: 10.0, right: 20.0, top: 5.0, bottom: 0.0, pixels_per_unit: 10.0, tile: false }
    }

    #[test]
    fn border_lines_stand_where_the_corners_end_and_shrink_alike_on_a_small_sprite() {
        let size = [10.0, 4.0];
        assert_eq!(line(&cut(), size, Side::Left), -4.0, "10 pixels at 10 a unit in from the left edge at -5");
        assert_eq!(line(&cut(), size, Side::Right), 3.0);
        assert_eq!(line(&cut(), size, Side::Top), 1.5);
        assert_eq!(line(&cut(), size, Side::Bottom), -2.0, "no border: the edge itself");
        // 3 units of borders across a sprite 1.5 wide: both drawn at half their size.
        let small = [1.5, 4.0];
        assert!((line(&cut(), small, Side::Left) - (-0.25)).abs() < 1e-6);
        assert!(line(&cut(), small, Side::Left) <= line(&cut(), small, Side::Right), "they never cross");
    }

    #[test]
    fn dragging_a_border_sets_it_in_whole_pixels_up_to_the_opposite_one() {
        let size = [10.0, 4.0];
        let moved = dragged(&cut(), size, Side::Left, -2.04);
        assert_eq!(moved.left, 30.0, "2.96 units from the left edge at 10 pixels a unit");
        assert_eq!((moved.right, moved.top, moved.bottom), (20.0, 5.0, 0.0), "the others stay");
        assert_eq!(dragged(&cut(), size, Side::Left, 9.0).left, 80.0, "no farther than the right border");
        assert_eq!(dragged(&cut(), size, Side::Right, 7.0).right, 0.0, "past its own edge it is 0");
        assert_eq!(dragged(&cut(), size, Side::Bottom, -1.0).bottom, 10.0);
        // Where the line is drawn is where it is dragged to.
        let back = dragged(&cut(), size, Side::Top, line(&cut(), size, Side::Top));
        assert_eq!(back, cut());
    }
}

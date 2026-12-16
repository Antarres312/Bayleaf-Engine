//! The Bounds tool: grips on the selected object's bounds, on the edges and corners of one face.
//! Dragging an edge or corner sizes the object from the opposite side (Alt sizes it from its
//! centre, and with Scale's proportions linked every axis follows); dragging inside the face moves
//! it. Shift makes the pointer go in the snap distance, Ctrl and Shift in a tenth of it. In the 2D view
//! the face is the object's XY plane; in 3D it is the face of its box toward the view. Each drag
//! changes the Transform through `scene.component.set`, as one undo step.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DQuat, DVec3, EulerRot, Mat4, Vec3};
use bayleaf_engine::scene::components::Transform;
use egui::{Pos2, Rect, Stroke, vec2};

use crate::Editor;
use crate::gizmo::Projector;
use crate::scene_view::SceneView;
use crate::theme;

/// The face of an object's box the tool works on, in the object's own space before its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Face {
    /// The two axes along the face (0 = X, 1 = Y, 2 = Z), and the one it faces.
    pub axes: [usize; 2],
    pub normal: usize,
    /// Where the face is along its normal.
    pub depth: f32,
    pub min: Vec3,
    pub max: Vec3,
}

impl Face {
    /// The face of the box `min`..`max` the tool uses: the XY plane when `flat`, else the face
    /// whose normal points most toward `to_eye` (in the object's own space).
    pub fn toward(min: Vec3, max: Vec3, to_eye: Vec3, flat: bool) -> Self {
        let normal = if flat { 2 } else { (0..3).max_by(|a, b| to_eye[*a].abs().total_cmp(&to_eye[*b].abs())).unwrap_or(2) };
        let axes = match normal {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        };
        let depth = if flat {
            (min[2] + max[2]) * 0.5
        } else if to_eye[normal] >= 0.0 {
            max[normal]
        } else {
            min[normal]
        };
        Self { axes, normal, depth, min, max }
    }

    /// The point of the face at `grip`: -1 for the low side of an axis, 1 for the high one, 0 between.
    pub fn point(&self, grip: Grip) -> Vec3 {
        let mut p = Vec3::ZERO;
        for (axis, g) in self.axes.into_iter().zip([grip.x, grip.y]) {
            p[axis] = match g {
                ..=-1 => self.min[axis],
                0 => (self.min[axis] + self.max[axis]) * 0.5,
                1.. => self.max[axis],
            };
        }
        p[self.normal] = self.depth;
        p
    }
}

/// A grip: -1, 0 or 1 along each of the face's two axes. Both 0 is the face's inside, which moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grip {
    pub x: i8,
    pub y: i8,
}

impl Grip {
    pub const INSIDE: Grip = Grip { x: 0, y: 0 };

    /// The eight grips: four corners and four edges.
    fn all() -> impl Iterator<Item = Grip> {
        (-1..=1).flat_map(|x| (-1..=1).map(move |y| Grip { x, y })).filter(|g| *g != Grip::INSIDE)
    }
}

/// How the pointer sizes the object.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sizing {
    /// Scale's proportions linked: every axis by the same factor.
    pub keep_proportions: bool,
    /// Alt: the centre stays and both sides move.
    pub from_centre: bool,
    /// Shift: the pointer's way from where it was pressed goes in steps of this many scene units
    /// along each of the face's axes, so edges and moves go by whole steps.
    pub snap: Option<f32>,
}

/// `to` moved so that its way from `from` along each of `face`'s axes is whole steps of `step`
/// scene units (the object's own units times its `scale`).
fn stepped(face: &Face, scale: Vec3, from: Vec3, to: Vec3, step: f32) -> Vec3 {
    let mut snapped = to;
    for axis in face.axes {
        let size = scale[axis].abs();
        if size > f32::EPSILON {
            let way = (to[axis] - from[axis]) * size;
            snapped[axis] = from[axis] + (way / step).round() * step / size;
        }
    }
    snapped
}

/// The smallest a side is sized down to, as a share of its size when the drag began.
const SMALLEST: f32 = 0.01;

/// `start` with `grip` of `face` dragged from `from` to `to` (both in the object's own space before
/// its scale, as it was when the drag began). An edge or corner sizes the object and moves it so
/// the opposite side (or with `from_centre` the centre) stays where it was; the inside moves it.
pub(crate) fn dragged(start: &Transform, face: &Face, grip: Grip, from: Vec3, to: Vec3, sizing: Sizing) -> Transform {
    let rotation = {
        let [rx, ry, rz] = start.rotation.map(|d| f64::from(d).to_radians());
        DQuat::from_euler(EulerRot::XYZ, rx, ry, rz)
    };
    let scale = DVec3::from(start.scale.map(f64::from));
    let to = match sizing.snap {
        Some(step) if step > 0.0 => stepped(face, scale.as_vec3(), from, to, step),
        _ => to,
    };
    let mut moved = start.clone();
    if grip == Grip::INSIDE {
        let by = rotation * (scale * (to - from).as_dvec3());
        moved.position = (DVec3::from(start.position) + by).to_array();
        return moved;
    }
    // How much each of the face's axes grows, from where the pointer is.
    let mut factor = Vec3::ONE;
    for (axis, g) in face.axes.into_iter().zip([grip.x, grip.y]) {
        let (lo, hi) = (face.min[axis], face.max[axis]);
        let length = hi - lo;
        if g == 0 || length <= f32::EPSILON {
            continue;
        }
        let sign = f32::from(g.signum());
        let now = if sizing.from_centre { 2.0 * sign * (to[axis] - (lo + hi) * 0.5) } else { sign * (to[axis] - if g > 0 { lo } else { hi }) };
        factor[axis] = (now / length).max(SMALLEST);
    }
    if sizing.keep_proportions {
        // The axis that changed most leads; the others follow it.
        let lead = face.axes.into_iter().map(|a| factor[a]).max_by(|a, b| (a.ln().abs()).total_cmp(&b.ln().abs())).unwrap_or(1.0);
        factor = Vec3::splat(lead);
    }
    // The point that stays: the opposite side of each dragged axis, else the middle.
    let mut anchor = (face.min + face.max) * 0.5;
    if !sizing.from_centre {
        for (axis, g) in face.axes.into_iter().zip([grip.x, grip.y]) {
            if g > 0 {
                anchor[axis] = face.min[axis];
            } else if g < 0 {
                anchor[axis] = face.max[axis];
            }
        }
    }
    let new_scale = scale * factor.as_dvec3();
    let anchor = anchor.as_dvec3();
    moved.scale = new_scale.as_vec3().to_array();
    moved.position = (DVec3::from(start.position) + rotation * (scale * anchor - new_scale * anchor)).to_array();
    moved
}

/// The box around the object's drawn shapes in its own space before its scale; a unit box for an
/// object that draws nothing. `None` when the object is scaled flat to nothing.
pub(crate) fn local_box(frame: &bayleaf_render::Frame, id: StableId, relative_world: Mat4) -> Option<(Vec3, Vec3)> {
    let inverse = relative_world.inverse();
    if !inverse.is_finite() {
        return None;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for item in frame.items.iter().filter(|i| i.object == id) {
        let (lo, hi) = item.local_bounds();
        for i in 0..8 {
            let corner = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
            let p = inverse.transform_point3(item.model.transform_point3(corner));
            min = min.min(p);
            max = max.max(p);
        }
    }
    if min.is_finite() && max.is_finite() { Some((min, max)) } else { Some((Vec3::splat(-0.5), Vec3::splat(0.5))) }
}

/// A grip being dragged.
#[derive(Clone, Debug)]
pub(crate) struct BoundsDrag {
    object: StableId,
    grip: Grip,
    face: Face,
    start: Transform,
    world: DMat4,
    /// Where the pointer was pressed, on the face's plane in the object's own space.
    from: Vec3,
}

/// How near the pointer must be to a grip to take it, in points.
const GRIP_REACH: f32 = 9.0;

/// Where `pointer` meets the plane of `face`, in the object's own space.
fn on_face(projector: &Projector, world: DMat4, face: &Face, pointer: Pos2) -> Option<Vec3> {
    let m = projector.relative(world);
    let at = m.transform_point3(face.point(Grip::INSIDE));
    let normal = m.transform_vector3(Vec3::AXES[face.axes[0]]).cross(m.transform_vector3(Vec3::AXES[face.axes[1]])).normalize_or_zero();
    if normal == Vec3::ZERO {
        return None;
    }
    let local = m.inverse().transform_point3(projector.on_plane(pointer, at, normal)?);
    local.is_finite().then_some(local)
}

/// The grip under `pointer`: the nearest edge or corner, else the inside of the face.
fn grip_at(projector: &Projector, world: DMat4, face: &Face, pointer: Pos2) -> Option<Grip> {
    let m = projector.relative(world);
    let near = Grip::all()
        .filter_map(|g| Some((g, projector.project(m.transform_point3(face.point(g)))?)))
        .filter(|(_, at)| at.distance(pointer) <= GRIP_REACH)
        .min_by(|a, b| a.1.distance(pointer).total_cmp(&b.1.distance(pointer)));
    if let Some((grip, _)) = near {
        return Some(grip);
    }
    let corners: Vec<Pos2> = [(-1, -1), (1, -1), (1, 1), (-1, 1)]
        .into_iter()
        .map(|(x, y)| projector.project(m.transform_point3(face.point(Grip { x, y }))))
        .collect::<Option<_>>()?;
    inside(&corners, pointer).then_some(Grip::INSIDE)
}

/// Whether `p` is inside the polygon `corners` (in order around it).
fn inside(corners: &[Pos2], p: Pos2) -> bool {
    let mut odd = false;
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

/// The face of the selected object the tool shows, with its world matrix and Transform.
pub(crate) fn target(view: &SceneView, editor: &Editor, frame: &bayleaf_render::Frame, projector: &Projector) -> Option<(StableId, Face, DMat4, Transform)> {
    if editor.session.is_playing() || crate::scene_tools::current(view, editor) != crate::scene_tools::Tool::Bounds {
        return None;
    }
    let id = editor.selected?;
    let scene = editor.session.scene();
    let world = scene.world_matrix(id)?;
    let local = scene.get::<Transform>(id)?.clone();
    // While a grip is held the face stays the one it began on.
    if let Some(drag) = view.bounds_drag.as_ref().filter(|d| d.object == id) {
        return Some((id, drag.face, world, local));
    }
    let m = projector.relative(world);
    let (min, max) = local_box(frame, id, m)?;
    let centre = m.transform_point3((min + max) * 0.5);
    let to_eye = m.inverse().transform_vector3(projector.eye - centre);
    Some((id, Face::toward(min, max, to_eye, view.orbit.flat), world, local))
}

/// The grips on the selected object's face; dragging one sizes or moves the object, as one undo
/// step. Returns whether a grip or the face is held or under the pointer, so the view neither moves
/// nor selects.
pub(crate) fn edit(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &Projector,
    (id, face, world, local): (StableId, Face, DMat4, Transform),
) -> bool {
    let pointer = if response.drag_started() { ui.input(|i| i.pointer.press_origin()) } else { response.hover_pos() };
    let near = pointer.and_then(|p| grip_at(projector, world, &face, p));
    if response.drag_started_by(egui::PointerButton::Primary)
        && let (Some(grip), Some(press)) = (near, pointer)
        && let Some(from) = on_face(projector, world, &face, press)
    {
        view.bounds_drag = Some(BoundsDrag { object: id, grip, face, start: local.clone(), world, from });
    }
    if let Some(drag) = view.bounds_drag.clone() {
        if let Some(pointer) = response.interact_pointer_pos().or_else(|| response.hover_pos())
            && drag.object == id
            && let Some(to) = on_face(projector, drag.world, &drag.face, pointer)
        {
            let snap = editor.personalization.snap.held(ui.input(|i| i.modifiers)).map(|s| s.distance);
            let sizing = Sizing { keep_proportions: editor.personalization.link_scale, from_centre: ui.input(|i| i.modifiers.alt), snap };
            let moved = dragged(&drag.start, &drag.face, drag.grip, drag.from, to, sizing);
            if moved != local && moved.is_finite() {
                let key = format!("bounds {}", editor.gesture);
                editor.dispatch("scene.component.set", &serde_json::json!({ "id": id, "component": "transform", "value": moved }), Some(&key));
            }
        }
        if !response.dragged() {
            view.bounds_drag = None;
            editor.gesture += 1;
        }
    }
    paint(ui, response.rect, projector, editor, id, &face, view.bounds_drag.as_ref().map(|d| d.grip).or(near));
    if near == Some(Grip::INSIDE) || view.bounds_drag.as_ref().is_some_and(|d| d.grip == Grip::INSIDE) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
    }
    view.bounds_drag.is_some() || near.is_some()
}

/// The face's outline and grips, where the object is now; `lit` is the grip held or under the pointer.
fn paint(ui: &egui::Ui, clip: Rect, projector: &Projector, editor: &Editor, id: StableId, face: &Face, lit: Option<Grip>) {
    let Some(world) = editor.session.scene().world_matrix(id) else { return };
    let m = projector.relative(world);
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(clip);
    let world_at = |g: Grip| m.transform_point3(face.point(g));
    let mut outline: Vec<Vec3> = [(-1, -1), (1, -1), (1, 1), (-1, 1), (-1, -1)].into_iter().map(|(x, y)| world_at(Grip { x, y })).collect();
    if lit == Some(Grip::INSIDE) {
        // The face held or under the pointer shows whole.
        let corners: Option<Vec<Pos2>> = outline.drain(..).map(|p| projector.project(p)).collect();
        if let Some(corners) = corners {
            painter.add(egui::Shape::line(corners, Stroke::new(1.5, t.accent)));
        }
    } else {
        crate::overlay::path(&painter, projector, &outline, Stroke::new(1.5, t.axis_y));
    }
    for grip in Grip::all() {
        let Some(p) = projector.project(world_at(grip)) else { continue };
        let on = lit == Some(grip);
        let size = if on { 10.0 } else { 8.0 };
        // A grip behind a surface is hollow and fainter, unless it is held or under the pointer.
        let hidden = crate::overlay::hidden_mark(projector, world_at(grip), on);
        let (fill, edge) = if hidden {
            crate::overlay::mark(t.axis_y, Stroke::new(1.5, t.axis_y), true)
        } else {
            (if on { t.accent } else { t.panel }, Stroke::new(1.5, if on { t.backdrop } else { t.axis_y }))
        };
        painter.rect(Rect::from_center_size(p, vec2(size, size)), 1.0, fill, edge, egui::StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_of(t: &Transform, p: Vec3) -> DVec3 {
        t.matrix().transform_point3(p.as_dvec3())
    }

    fn square() -> Face {
        Face::toward(Vec3::splat(-0.5), Vec3::splat(0.5), Vec3::Z, true)
    }

    #[test]
    fn an_edge_sizes_the_object_from_the_opposite_side() {
        let start = Transform { position: [3.0, 1.0, 0.0], rotation: [0.0, 0.0, 30.0], scale: [2.0, 1.0, 1.0] };
        let face = square();
        let right = Grip { x: 1, y: 0 };
        let moved = dragged(&start, &face, right, face.point(right), Vec3::new(1.5, 0.2, 0.0), Sizing::default());
        let left = Vec3::new(-0.5, 0.0, 0.0);
        assert!(world_of(&moved, left).distance(world_of(&start, left)) < 1e-5, "the left side stays: {moved:?}");
        assert!(moved.scale[0] > start.scale[0] && moved.scale[1] == start.scale[1], "only its width grows: {moved:?}");
        assert!(
            world_of(&moved, Vec3::new(0.5, 0.0, 0.0)).distance(world_of(&start, Vec3::new(1.5, 0.0, 0.0))) < 1e-5,
            "the right side is where the pointer is"
        );
        // Dragged past the other side, it stops at a sliver instead of turning inside out.
        let past = dragged(&start, &face, right, face.point(right), Vec3::new(-3.0, 0.0, 0.0), Sizing::default());
        assert!(past.scale[0] > 0.0 && past.scale[0] < start.scale[0], "{past:?}");
    }

    #[test]
    fn a_corner_with_linked_proportions_keeps_them_and_with_alt_keeps_the_centre() {
        let start = Transform { scale: [2.0, 1.0, 1.0], ..Transform::default() };
        let face = square();
        let corner = Grip { x: 1, y: 1 };
        let keep =
            dragged(&start, &face, corner, face.point(corner), Vec3::new(1.5, 0.6, 0.0), Sizing { keep_proportions: true, from_centre: false, snap: None });
        assert!((keep.scale[0] / keep.scale[1] - 2.0).abs() < 1e-5, "the width stays twice the height: {keep:?}");
        let low = Vec3::new(-0.5, -0.5, 0.0);
        assert!(world_of(&keep, low).distance(world_of(&start, low)) < 1e-5, "the opposite corner stays");
        let centred =
            dragged(&start, &face, corner, face.point(corner), Vec3::new(1.0, 1.0, 0.0), Sizing { keep_proportions: false, from_centre: true, snap: None });
        assert!(DVec3::from(centred.position).distance(DVec3::from(start.position)) < 1e-6, "the centre stays: {centred:?}");
        assert!(centred.scale[0] > start.scale[0] && centred.scale[1] > start.scale[1]);
    }

    #[test]
    fn with_a_snap_step_edges_and_moves_go_by_whole_steps_from_where_they_were() {
        // 2 wide at 0.3: its right edge at 1.3, so steps of 0.5 take it to 1.8 or 2.3, not to 1.5.
        let start = Transform { position: [0.3, 0.0, 0.0], scale: [2.0, 1.0, 1.0], ..Transform::default() };
        let face = square();
        let right = Grip { x: 1, y: 0 };
        let snap = Sizing { snap: Some(0.5), ..Sizing::default() };
        let wider = dragged(&start, &face, right, face.point(right), Vec3::new(0.85, 0.0, 0.0), snap);
        assert!((wider.scale[0] - 2.5).abs() < 1e-5, "0.7 units of pointer is one step of 0.5: {wider:?}");
        let moved = dragged(&start, &face, Grip::INSIDE, Vec3::ZERO, Vec3::new(0.32, 0.1, 0.0), snap);
        assert!((DVec3::from(moved.position) - DVec3::new(0.8, 0.0, 0.0)).length() < 1e-5, "0.64 across is one step, 0.1 up none: {moved:?}");
        let free = dragged(&start, &face, right, face.point(right), Vec3::new(0.85, 0.0, 0.0), Sizing::default());
        assert!((free.scale[0] - 2.7).abs() < 1e-5, "without it the edge follows the pointer: {free:?}");
    }

    #[test]
    fn inside_moves_the_object_on_its_face_and_the_face_is_the_one_toward_the_view() {
        let start = Transform { position: [1.0, 0.0, 0.0], scale: [2.0, 2.0, 2.0], ..Transform::default() };
        let face = square();
        let moved = dragged(&start, &face, Grip::INSIDE, Vec3::ZERO, Vec3::new(0.5, 0.25, 0.0), Sizing::default());
        assert!((DVec3::from(moved.position) - DVec3::new(2.0, 0.5, 0.0)).length() < 1e-6, "{moved:?}");
        assert_eq!(moved.scale, start.scale);
        let top = Face::toward(Vec3::splat(-0.5), Vec3::splat(0.5), Vec3::new(0.2, 0.9, 0.1), false);
        assert!(top.normal == 1 && top.depth > 0.0, "seen from above, the top face: {top:?}");
        let flat = Face::toward(Vec3::splat(-0.5), Vec3::splat(0.5), Vec3::new(0.0, 0.9, 0.1), true);
        assert_eq!(flat.axes, [0, 1], "the 2D view uses the XY plane");
    }
}

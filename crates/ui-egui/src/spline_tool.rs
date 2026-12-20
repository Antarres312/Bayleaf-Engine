//! The selected Spline in the Scene view and the Edit Spline tool (`docs/roadmap.md`, M15).
//!
//! The selected object's spline is drawn as a line with its points, in the 3D and the 2D view.
//! With Edit Spline in use its points and the chosen point's handles are grips: dragging one is one
//! undo step (`spline.point.move`, `spline.handle.set` under one merge key), a click chooses a
//! point, Ctrl+click adds one after the chosen point (or at the end) where it is clicked, and
//! Alt+click on a point removes it. By keyboard, while the view has focus: [ and ] choose the
//! previous and next point, Insert adds one after the chosen point and Backspace removes it. The
//! Inspector's Spline card does the same with buttons. Every change goes through the commands.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, Vec3};
use bayleaf_engine::scene::spline::{HandleMode, Spline, SplinePoint};
use egui::{Pos2, Rect, Stroke, vec2};
use serde_json::{Value, json};

use crate::gizmo::Projector;
use crate::i18n::{tf, tl};
use crate::scene_view::SceneView;
use crate::{Editor, theme};

/// The chosen point of a spline, kept while its object stays selected, and what the last change
/// to its points did (read out).
#[derive(Clone, Debug, Default)]
pub(crate) struct SplineState {
    pub point: Option<(StableId, usize)>,
    pub said: String,
}

impl SplineState {
    /// The point chosen on object `id`'s spline of `count` points.
    pub fn chosen(&self, id: StableId, count: usize) -> Option<usize> {
        self.point.filter(|(object, i)| *object == id && *i < count).map(|(_, i)| i)
    }
}

/// What a grip moves: a point, or one of its handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Point,
    In,
    Out,
}

/// A grip being dragged: the point and part, on the plane through where it started, facing the
/// camera.
#[derive(Clone, Debug)]
pub(crate) struct SplineDrag {
    object: StableId,
    index: usize,
    part: Part,
    plane: DVec3,
}

/// How near the pointer must be to a grip to take it, in points.
const REACH: f32 = 9.0;
/// Straight pieces a segment is drawn with.
const STEPS: usize = 24;

/// Whether the project has the Splines module, built and on.
pub(crate) fn module_on(editor: &Editor) -> bool {
    bayleaf_engine::modules::is_on(&editor.session, "splines") && bayleaf_engine::modules::MODULES.iter().any(|m| m.id == "splines" && m.built)
}

/// The selected object's spline and where it is, while the module is on.
/// Whether the Scene view shows `id` (not Hidden in Scene View): only then are its line and grips there.
fn shown(editor: &Editor, id: StableId) -> bool {
    editor.selected_in_scene_view() == Some(id)
}

pub(crate) fn selected(editor: &Editor) -> Option<(StableId, Spline, DMat4)> {
    let id = editor.selected?;
    if !module_on(editor) {
        return None;
    }
    let scene = editor.session.scene();
    Some((id, scene.get::<Spline>(id)?.clone(), scene.world_matrix(id)?))
}

/// The selected spline while Edit Spline is in use.
pub(crate) fn target(view: &SceneView, editor: &Editor) -> Option<(StableId, Spline, DMat4)> {
    (crate::scene_tools::current(view, editor) == crate::scene_tools::Tool::Spline).then(|| selected(editor)).flatten().filter(|(id, ..)| shown(editor, *id))
}

/// Where a part of point `index` is, in the world.
fn place(spline: &Spline, world: DMat4, index: usize, part: Part) -> Option<DVec3> {
    let p = spline.points.get(index)?;
    let at = DVec3::from(p.position);
    let local = match part {
        Part::Point => at,
        Part::In => at + DVec3::from(p.in_handle),
        Part::Out => at + DVec3::from(p.out_handle),
    };
    Some(world.transform_point3(local))
}

/// The spline as a line through world points.
fn line(spline: &Spline, world: DMat4) -> Vec<DVec3> {
    let n = spline.points.len();
    let segments = if spline.closed && n > 1 { n } else { n.saturating_sub(1) };
    let mut out = Vec::with_capacity(segments * STEPS + 1);
    for s in 0..segments {
        let (a, b) = (&spline.points[s], &spline.points[(s + 1) % n]);
        let p0 = DVec3::from(a.position);
        let p3 = DVec3::from(b.position);
        let (p1, p2) = (p0 + DVec3::from(a.out_handle), p3 + DVec3::from(b.in_handle));
        let from = usize::from(s > 0);
        for i in from..=STEPS {
            let t = i as f64 / STEPS as f64;
            let u = 1.0 - t;
            let at = p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t);
            out.push(world.transform_point3(at));
        }
    }
    out
}

fn on_screen(projector: &Projector, at: DVec3) -> Option<Pos2> {
    projector.project((at - projector.origin).as_vec3())
}

/// The grips shown: every point, and the chosen point's handles, with where they are on screen.
fn grips(projector: &Projector, spline: &Spline, world: DMat4, chosen: Option<usize>) -> Vec<(usize, Part, Pos2)> {
    let points = (0..spline.points.len()).map(|i| (i, Part::Point));
    let handles = chosen.into_iter().flat_map(|i| [(i, Part::In), (i, Part::Out)]);
    points.chain(handles).filter_map(|(i, part)| Some((i, part, on_screen(projector, place(spline, world, i, part)?)?))).collect()
}

/// The grip nearest `pointer`, within reach; handles before points, as they sit on them at first.
fn nearest(grips: &[(usize, Part, Pos2)], pointer: Pos2) -> Option<(usize, Part)> {
    grips
        .iter()
        .filter(|(_, _, at)| at.distance(pointer) <= REACH)
        .min_by(|a, b| {
            (a.1 == Part::Point, a.2.distance(pointer)).partial_cmp(&(b.1 == Part::Point, b.2.distance(pointer))).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, part, _)| (*i, *part))
}

/// Where the pointer is on the plane through `through` that faces the camera, in the world.
fn on_plane(projector: &Projector, pointer: Pos2, through: DVec3) -> Option<DVec3> {
    let at = (through - projector.origin).as_vec3();
    let normal = (at - projector.eye).normalize_or_zero();
    if normal == Vec3::ZERO {
        return None;
    }
    let hit = projector.on_plane(pointer, at, normal)?;
    let world = hit.as_dvec3() + projector.origin;
    world.is_finite().then_some(world)
}

fn chose(editor: &mut Editor, id: StableId, index: usize, count: usize) {
    editor.spline.point = Some((id, index));
    editor.spline.said = tf("Point {n} of {count} chosen", &[("n", &(index + 1).to_string()), ("count", &count.to_string())]);
}

/// Adds a point after the chosen one (at the end without one), at `at` in the world when given;
/// the new point is chosen.
fn add(editor: &mut Editor, id: StableId, after: Option<usize>, at: Option<DVec3>) {
    let mut params = json!({ "id": id });
    if let Some(after) = after {
        params["after"] = json!(after);
    }
    if let Some(at) = at {
        params["position"] = json!(at.to_array());
        params["world"] = json!(true);
    }
    match editor.dispatch("spline.point.add", &params, None) {
        Some(done) => {
            let index = done["index"].as_u64().unwrap_or(0) as usize;
            editor.spline.point = Some((id, index));
            editor.spline.said = tf("Point {n} added", &[("n", &(index + 1).to_string())]);
        }
        None => editor.spline.said = editor.status.clone(),
    }
}

/// Removes point `index`; the one before it is chosen.
fn remove(editor: &mut Editor, id: StableId, index: usize) {
    match editor.dispatch("spline.point.remove", &json!({ "id": id, "index": index }), None) {
        Some(_) => {
            editor.spline.point = Some((id, index.saturating_sub(1)));
            editor.spline.said = tf("Point {n} removed", &[("n", &(index + 1).to_string())]);
        }
        None => editor.spline.said = editor.status.clone(),
    }
}

/// Grips on the selected spline while Edit Spline is in use. Returns whether a grip is held or
/// under the pointer, or Ctrl is held to add a point, so the view neither moves nor selects.
pub(crate) fn edit(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &Projector,
    (id, spline, world): (StableId, Spline, DMat4),
) -> bool {
    let count = spline.points.len();
    let chosen = editor.spline.chosen(id, count);
    let shown = grips(projector, &spline, world, chosen);
    let pointer = if response.drag_started() { ui.input(|i| i.pointer.press_origin()) } else { response.hover_pos() };
    let near = pointer.and_then(|p| nearest(&shown, p));
    let modifiers = ui.input(|i| i.modifiers);
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some((index, part)) = near
        && let Some(plane) = place(&spline, world, index, part)
    {
        view.spline_drag = Some(SplineDrag { object: id, index, part, plane });
        if part == Part::Point {
            chose(editor, id, index, count);
        }
    }
    if let Some(drag) = view.spline_drag.clone() {
        drag_to(editor, response, projector, &drag, modifiers.alt);
        if !response.dragged() {
            view.spline_drag = None;
            editor.gesture += 1;
        }
    } else if response.clicked_by(egui::PointerButton::Primary)
        && let Some(at) = response.interact_pointer_pos()
    {
        click(editor, projector, (id, &spline, world), at, near, modifiers);
    }
    view.spline_lit = view.spline_drag.as_ref().map(|d| (d.index, d.part)).or(near);
    view.spline_drag.is_some() || near.is_some() || (modifiers.command && response.hovered())
}

fn drag_to(editor: &mut Editor, response: &egui::Response, projector: &Projector, drag: &SplineDrag, free: bool) {
    let Some(pointer) = response.interact_pointer_pos().or_else(|| response.hover_pos()) else { return };
    let Some(to) = on_plane(projector, pointer, drag.plane) else { return };
    let key = format!("spline {}", editor.gesture);
    let (command, params) = match drag.part {
        Part::Point => ("spline.point.move", json!({ "id": drag.object, "index": drag.index, "position": to.to_array(), "world": true })),
        Part::In | Part::Out => {
            let handle = if drag.part == Part::In { "in" } else { "out" };
            ("spline.handle.set", json!({ "id": drag.object, "index": drag.index, "handle": handle, "end": to.to_array(), "free": free }))
        }
    };
    editor.dispatch(command, &params, Some(&key));
}

fn click(
    editor: &mut Editor,
    projector: &Projector,
    (id, spline, world): (StableId, &Spline, DMat4),
    at: Pos2,
    near: Option<(usize, Part)>,
    modifiers: egui::Modifiers,
) {
    let count = spline.points.len();
    match near {
        Some((index, Part::Point)) if modifiers.alt => remove(editor, id, index),
        Some((index, _)) => chose(editor, id, index, count),
        None if modifiers.command => {
            let after = editor.spline.chosen(id, count).or(count.checked_sub(1));
            let through = after.and_then(|i| place(spline, world, i, Part::Point)).unwrap_or_else(|| world.transform_point3(DVec3::ZERO));
            let to = on_plane(projector, at, through);
            if let Some(to) = to {
                add(editor, id, after, Some(to));
            }
        }
        None => {}
    }
}

/// The tool's keys while the view has focus: [ and ] choose a point, Insert adds one after the
/// chosen one and Backspace removes it. What they did is read out.
pub(crate) fn keys(view: &mut SceneView, editor: &mut Editor, ui: &egui::Ui) {
    let Some((id, spline, _)) = target(view, editor) else { return };
    let count = spline.points.len();
    let chosen = editor.spline.chosen(id, count);
    let (back, on, insert, erase) = ui.input(|i| {
        let plain = i.modifiers.is_none();
        (
            plain && i.key_pressed(egui::Key::OpenBracket),
            plain && i.key_pressed(egui::Key::CloseBracket),
            plain && i.key_pressed(egui::Key::Insert),
            plain && i.key_pressed(egui::Key::Backspace),
        )
    });
    // Read out under the view only: the Inspector's card keeps what its own buttons did, so a
    // screen reader hears each change once.
    let before = editor.spline.said.clone();
    if count > 0 && (back || on) {
        let index = match (chosen, back) {
            (None, true) => count - 1,
            (None, false) => 0,
            (Some(i), true) => (i + count - 1) % count,
            (Some(i), false) => (i + 1) % count,
        };
        chose(editor, id, index, count);
    }
    if insert {
        add(editor, id, chosen.or(count.checked_sub(1)), None);
    }
    if erase && let Some(index) = chosen {
        remove(editor, id, index);
    }
    if back || on || insert || erase {
        let said = std::mem::replace(&mut editor.spline.said, before);
        view.say(said, ui.input(|i| i.time));
    }
}

/// Draws the selected spline: its line and points, and with Edit Spline in use the chosen
/// point's handles; the grip under the pointer or held is drawn larger. The line shows in the
/// covered look where a surface covers it; the points and handles are the tool's controls and
/// show whole.
pub(crate) fn paint(ui: &egui::Ui, view: &SceneView, editor: &Editor, projector: &Projector, clip: Rect) {
    let Some((id, spline, world)) = selected(editor).filter(|(id, ..)| shown(editor, *id)) else { return };
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(clip);
    let points: Vec<Vec3> = line(&spline, world).into_iter().map(|p| (p - projector.origin).as_vec3()).collect();
    // A dark edge under the line keeps it seen on light ground as on dark.
    crate::overlay::path(&painter, projector, &points, Stroke::new(4.0, t.backdrop));
    crate::overlay::path(&painter, projector, &points, Stroke::new(2.0, t.accent));
    let editing = crate::scene_tools::current(view, editor) == crate::scene_tools::Tool::Spline;
    let chosen = editor.spline.chosen(id, spline.points.len()).filter(|_| editing);
    let lit = view.spline_lit.filter(|_| editing);
    if let Some(index) = chosen
        && let Some(at) = place(&spline, world, index, Part::Point)
    {
        let relative = |p: DVec3| (p - projector.origin).as_vec3();
        for part in [Part::In, Part::Out] {
            if let Some(end) = place(&spline, world, index, part) {
                crate::overlay::whole_path(&painter, projector, &[relative(at), relative(end)], Stroke::new(1.0, t.text_muted));
            }
        }
    }
    for (index, part, at) in grips(projector, &spline, world, chosen) {
        let big = lit == Some((index, part));
        let fill = if part != Part::Point {
            t.text
        } else if Some(index) == chosen {
            t.accent
        } else {
            t.axis_y
        };
        let size = if big {
            11.0
        } else if part == Part::Point {
            8.0
        } else {
            7.0
        };
        let edge = Stroke::new(1.0, t.backdrop);
        match (part, spline.points.get(index).map(|p| p.mode)) {
            // A handle: a ring, so it is not taken for a point.
            (Part::In | Part::Out, _) => {
                painter.circle_stroke(at, size / 2.0, Stroke::new(3.0, t.backdrop));
                painter.circle_stroke(at, size / 2.0, Stroke::new(1.5, fill));
            }
            // Each handle mode has its own shape, so colour is not the only sign of it.
            (_, Some(HandleMode::Corner)) => {
                let r = size * 0.65;
                let corners = vec![at + vec2(0.0, -r), at + vec2(r, 0.0), at + vec2(0.0, r), at + vec2(-r, 0.0)];
                painter.add(egui::Shape::convex_polygon(corners, fill, edge));
            }
            (_, Some(HandleMode::Free)) => {
                painter.rect(Rect::from_center_size(at, vec2(size, size)), 0.0, fill, edge, egui::StrokeKind::Outside);
            }
            _ => {
                painter.circle(at, size * 0.55, fill, edge);
            }
        }
    }
}

/// What the Inspector's Spline card shows and changes: the chosen point and how many there are.
pub(crate) struct SplineCard {
    pub id: StableId,
    pub count: usize,
    pub chosen: Option<usize>,
    pub said: String,
    /// The chosen point (the last without one), as it is.
    pub point: Option<SplinePoint>,
    /// A drag of a field ended this frame.
    pub ended: bool,
}

/// A command the Spline card asks for: merged into the gesture's undo step when `drag`; once it
/// has run, `said` words what it did from its result (else what the card said stays), and a
/// refusal is read out instead.
pub(crate) struct CardAsk {
    pub command: &'static str,
    pub params: Value,
    pub drag: bool,
    pub said: Option<fn(&Value) -> String>,
}

impl CardAsk {
    fn new(command: &'static str, params: Value) -> Self {
        Self { command, params, drag: false, said: None }
    }
}

/// What Snap to Ground did, from `spline.snap`'s result.
fn snapped(result: &Value) -> String {
    let count = |key: &str| result[key].as_array().map_or(0, Vec::len) as u64;
    let moved = crate::i18n::tn(count("moved"), "{n} point dropped onto the ground", "{n} points dropped onto the ground");
    match count("missed") {
        0 => moved,
        missed => format!("{moved}; {}", crate::i18n::tn(missed, "{n} with nothing below stayed", "{n} with nothing below stayed")),
    }
}

/// The handle mode and roll rows of the chosen point.
fn point_rows(ui: &mut egui::Ui, card: &mut SplineCard, index: usize, asked: &mut Option<CardAsk>) {
    let Some(point) = card.point else { return };
    ui.horizontal(|ui| {
        ui.label(tl("Handles"));
        let mut mode = point.mode;
        // Each choice is named by its own word, as a screen reader reads a radio button.
        for choice in HandleMode::ALL {
            ui.radio_value(&mut mode, choice, tl(choice.label()));
        }
        if mode != point.mode {
            card.said = tf("Point {n}: {mode}", &[("n", &(index + 1).to_string()), ("mode", tl(mode.label()))]);
            *asked = Some(CardAsk::new("spline.point.set", json!({ "id": card.id, "index": index, "mode": mode.name() })));
        }
    })
    .response
    .on_hover_text(tl(
        "Corner: straight into a sharp corner, following the points beside it. Smooth: the handles stay opposite. Free: each handle moves alone",
    ));
    ui.horizontal(|ui| {
        let label = ui.label(tl("Roll"));
        let mut roll = point.roll;
        let limit = bayleaf_engine::scene::spline::MAX_ROLL;
        let field = ui
            .add(crate::number::stepped(&mut roll, 5.0, |d| d.speed(0.5).range(-limit..=limit).suffix("°").max_decimals(1)))
            .labelled_by(label.id)
            .on_hover_text(tl("Turns the spline's up about the way it runs at this point, in degrees; above 0 it leans to the right"));
        if field.changed() && roll != point.roll {
            *asked = Some(CardAsk { drag: true, ..CardAsk::new("spline.point.set", json!({ "id": card.id, "index": index, "roll": roll })) });
        }
        card.ended |= field.drag_stopped() || field.lost_focus();
    });
}

/// The Spline card's rows: the chosen point, its handle mode and roll, Add Point, Remove Point
/// and Snap to Ground. Returns a command to send; the chosen point follows what it does.
pub(crate) fn card(ui: &mut egui::Ui, card: &mut SplineCard) -> Option<CardAsk> {
    let mut asked = None;
    ui.horizontal(|ui| {
        let label = ui.label(tl("Selected Point"));
        if card.count == 0 {
            ui.label(tl("None"));
            return;
        }
        // Without a chosen point the last one stands for it, as Add Point adds after it.
        let before = card.chosen.unwrap_or(card.count - 1) + 1;
        let mut shown = before;
        // Up and Down move to the next point: a whole-number field steps by one.
        let changed = ui.add(crate::number::whole(&mut shown, |d| d.range(1..=card.count))).labelled_by(label.id).changed();
        ui.label(tf("of {count}", &[("count", &card.count.to_string())]));
        if changed && shown != before && shown >= 1 {
            card.chosen = Some(shown - 1);
            card.said = tf("Point {n} of {count} chosen", &[("n", &shown.to_string()), ("count", &card.count.to_string())]);
        }
    });
    if let Some(index) = card.chosen.or(card.count.checked_sub(1)) {
        point_rows(ui, card, index, &mut asked);
    }
    ui.horizontal(|ui| {
        let after = card.chosen.or(card.count.checked_sub(1));
        let add = ui.button(tl("Add Point")).on_hover_text(tl("Adds a point after the selected one, halfway to the next, or past the end"));
        if add.clicked() {
            let mut params = json!({ "id": card.id });
            if let Some(after) = after {
                params["after"] = json!(after);
            }
            let index = after.map_or(0, |a| a + 1);
            card.chosen = Some(index);
            card.said = tf("Point {n} added", &[("n", &(index + 1).to_string())]);
            asked = Some(CardAsk::new("spline.point.add", params));
        }
        let can_remove = card.count > 2;
        let remove =
            ui.add_enabled(can_remove, egui::Button::new(tl("Remove Point"))).on_hover_text(tl("Removes the selected point; a spline keeps at least two"));
        if remove.clicked()
            && let Some(index) = after
        {
            card.chosen = Some(index.saturating_sub(1));
            card.said = tf("Point {n} removed", &[("n", &(index + 1).to_string())]);
            asked = Some(CardAsk::new("spline.point.remove", json!({ "id": card.id, "index": index })));
        }
    });
    let snap = ui.button(tl("Snap to Ground")).on_hover_text(tl("Drops every point straight down onto the colliders or Terrain below it, in one undo step"));
    if snap.clicked() {
        asked = Some(CardAsk { said: Some(snapped), ..CardAsk::new("spline.snap", json!({ "id": card.id })) });
    }
    if !card.said.is_empty() {
        let t = theme::tokens(ui);
        let said = ui.add(egui::Label::new(egui::RichText::new(card.said.as_str()).small().color(t.text_muted)));
        ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_spline_is_drawn_back_to_its_first_point_and_an_open_one_ends_at_its_last() {
        let mut spline = Spline {
            points: vec![SplinePoint::new([0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]), SplinePoint::new([4.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0; 3])],
            closed: false,
        };
        let open = line(&spline, DMat4::IDENTITY);
        assert!(open.first().is_some_and(|p| p.distance(DVec3::ZERO) < 1e-9) && open.last().is_some_and(|p| p.distance(DVec3::new(4.0, 0.0, 0.0)) < 1e-9));
        spline.closed = true;
        let closed = line(&spline, DMat4::IDENTITY);
        assert!(closed.len() > open.len() && closed.last().is_some_and(|p| p.distance(DVec3::ZERO) < 1e-9), "back to the start");
        let moved = line(&spline, DMat4::from_translation(DVec3::new(0.0, 5.0, 0.0)));
        assert!(moved.iter().all(|p| (p.y - 5.0).abs() < 1e-9), "placed by the object");
    }

    #[test]
    fn a_handle_lying_on_its_point_is_taken_before_the_point() {
        let grips = [(0, Part::Point, Pos2::new(10.0, 10.0)), (0, Part::Out, Pos2::new(11.0, 10.0)), (1, Part::Point, Pos2::new(50.0, 10.0))];
        assert_eq!(nearest(&grips, Pos2::new(10.0, 10.0)), Some((0, Part::Out)));
        assert_eq!(nearest(&grips, Pos2::new(48.0, 12.0)), Some((1, Part::Point)));
        assert_eq!(nearest(&grips, Pos2::new(30.0, 10.0)), None, "out of reach of every grip");
    }
}

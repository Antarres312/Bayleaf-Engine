//! The Scene view's ground brushes: Sculpt Terrain and Paint Terrain on the selected Terrain, and
//! Paint Scatter on the selected Scatter (onto its ground, or onto any surface). A drag sends
//! `terrain.sculpt`, `terrain.paint` or `scatter.paint` with the points the pointer passed over,
//! under one merge key, so a stroke is one undo step. The brush's outline follows the ground under
//! the pointer: a ring in the 3D view, and in the 2D view (which sees the ground from its side)
//! the ground's line across the brush's width, with its ends marked. The Terrain and Scatter cards
//! in the Inspector set the brush, do the same work by keyboard, and import heights from a picture.

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_engine::scene::terrain::{Scatter, Terrain};
use serde_json::{Value, json};

use crate::Editor;
use crate::gizmo::Projector;
use crate::i18n::{tf, tl, tn};
use crate::scene_view::SceneView;
use crate::theme;

/// What a ground brush in the palette works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Shapes the selected Terrain's ground.
    Sculpt,
    /// Paints one of the selected Terrain's material layers.
    Paint,
    /// Places (or takes away) the selected Scatter's things.
    Scatter,
}

/// How Sculpt Terrain changes the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sculpt {
    #[default]
    Raise,
    Lower,
    Smooth,
    Flatten,
    /// Cuts the ground away (a hole); the right button fills it again.
    Hole,
}

impl Sculpt {
    const ALL: [Sculpt; 5] = [Sculpt::Raise, Sculpt::Lower, Sculpt::Smooth, Sculpt::Flatten, Sculpt::Hole];

    fn label(self) -> &'static str {
        match self {
            Sculpt::Raise => "Raise",
            Sculpt::Lower => "Lower",
            Sculpt::Smooth => "Smooth",
            Sculpt::Flatten => "Flatten",
            Sculpt::Hole => "Cut Hole",
        }
    }

    /// The command's name for it; the right button does the opposite of raising, lowering and
    /// cutting holes.
    fn tool(self, opposite: bool) -> &'static str {
        match (self, opposite) {
            (Sculpt::Raise, false) | (Sculpt::Lower, true) => "raise",
            (Sculpt::Lower, false) | (Sculpt::Raise, true) => "lower",
            (Sculpt::Smooth, _) => "smooth",
            (Sculpt::Flatten, _) => "flatten",
            (Sculpt::Hole, false) => "cutHole",
            (Sculpt::Hole, true) => "fillHole",
        }
    }
}

/// The ground brushes' settings.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Brush {
    pub sculpt: Sculpt,
    /// World units.
    pub radius: f32,
    /// 0 to 1: how much a dab does.
    pub strength: f32,
    /// 0 to 1: how much of the radius fades.
    pub falloff: f32,
    /// The Terrain layer Paint Terrain paints.
    pub layer: usize,
    /// The Scatter layer Paint Scatter places.
    pub scatter_layer: usize,
    /// How many Paint Scatter places a dab.
    pub count: u32,
    /// Paint Scatter takes away instead.
    pub erase: bool,
    /// Paint Scatter places onto any surface under the brush (a Terrain or any object's Mesh),
    /// not only the object's own ground.
    pub onto_surfaces: bool,
    /// The picture (a PNG, relative to the project folder) the Terrain card imports heights from.
    pub picture: String,
    /// What a card's button last did, or why it could not, read out by screen readers once the
    /// command has run.
    pub said: String,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            sculpt: Sculpt::Raise,
            radius: 4.0,
            strength: 0.5,
            falloff: 0.5,
            layer: 0,
            scatter_layer: 0,
            count: 3,
            erase: false,
            onto_surfaces: false,
            picture: String::new(),
            said: String::new(),
        }
    }
}

/// How high a full-strength raise or lower dab goes, as a share of the radius.
const RAISE_SHARE: f32 = 0.1;
/// Dabs along a stroke, as a share of the radius between them.
const SPACING: f64 = 0.25;
/// Most dabs one frame of a stroke sends.
const MOST_DABS: usize = 64;

/// A stroke being dragged.
#[derive(Clone, Debug)]
pub(crate) struct Stroke {
    /// The object and the brush it dabs with: another tool chosen mid-drag starts a new stroke.
    target: (StableId, Kind),
    /// Where the last dab went (world); none after the pointer left the ground, so the stroke
    /// goes on where it comes back instead of drawing a line from where it left.
    last: Option<DVec3>,
    /// The height Flatten pulls toward: the ground where the stroke began.
    flatten: f64,
}

impl Brush {
    /// The command and its parameters for dabs at `points` (world) with `kind` on `id`; the right
    /// button (`opposite`) lowers a raise, raises a lowering and takes scattered things away.
    fn command(&self, kind: Kind, id: StableId, points: &[[f64; 3]], opposite: bool, flatten: f64) -> (&'static str, Value) {
        match kind {
            Kind::Sculpt => {
                let tool = self.sculpt.tool(opposite);
                let strength = if matches!(tool, "raise" | "lower") { self.strength * self.radius * RAISE_SHARE } else { self.strength };
                let mut params = json!({ "id": id, "tool": tool, "points": points, "radius": self.radius, "strength": strength, "falloff": self.falloff });
                if tool == "flatten" {
                    params["height"] = json!(flatten);
                }
                ("terrain.sculpt", params)
            }
            Kind::Paint => (
                "terrain.paint",
                json!({ "id": id, "layer": self.layer, "points": points, "radius": self.radius, "strength": self.strength, "falloff": self.falloff }),
            ),
            Kind::Scatter => {
                let mut params = json!({ "id": id, "layer": self.scatter_layer, "points": points, "radius": self.radius });
                if self.erase || opposite {
                    params["erase"] = json!(true);
                } else {
                    params["count"] = json!(self.count);
                    if self.onto_surfaces {
                        params["onto"] = json!("surfaces");
                    }
                }
                ("scatter.paint", params)
            }
        }
    }
}

/// The dabs from `from` to `to`, `step` apart, not counting `from`; at most [`MOST_DABS`].
fn dabs(from: DVec3, to: DVec3, step: f64) -> Vec<DVec3> {
    let length = from.distance(to);
    if !(step > 0.0 && length >= step) {
        return Vec::new();
    }
    let count = ((length / step).floor() as usize).min(MOST_DABS);
    (1..=count).map(|i| from.lerp(to, i as f64 / count as f64)).collect()
}

/// The selected object and the ground brush in use on it, outside play.
pub(crate) fn target(view: &SceneView, editor: &Editor) -> Option<(StableId, Kind)> {
    let kind = match crate::scene_tools::current(view, editor) {
        crate::scene_tools::Tool::SculptTerrain => Kind::Sculpt,
        crate::scene_tools::Tool::PaintTerrain => Kind::Paint,
        crate::scene_tools::Tool::PaintScatter => Kind::Scatter,
        _ => return None,
    };
    if editor.session.is_playing() {
        return None;
    }
    Some((editor.selected_in_scene_view()?, kind))
}

/// The world ray through screen point `p`.
fn ray(projector: &Projector, p: egui::Pos2) -> (DVec3, DVec3) {
    let x = (p.x - projector.rect.left()) / projector.rect.width() * 2.0 - 1.0;
    let y = 1.0 - (p.y - projector.rect.top()) / projector.rect.height() * 2.0;
    let back = projector.view_proj.inverse();
    let near = back.project_point3(Vec3::new(x, y, 0.0));
    let far = back.project_point3(Vec3::new(x, y, 1.0));
    (projector.origin + near.as_dvec3(), (far - near).as_dvec3())
}

/// Dabs the brush where the pointer drags over the ground (the right button the opposite way), and
/// outlines it there. A stroke is one undo step.
pub(crate) fn stroke(view: &mut SceneView, editor: &mut Editor, ui: &egui::Ui, response: &egui::Response, projector: &Projector, (id, kind): (StableId, Kind)) {
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let surfaces = kind == Kind::Scatter && editor.terrain_brush.onto_surfaces;
    let hit = pointer.and_then(|p| {
        let (origin, direction) = ray(projector, p);
        if surfaces {
            bayleaf_engine::terrain_cmds::surface_hit(&editor.session, origin.to_array(), direction.to_array()).map(DVec3::from)
        } else {
            bayleaf_engine::terrain_cmds::ground_hit(&editor.session, id, origin.to_array(), direction.to_array()).map(DVec3::from)
        }
    });
    let opposite = response.dragged_by(egui::PointerButton::Secondary) || response.secondary_clicked();
    let dabbing = opposite || response.dragged_by(egui::PointerButton::Primary) || response.clicked();
    let brush = editor.terrain_brush.clone();
    // Each undo step keeps what one command changes: a stroke that goes on with another tool (or
    // object) would merge another command into it, which its undo would not take back.
    if view.terrain_stroke.as_ref().is_some_and(|stroke| stroke.target != (id, kind)) {
        view.terrain_stroke = None;
        editor.gesture += 1;
    }
    match hit {
        Some(hit) if dabbing => {
            let step = f64::from(brush.radius) * SPACING;
            let (points, flatten) = match &view.terrain_stroke {
                Some(Stroke { last: Some(last), flatten, .. }) => (dabs(*last, hit, step), *flatten),
                Some(Stroke { last: None, flatten, .. }) => (vec![hit], *flatten),
                None => (vec![hit], hit.y),
            };
            if let Some(last) = points.last() {
                view.terrain_stroke = Some(Stroke { target: (id, kind), last: Some(*last), flatten });
                let points: Vec<[f64; 3]> = points.iter().map(|p| p.to_array()).collect();
                let (command, params) = brush.command(kind, id, &points, opposite, flatten);
                let key = format!("terrain {}", editor.gesture);
                editor.dispatch(command, &params, Some(&key));
            }
        }
        // Off the ground the stroke goes on (one undo step, the same flatten height), but its
        // next dab is where the pointer comes back.
        None if dabbing => {
            if let Some(stroke) = &mut view.terrain_stroke {
                stroke.last = None;
            }
        }
        _ => {}
    }
    if !response.dragged() && view.terrain_stroke.take().is_some() {
        editor.gesture += 1;
    }
    if let Some(hit) = hit.filter(|_| response.hovered() || response.dragged()) {
        let session = &editor.session;
        let under = |p: DVec3| -> Option<DVec3> {
            if surfaces {
                // What is under the point, looked for from a radius above it.
                let from = p + DVec3::Y * f64::from(brush.radius);
                bayleaf_engine::terrain_cmds::surface_hit(session, from.to_array(), [0.0, -1.0, 0.0]).map(DVec3::from)
            } else {
                bayleaf_engine::terrain_cmds::ground_under(session, id, p.to_array()).map(DVec3::from)
            }
        };
        let lines = outline_lines(hit, f64::from(brush.radius), flat_view(editor), under);
        paint_outline(ui, response.rect, projector, &lines, hit);
    }
}

/// Whether the Scene view shows the 2D view, which looks at the world from its side (along -Z).
fn flat_view(editor: &Editor) -> bool {
    editor.scene_view.orbit.flat
}

/// The brush's outline round `hit` (world), `radius` wide, as lines of world points on the ground
/// `under` gives (the point itself where it gives none). In the 3D view a ring lying on the ground;
/// in the 2D view, which sees the ground edge on, the ring would be a flat line, so the outline is
/// the ground's line across the brush's width along X instead, with an upright mark at each end.
fn outline_lines(hit: DVec3, radius: f64, flat: bool, under: impl Fn(DVec3) -> Option<DVec3>) -> Vec<Vec<DVec3>> {
    const STEPS: usize = 48;
    let on = |p: DVec3| under(p).unwrap_or(p);
    if !flat {
        let ring = (0..=STEPS).map(|i| i as f64 / STEPS as f64 * std::f64::consts::TAU).map(|a| on(hit + DVec3::new(a.cos(), 0.0, a.sin()) * radius)).collect();
        return vec![ring];
    }
    let across: Vec<DVec3> = (0..=STEPS).map(|i| on(hit + DVec3::X * radius * (i as f64 / STEPS as f64 * 2.0 - 1.0))).collect();
    let mark = |p: DVec3| vec![p - DVec3::Y * radius * 0.25, p + DVec3::Y * radius * 0.25];
    let (first, last) = (across.first().copied().unwrap_or(hit), across.last().copied().unwrap_or(hit));
    vec![across, mark(first), mark(last)]
}

/// Draws the outline's `lines` and a dot at its middle `hit`.
fn paint_outline(ui: &egui::Ui, rect: egui::Rect, projector: &Projector, lines: &[Vec<DVec3>], hit: DVec3) {
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(rect);
    let relative = |p: DVec3| (p - projector.origin).as_vec3();
    for line in lines {
        let points: Vec<Vec3> = line.iter().map(|p| relative(*p)).collect();
        // A dark line under the light one, so the outline shows over light and dark ground alike.
        // It is the tool's cursor: it shows whole where a hill hides it too.
        crate::overlay::whole_path(&painter, projector, &points, egui::Stroke::new(3.5, t.backdrop));
        crate::overlay::whole_path(&painter, projector, &points, egui::Stroke::new(1.5, t.accent));
    }
    crate::overlay::whole_dot(&painter, projector, relative(hit), 2.5, (t.accent, egui::Stroke::new(1.0, t.backdrop)));
}

/// What the Terrain card shows of the brush, and asks for.
pub(crate) struct TerrainCard {
    pub id: StableId,
    pub terrain: Terrain,
    pub brush: Brush,
    /// The object's middle in the world, where the keyboard's dabs go.
    pub middle: [f64; 3],
    /// The project's PNG pictures, which heights can be imported from.
    pub pictures: Vec<String>,
}

/// What the Scatter card shows of the brush.
pub(crate) struct ScatterCard {
    pub id: StableId,
    pub scatter: Scatter,
    pub brush: Brush,
    /// The object's middle in the world, where the keyboard's dabs go.
    pub middle: [f64; 3],
}

/// A command a card's button asks for, and what to read out once it has run.
pub(crate) struct Ask {
    pub command: &'static str,
    pub params: Value,
    pub done: String,
}

impl Ask {
    fn new(command: &'static str, params: Value, done: impl Into<String>) -> Self {
        Self { command, params, done: done.into() }
    }
}

/// A slider row: its label names it for screen readers too.
fn slider(ui: &mut egui::Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, hint: &str) {
    ui.horizontal(|ui| {
        let text = ui.label(label);
        ui.add(egui::Slider::new(value, range).max_decimals(2)).labelled_by(text.id).on_hover_text(hint);
    });
}

/// The radius, strength and falloff sliders the brushes share.
fn shape_rows(ui: &mut egui::Ui, brush: &mut Brush, with_strength: bool) {
    slider(ui, tl("Brush Radius"), &mut brush.radius, 0.25..=64.0, tl("How far the brush reaches, in world units"));
    if with_strength {
        slider(ui, tl("Brush Strength"), &mut brush.strength, 0.0..=1.0, tl("How much each dab of the brush does"));
        slider(ui, tl("Brush Falloff"), &mut brush.falloff, 0.0..=1.0, tl("How much of the radius fades: 0 is a hard edge"));
    }
}

/// The said line, read out when it changes.
fn said(ui: &mut egui::Ui, text: &str) {
    let t = theme::tokens(ui);
    let said = ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
}

/// The Terrain card's brush rows: its height map (or a button that makes one), Sculpt Terrain's
/// way and Paint Terrain's layer, the brush's shape, and a dab at the middle by keyboard. Returns a
/// command to send.
pub(crate) fn terrain_card(ui: &mut egui::Ui, card: &mut TerrainCard) -> Option<Ask> {
    let t = theme::tokens(ui);
    let mut ask = None;
    if card.terrain.heights.is_empty() {
        let hint = tl("This terrain is flat until it has a height map, a file of its own beside the scene. Save the scene first.");
        ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
        if ui.button(tl("Make Height Map")).on_hover_text(tl("Writes a flat height map beside the scene for sculpting and painting")).clicked() {
            ask = Some(Ask::new("terrain.create", json!({ "id": card.id }), tl("Made a height map")));
        }
        said(ui, &card.brush.said);
        return ask;
    }
    let brush = &mut card.brush;
    ui.horizontal_wrapped(|ui| {
        ui.label(tl("Sculpt"));
        for way in Sculpt::ALL {
            ui.radio_value(&mut brush.sculpt, way, tl(way.label()));
        }
    });
    ui.horizontal(|ui| {
        let text = ui.label(tl("Paint Layer"));
        let names: Vec<&str> = card.terrain.layers.iter().map(|l| l.name.as_str()).collect();
        brush.layer = brush.layer.min(names.len().saturating_sub(1));
        let shown = names.get(brush.layer).copied().unwrap_or_default().to_owned();
        craft_ui::ComboBox::from_id_salt(("terrain paint layer", card.id))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut brush.layer, i, *name);
                }
            })
            .response
            .labelled_by(text.id);
    });
    shape_rows(ui, brush, true);
    // The same dabs by keyboard, at the terrain's middle wherever the object stands.
    ui.horizontal_wrapped(|ui| {
        let world = |id| json!({ "id": id, "points": [card.middle] });
        if ui.button(tl("Sculpt Middle")).on_hover_text(tl("Sculpts once at the terrain's middle, as a click there with Sculpt Terrain would")).clicked() {
            let mut params = world(card.id);
            let tool = brush.sculpt.tool(false);
            let strength = if matches!(tool, "raise" | "lower") { brush.strength * brush.radius * RAISE_SHARE } else { brush.strength };
            for (key, value) in [("tool", json!(tool)), ("radius", json!(brush.radius)), ("strength", json!(strength)), ("falloff", json!(brush.falloff))] {
                params[key] = value;
            }
            ask = Some(Ask::new("terrain.sculpt", params, tf("Sculpted: {way}", &[("way", tl(brush.sculpt.label()))])));
        }
        if ui.button(tl("Paint Middle")).on_hover_text(tl("Paints the layer once at the terrain's middle")).clicked() {
            let mut params = world(card.id);
            for (key, value) in
                [("layer", json!(brush.layer)), ("radius", json!(brush.radius)), ("strength", json!(brush.strength)), ("falloff", json!(brush.falloff))]
            {
                params[key] = value;
            }
            ask = Some(Ask::new("terrain.paint", params, tl("Painted the layer")));
        }
    });
    // Heights from a picture: its brightness, black the lowest and white the highest.
    ui.horizontal(|ui| {
        let text = ui.label(tl("Height Picture"));
        let choice =
            crate::asset_picker::Choice { current: &brush.picture, files: &card.pictures, none: None, no_files: "No PNG pictures in the project folder" };
        let width = (ui.available_width() - 4.0).clamp(48.0, 260.0);
        let pictures = &card.pictures;
        let (field, picked) = crate::asset_picker::pick(ui, ("terrain height picture", card.id), &choice, |path| pictures.iter().any(|p| p == path), width);
        field.labelled_by(text.id).on_hover_text(tl("A PNG whose brightness is the height: black the lowest, white the highest"));
        if let Some(picked) = picked {
            brush.picture = picked;
        }
    });
    let chosen = !brush.picture.is_empty();
    let import = ui
        .add_enabled(chosen, egui::Button::new(tl("Import Heights")))
        .on_hover_text(tl("Sets the ground's heights from the picture, stretched over the whole terrain; its painting and holes stay"))
        .on_disabled_hover_text(tl("Choose a height picture first"));
    if import.clicked() {
        ask = Some(Ask::new("terrain.import", json!({ "id": card.id, "path": brush.picture }), tl("Imported the heights")));
    }
    let hint = tl(
        "In the Scene view, choose Sculpt Terrain or Paint Terrain and drag over the ground; the right button sculpts the other way (and fills holes), the middle button moves the view.",
    );
    ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
    // What changing the card's Chunk Cells field does, and that it leaves the sculpting alone.
    let chunks = tf(
        "Chunk Cells ({cells}) only sets how the ground is cut into pieces for drawing: the height map stays as it is, and a large map may use wider pieces.",
        &[("cells", &card.terrain.chunk_cells.to_string())],
    );
    ui.add(egui::Label::new(egui::RichText::new(chunks).small().color(t.text_muted)).wrap());
    said(ui, &card.brush.said);
    ask
}

/// The Scatter card's brush rows: how many are painted, the layer the brush places, how many a
/// dab places, and placing at the middle by keyboard. Returns a command to send.
pub(crate) fn scatter_card(ui: &mut egui::Ui, card: &mut ScatterCard) -> Option<Ask> {
    let t = theme::tokens(ui);
    let mut ask = None;
    ui.label(egui::RichText::new(tn(card.scatter.painted.len() as u64, "1 painted by hand", "{n} painted by hand")).small().color(t.text_muted));
    let brush = &mut card.brush;
    ui.horizontal(|ui| {
        let text = ui.label(tl("Brush Layer"));
        let names: Vec<&str> = card.scatter.layers.iter().map(|l| l.name.as_str()).collect();
        brush.scatter_layer = brush.scatter_layer.min(names.len().saturating_sub(1));
        let shown = names.get(brush.scatter_layer).copied().unwrap_or_default().to_owned();
        craft_ui::ComboBox::from_id_salt(("scatter paint layer", card.id))
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut brush.scatter_layer, i, *name);
                }
            })
            .response
            .labelled_by(text.id);
    });
    ui.horizontal(|ui| {
        ui.radio_value(&mut brush.erase, false, tl("Place"));
        ui.radio_value(&mut brush.erase, true, tl("Take Away"));
    });
    ui.add_enabled(!brush.erase, egui::Checkbox::new(&mut brush.onto_surfaces, tl("Onto Any Surface")))
        .on_hover_text(tl("Places them on whatever is under the brush, a terrain or any object's model, instead of only on this object's ground"));
    ui.horizontal(|ui| {
        let text = ui.label(tl("A Dab Places"));
        ui.add(crate::number::whole(&mut brush.count, |d| d.range(1..=50))).labelled_by(text.id).on_hover_text(tl("How many one dab of the brush places"));
    });
    shape_rows(ui, brush, false);
    ui.horizontal_wrapped(|ui| {
        let label = if brush.erase { tl("Take Away at Middle") } else { tl("Place at Middle") };
        if ui.button(label).on_hover_text(tl("Paints once at the object's middle, as a click there with Paint Scatter would")).clicked() {
            let (command, params) = brush.command(Kind::Scatter, card.id, &[card.middle], false, 0.0);
            let done = if brush.erase { tl("Took away at the middle") } else { tl("Placed at the middle") };
            ask = Some(Ask::new(command, params, done));
        }
        if !card.scatter.painted.is_empty() && ui.button(tl("Clear Painted")).on_hover_text(tl("Takes away every one painted by hand")).clicked() {
            let mut scatter = card.scatter.clone();
            scatter.painted.clear();
            ask = Some(Ask::new("scene.component.set", json!({ "id": card.id, "component": "scatter", "value": scatter }), tl("Cleared the painted ones")));
        }
    });
    let hint = tl("In the Scene view, choose Paint Scatter and drag over the ground to place them; the right button takes them away.");
    ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
    said(ui, &card.brush.said);
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_dabs_evenly_along_the_drag_and_never_past_its_end() {
        let from = DVec3::ZERO;
        let to = DVec3::new(10.0, 0.0, 0.0);
        let points = dabs(from, to, 1.0);
        assert_eq!(points.last().copied(), Some(to), "the last dab is where the pointer is");
        assert!(points.windows(2).all(|w| (w[0].distance(w[1]) - 1.0).abs() < 1e-9), "evenly spaced: {points:?}");
        assert!(dabs(from, DVec3::new(0.5, 0.0, 0.0), 1.0).is_empty(), "no dab until the pointer has gone a step");
        assert!(dabs(from, DVec3::new(1e9, 0.0, 0.0), 1.0).len() <= MOST_DABS, "a long jump is capped");
    }

    #[test]
    fn the_outline_rings_the_ground_in_3d_and_spans_the_brushs_width_in_the_2d_view() {
        let hit = DVec3::new(2.0, 1.0, -3.0);
        // Ground that slopes up along X.
        let under = |p: DVec3| Some(DVec3::new(p.x, p.x * 0.5, p.z));
        let ring = outline_lines(hit, 4.0, false, under);
        assert_eq!(ring.len(), 1);
        assert!(ring[0].iter().all(|p| (DVec3::new(p.x, 0.0, p.z) - DVec3::new(hit.x, 0.0, hit.z)).length() > 3.99), "a ring at the radius");
        let side = outline_lines(hit, 4.0, true, under);
        let across = &side[0];
        assert!(across.iter().all(|p| p.z == hit.z), "along X where the pointer is");
        let xs: Vec<f64> = across.iter().map(|p| p.x).collect();
        assert!((xs[0] - (hit.x - 4.0)).abs() < 1e-9 && (xs[xs.len() - 1] - (hit.x + 4.0)).abs() < 1e-9, "the brush's whole width");
        assert!(across.iter().all(|p| (p.y - p.x * 0.5).abs() < 1e-9), "on the ground's line");
        assert_eq!(side.len(), 3, "and a mark at each end");
    }

    #[test]
    fn cutting_holes_fills_them_with_the_right_button_and_scatter_can_go_onto_surfaces() {
        let id = StableId::from_u128(7);
        let holes = Brush { sculpt: Sculpt::Hole, ..Brush::default() };
        let (_, cut) = holes.command(Kind::Sculpt, id, &[[0.0; 3]], false, 0.0);
        let (_, fill) = holes.command(Kind::Sculpt, id, &[[0.0; 3]], true, 0.0);
        assert_eq!((cut["tool"].as_str(), fill["tool"].as_str()), (Some("cutHole"), Some("fillHole")));
        let onto = Brush { onto_surfaces: true, ..Brush::default() };
        let (_, place) = onto.command(Kind::Scatter, id, &[[0.0; 3]], false, 0.0);
        assert_eq!(place["onto"], json!("surfaces"));
        let (_, take) = onto.command(Kind::Scatter, id, &[[0.0; 3]], true, 0.0);
        assert!(take.get("onto").is_none(), "taking away goes by the painted ones' places");
    }

    #[test]
    fn the_right_button_sculpts_the_other_way_and_takes_scattered_things_away() {
        let brush = Brush { sculpt: Sculpt::Raise, ..Brush::default() };
        let id = StableId::from_u128(7);
        let (_, raise) = brush.command(Kind::Sculpt, id, &[[0.0; 3]], false, 0.0);
        let (_, lower) = brush.command(Kind::Sculpt, id, &[[0.0; 3]], true, 0.0);
        assert_eq!((raise["tool"].as_str(), lower["tool"].as_str()), (Some("raise"), Some("lower")));
        let (_, place) = brush.command(Kind::Scatter, id, &[[0.0; 3]], false, 0.0);
        let (_, take) = brush.command(Kind::Scatter, id, &[[0.0; 3]], true, 0.0);
        assert!(place.get("erase").is_none() && take["erase"] == json!(true));
        let flatten = Brush { sculpt: Sculpt::Flatten, ..Brush::default() };
        let (_, params) = flatten.command(Kind::Sculpt, id, &[[0.0; 3]], true, 2.5);
        assert_eq!((params["tool"].as_str(), params["height"].as_f64()), (Some("flatten"), Some(2.5)), "flatten keeps to where the stroke began");
    }
}

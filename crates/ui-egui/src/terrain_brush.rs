//! The Scene view's ground brushes: Sculpt Terrain and Paint Terrain on the selected Terrain, and
//! Paint Scatter on the selected Scatter. A drag sends `terrain.sculpt`, `terrain.paint` or
//! `scatter.paint` with the points the pointer passed over, under one merge key, so a stroke is one
//! undo step. The brush's outline follows the ground under the pointer. The Terrain and Scatter
//! cards in the Inspector set the brush, and do the same work by keyboard.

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
}

impl Sculpt {
    const ALL: [Sculpt; 4] = [Sculpt::Raise, Sculpt::Lower, Sculpt::Smooth, Sculpt::Flatten];

    fn label(self) -> &'static str {
        match self {
            Sculpt::Raise => "Raise",
            Sculpt::Lower => "Lower",
            Sculpt::Smooth => "Smooth",
            Sculpt::Flatten => "Flatten",
        }
    }

    /// The command's name for it; the right button does the opposite of raising and lowering.
    fn tool(self, opposite: bool) -> &'static str {
        match (self, opposite) {
            (Sculpt::Raise, false) | (Sculpt::Lower, true) => "raise",
            (Sculpt::Lower, false) | (Sculpt::Raise, true) => "lower",
            (Sculpt::Smooth, _) => "smooth",
            (Sculpt::Flatten, _) => "flatten",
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
    /// What a card's button last did, or why it could not, read out by screen readers once the
    /// command has run.
    pub said: String,
}

impl Default for Brush {
    fn default() -> Self {
        Self { sculpt: Sculpt::Raise, radius: 4.0, strength: 0.5, falloff: 0.5, layer: 0, scatter_layer: 0, count: 3, erase: false, said: String::new() }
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
    Some((editor.selected?, kind))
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
    let hit = pointer.and_then(|p| {
        let (origin, direction) = ray(projector, p);
        bayleaf_engine::terrain_cmds::ground_hit(&editor.session, id, origin.to_array(), direction.to_array()).map(DVec3::from)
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
        outline(editor, ui, response.rect, projector, (id, hit), brush.radius);
    }
}

/// The brush's outline round `hit`, lying on the ground, and its middle.
fn outline(editor: &Editor, ui: &egui::Ui, rect: egui::Rect, projector: &Projector, (id, hit): (StableId, DVec3), radius: f32) {
    let t = theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(rect);
    let shown = |p: DVec3| projector.project((p - projector.origin).as_vec3());
    let points: Vec<egui::Pos2> = (0..=48)
        .filter_map(|i| {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            let around = hit + DVec3::new(a.cos(), 0.0, a.sin()) * f64::from(radius);
            let on = bayleaf_engine::terrain_cmds::ground_under(&editor.session, id, around.to_array()).map_or(around, DVec3::from);
            shown(on)
        })
        .collect();
    // A dark line under the light one, so the outline shows over light and dark ground alike.
    painter.add(egui::Shape::line(points.clone(), egui::Stroke::new(3.5, t.backdrop)));
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, t.accent)));
    if let Some(middle) = shown(hit) {
        painter.circle(middle, 2.5, t.accent, egui::Stroke::new(1.0, t.backdrop));
    }
}

/// What the Terrain card shows of the brush, and asks for.
pub(crate) struct TerrainCard {
    pub id: StableId,
    pub terrain: Terrain,
    pub brush: Brush,
    /// The object's middle in the world, where the keyboard's dabs go.
    pub middle: [f64; 3],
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
    let file = tf("Height map: {file}", &[("file", &card.terrain.heights)]);
    ui.add(egui::Label::new(egui::RichText::new(file).small().color(t.text_muted)).truncate());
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
    let hint = tl(
        "In the Scene view, choose Sculpt Terrain or Paint Terrain and drag over the ground; the right button sculpts the other way, the middle button moves the view.",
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

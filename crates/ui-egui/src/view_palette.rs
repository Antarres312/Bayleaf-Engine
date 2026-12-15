//! The Scene view's view palette: how the view draws the scene (a drawing mode: Lit, Unlit,
//! Wireframe, Lit with Wireframe, Normals or Lighting Only) and what it draws over it (the
//! overlays: Grid, Colliders, Skeletons, Effects, Icons, Camera Lines, Script Drawings and, with
//! the navigation module, Navigation). Like the tool palette it sits on any edge of the view and is dragged there
//! by its grip; the toolbar's View Palette button shows or hides it, and the layout remembers it.
//!
//! Keys, while the view has focus: 1 to 6 choose the drawing modes; Shift with G, C, J, E, I, L, D
//! and N turn the overlays on and off. Each change is said to screen readers.

use bayleaf_render::DrawMode;
use egui::{Pos2, Rect, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::scene_tools::{BUTTON, GAP, GRIP, PADDING, SPACING, place_at, placed};
use crate::scene_view::SceneView;
use crate::theme;

/// What the view draws over the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Overlays {
    pub grid: bool,
    /// Outlines every collider and character, not only the selected objects'.
    pub colliders: bool,
    /// Draws the skeleton of every animated model, not only the selected objects'.
    pub skeletons: bool,
    /// Shows the scene's post-processing; off, the plain picture.
    pub effects: bool,
    /// The light and camera icons.
    pub icons: bool,
    /// The lines that show what each camera sees.
    pub view_lines: bool,
    /// Draws the ground the Navigation Areas baked, and where each agent is going while the game plays.
    pub navigation: bool,
    /// Draws what scripts draw (`crate::script_drawings`).
    pub scripts: bool,
}

impl Default for Overlays {
    fn default() -> Self {
        Self { grid: true, colliders: false, skeletons: false, effects: true, icons: true, view_lines: true, navigation: false, scripts: true }
    }
}

/// One overlay of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overlay {
    Grid,
    Colliders,
    Skeletons,
    Effects,
    Icons,
    ViewLines,
    Scripts,
    Navigation,
}

impl Overlay {
    pub const ALL: [Overlay; 8] = [
        Overlay::Grid,
        Overlay::Colliders,
        Overlay::Skeletons,
        Overlay::Effects,
        Overlay::Icons,
        Overlay::ViewLines,
        Overlay::Scripts,
        Overlay::Navigation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Overlay::Grid => "Grid",
            Overlay::Colliders => "Colliders",
            Overlay::Skeletons => "Skeletons",
            Overlay::Effects => "Effects",
            Overlay::Icons => "Icons",
            Overlay::ViewLines => "Camera Lines",
            Overlay::Scripts => "Script Drawings",
            Overlay::Navigation => "Navigation",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Overlay::Grid => "Draw the ground grid",
            Overlay::Colliders => "Outline every physics shape; selected objects always show theirs",
            Overlay::Skeletons => "Draw the joints of every model with a skeleton; selected objects always show theirs",
            Overlay::Effects => "Show the scene's post-processing (its settings name the asset); off, the plain picture",
            Overlay::Icons => "Draw the light and camera icons",
            Overlay::ViewLines => "Draw the lines that show what each camera sees",
            Overlay::Scripts => "Draw the lines, shapes and labels scripts draw, also outside play",
            Overlay::Navigation => "Draw the ground the Navigation Areas baked, and the way each agent is going while the game plays",
        }
    }

    /// The key that turns it on and off, with Shift.
    pub fn key(self) -> egui::Key {
        match self {
            Overlay::Grid => egui::Key::G,
            Overlay::Colliders => egui::Key::C,
            Overlay::Skeletons => egui::Key::J,
            Overlay::Effects => egui::Key::E,
            Overlay::Icons => egui::Key::I,
            Overlay::ViewLines => egui::Key::L,
            Overlay::Scripts => egui::Key::D,
            Overlay::Navigation => egui::Key::N,
        }
    }

    pub fn get(self, overlays: &Overlays) -> bool {
        match self {
            Overlay::Grid => overlays.grid,
            Overlay::Colliders => overlays.colliders,
            Overlay::Skeletons => overlays.skeletons,
            Overlay::Effects => overlays.effects,
            Overlay::Icons => overlays.icons,
            Overlay::ViewLines => overlays.view_lines,
            Overlay::Scripts => overlays.scripts,
            Overlay::Navigation => overlays.navigation,
        }
    }

    fn flip(self, overlays: &mut Overlays) {
        let field = match self {
            Overlay::Grid => &mut overlays.grid,
            Overlay::Colliders => &mut overlays.colliders,
            Overlay::Skeletons => &mut overlays.skeletons,
            Overlay::Effects => &mut overlays.effects,
            Overlay::Icons => &mut overlays.icons,
            Overlay::ViewLines => &mut overlays.view_lines,
            Overlay::Scripts => &mut overlays.scripts,
            Overlay::Navigation => &mut overlays.navigation,
        };
        *field = !*field;
    }
}

/// What the layout keeps of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Remembered {
    pub shown: bool,
    pub mode: DrawMode,
    pub overlays: Overlays,
}

impl Default for Remembered {
    fn default() -> Self {
        Self { shown: true, mode: DrawMode::Lit, overlays: Overlays::default() }
    }
}

/// The overlays offered: Navigation only with its module built.
fn offered() -> Vec<Overlay> {
    let navigation = bayleaf_engine::modules::module("navigation").is_some_and(|m| m.built);
    Overlay::ALL.into_iter().filter(|o| *o != Overlay::Navigation || navigation).collect()
}

/// The key that chooses each drawing mode.
fn mode_key(mode: DrawMode) -> egui::Key {
    [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6][mode.index().round() as usize % 6]
}

fn mode_hint(mode: DrawMode) -> &'static str {
    match mode {
        DrawMode::Lit => "Draw the scene as the game shows it",
        DrawMode::Unlit => "Draw each surface in its own colour, without light or shade",
        DrawMode::Wireframe => "Draw only the edges of the shapes' triangles",
        DrawMode::LitWireframe => "Draw the scene lit, with the edges of the shapes' triangles over it",
        DrawMode::Normals => "Colour each surface by the way it faces",
        DrawMode::Lighting => "Draw only the light falling on the surfaces, on plain grey",
    }
}

fn say_mode(view: &mut SceneView, mode: DrawMode, now: f64) {
    view.say(tf("Drawing mode: {mode}", &[("mode", tl(mode.label()))]), now);
}

fn say_overlay(view: &mut SceneView, overlay: Overlay, now: f64) {
    let text = if overlay.get(&view.overlays) { "{overlay} shown" } else { "{overlay} hidden" };
    view.say(tf(text, &[("overlay", tl(overlay.label()))]), now);
}

/// The palette's keys, while the view has focus.
pub(crate) fn keys(view: &mut SceneView, ui: &egui::Ui) {
    let now = ui.input(|i| i.time);
    for mode in DrawMode::ALL {
        if ui.input(|i| i.modifiers.is_none() && i.key_pressed(mode_key(mode))) && view.mode != mode {
            view.mode = mode;
            say_mode(view, mode, now);
        }
    }
    for overlay in offered() {
        if ui.input(|i| i.modifiers.matches_exact(egui::Modifiers::SHIFT) && i.key_pressed(overlay.key())) {
            overlay.flip(&mut view.overlays);
            say_overlay(view, overlay, now);
        }
    }
}

/// The palette's size with `buttons` buttons in two groups, in a row when `horizontal`.
fn palette_size(buttons: usize, horizontal: bool) -> egui::Vec2 {
    let main = PADDING * 2.0 + GRIP + buttons as f32 * BUTTON + GAP + (buttons + 1) as f32 * SPACING;
    let across = BUTTON + PADDING * 2.0;
    if horizontal { vec2(main, across) } else { vec2(across, main) }
}

/// `area` moved along its edge of `view` off `other` (the tool palette), when they overlap and
/// there is room.
fn clear_of(area: Rect, other: Rect, view: Rect, horizontal: bool) -> Rect {
    if !area.intersects(other) {
        return area;
    }
    let inner = view.shrink(crate::scene_tools::MARGIN);
    let gap = crate::scene_tools::MARGIN;
    if horizontal {
        let after = area.translate(vec2(other.right() + gap - area.left(), 0.0));
        let before = area.translate(vec2(other.left() - gap - area.right(), 0.0));
        if after.right() <= inner.right() {
            after
        } else if before.left() >= inner.left() {
            before
        } else {
            area
        }
    } else {
        let after = area.translate(vec2(0.0, other.bottom() + gap - area.top()));
        let before = area.translate(vec2(0.0, other.top() - gap - area.bottom()));
        if after.bottom() <= inner.bottom() {
            after
        } else if before.top() >= inner.top() {
            before
        } else {
            area
        }
    }
}

/// The palette at its place on an edge of `view_rect`, kept off the tool palette's `tools` area.
pub(crate) fn palette(ui: &mut egui::Ui, view: &mut SceneView, editor: &mut Editor, view_rect: Rect, tools: Rect) {
    if !view.palette_shown {
        return;
    }
    let overlays = offered();
    let t = theme::tokens(ui);
    let count = DrawMode::ALL.len() + overlays.len();
    let size = |horizontal: bool| palette_size(count, horizontal);
    let place = editor.personalization.view_palette;
    let horizontal = place.edge.is_horizontal();
    let area = clear_of(placed(view_rect, size(horizontal), place), tools, view_rect, horizontal);
    let painter = ui.painter_at(view_rect);
    painter.rect(area, theme::RADIUS, t.panel, Stroke::new(1.0, t.divider), egui::StrokeKind::Inside);

    let inner = area.shrink(PADDING);
    let grip_rect = if horizontal { Rect::from_min_size(inner.min, vec2(GRIP, BUTTON)) } else { Rect::from_min_size(inner.min, vec2(BUTTON, GRIP)) };
    let grip = ui.interact(grip_rect, egui::Id::unique("bayleaf view palette grip"), egui::Sense::click_and_drag());
    let name = tl("Move View Palette");
    grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let where_now = tl(place.edge.label());
    ui.ctx().accesskit_node_builder(grip.id, |node| node.set_value(where_now));
    let mut moved = None;
    if grip.dragged()
        && let Some(pointer) = grip.interact_pointer_pos()
    {
        moved = Some(place_at(view_rect, pointer, size));
    }
    if grip.has_focus() {
        for key in [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight] {
            if ui.input(|i| i.key_pressed(key)) {
                moved = Some(crate::scene_tools::nudged(moved.unwrap_or(place), key));
            }
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(grip.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
    }
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(if grip.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
    let dots = if grip.hovered() || grip.dragged() || grip.has_focus() { t.text } else { t.text_muted };
    for i in 0..3 {
        for j in 0..2 {
            let (a, b) = ((i as f32 - 1.0) * 5.0, (j as f32 - 0.5) * 4.0);
            let offset = if horizontal { vec2(b, a) } else { vec2(a, b) };
            painter.circle_filled(grip_rect.center() + offset, 1.2, dots);
        }
    }
    if grip.has_focus() {
        painter.rect_stroke(grip_rect.expand(1.0), theme::RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    let grip = grip.on_hover_text(tl("Drag to another place on any edge of the view; with the keyboard, the arrows move it along an edge and onto the others"));
    if let Some(moved) = moved.filter(|m| *m != place) {
        editor.personalization.view_palette = moved;
        grip.ctx.request_repaint();
    }

    let (layout, spacing) = if horizontal {
        (egui::Layout::left_to_right(egui::Align::Center), vec2(SPACING, 0.0))
    } else {
        (egui::Layout::top_down(egui::Align::Center), vec2(0.0, SPACING))
    };
    let now = ui.input(|i| i.time);
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(layout), |ui| {
        ui.spacing_mut().item_spacing = spacing;
        ui.allocate_exact_size(grip_rect.size(), egui::Sense::hover());
        for mode in DrawMode::ALL {
            let key = mode_key(mode).name();
            let hint = tf("{option} ({key}): {hint}", &[("option", tl(mode.label())), ("key", key), ("hint", tl(mode_hint(mode)))]);
            if button(ui, tl(mode.label()), egui::Role::RadioButton, view.mode == mode, key, &hint, |p, r, s| draw_mode_icon(p, mode, r, s)).clicked()
                && view.mode != mode
            {
                view.mode = mode;
                say_mode(view, mode, now);
            }
        }
        let (gap, _) = ui.allocate_exact_size(if horizontal { vec2(GAP, BUTTON) } else { vec2(BUTTON, GAP) }, egui::Sense::hover());
        let line = Stroke::new(1.0, t.divider);
        if horizontal {
            ui.painter().vline(gap.center().x, gap.y_range().shrink(4.0), line);
        } else {
            ui.painter().hline(gap.x_range().shrink(4.0), gap.center().y, line);
        }
        for overlay in overlays {
            let key = format!("Shift+{}", overlay.key().name());
            let hint = tf("{option} ({key}): {hint}", &[("option", tl(overlay.label())), ("key", &key), ("hint", tl(overlay.hint()))]);
            let on = overlay.get(&view.overlays);
            if button(ui, tl(overlay.label()), egui::Role::CheckBox, on, &key, &hint, |p, r, s| draw_overlay_icon(p, overlay, r, s)).clicked() {
                overlay.flip(&mut view.overlays);
                say_overlay(view, overlay, now);
            }
        }
    });
}

/// One option's button: its picture, filled in the accent colour while it is on; a radio button
/// (drawing modes) or a check box (overlays) to screen readers, with its key.
fn button(ui: &mut egui::Ui, label: &str, role: egui::Role, on: bool, key: &str, hint: &str, icon: impl Fn(&egui::Painter, Rect, Stroke)) -> egui::Response {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(role, true, on, label));
    let key = key.to_owned();
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(key));
    let fill = if on {
        t.accent
    } else if response.is_pointer_button_down_on() {
        t.control_active
    } else if response.hovered() {
        t.control_hover
    } else {
        t.panel
    };
    let ink = if on { t.on_accent } else { t.text };
    let painter = ui.painter();
    painter.rect_filled(rect, theme::RADIUS, fill);
    if response.has_focus() {
        painter.rect_stroke(rect.expand(1.0), theme::RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    icon(painter, rect.shrink(7.0), Stroke::new(1.6, ink));
    response.on_hover_text(hint)
}

/// A drawing mode's picture: a ball drawn that way.
fn draw_mode_icon(painter: &egui::Painter, mode: DrawMode, r: Rect, stroke: Stroke) {
    let c = r.center();
    let radius = r.width().min(r.height()) * 0.5;
    let color = stroke.color;
    let wires = |painter: &egui::Painter, s: Stroke| {
        painter.circle_stroke(c, radius, s);
        painter.line_segment([pos2(c.x - radius, c.y), pos2(c.x + radius, c.y)], s);
        let ring: Vec<Pos2> = (0..=24)
            .map(|i| {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                pos2(c.x + a.cos() * radius * 0.4, c.y + a.sin() * radius)
            })
            .collect();
        painter.add(egui::Shape::line(ring, s));
    };
    match mode {
        DrawMode::Lit => {
            painter.circle_filled(c, radius, color.gamma_multiply(0.45));
            painter.circle_filled(c + vec2(-radius * 0.3, -radius * 0.3), radius * 0.55, color);
        }
        DrawMode::Unlit => {
            painter.circle_filled(c, radius, color);
        }
        DrawMode::Wireframe => wires(painter, stroke),
        DrawMode::LitWireframe => {
            painter.circle_filled(c, radius, color.gamma_multiply(0.35));
            wires(painter, stroke);
        }
        DrawMode::Normals => {
            painter.circle_stroke(c, radius, Stroke::new(1.0, color));
            for a in [-2.3f32, -1.57, -0.8] {
                let at = c + vec2(a.cos(), a.sin()) * radius;
                painter.line_segment([at, c + vec2(a.cos(), a.sin()) * radius * 1.45], stroke);
            }
        }
        DrawMode::Lighting => {
            painter.circle_stroke(c, radius * 0.45, stroke);
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment([c + dir * radius * 0.7, c + dir * radius], stroke);
            }
        }
    }
}

/// An overlay's picture.
fn draw_overlay_icon(painter: &egui::Painter, overlay: Overlay, r: Rect, stroke: Stroke) {
    let c = r.center();
    let (w, h) = (r.width() * 0.5, r.height() * 0.5);
    match overlay {
        Overlay::Grid => {
            for i in 0..4 {
                let f = i as f32 / 3.0;
                painter.line_segment([pos2(r.left() + f * r.width(), r.top()), pos2(r.left() + f * r.width(), r.bottom())], stroke);
                painter.line_segment([pos2(r.left(), r.top() + f * r.height()), pos2(r.right(), r.top() + f * r.height())], stroke);
            }
        }
        Overlay::Colliders => {
            let shape = r.shrink(1.0);
            let corners = [shape.left_top(), shape.right_top(), shape.right_bottom(), shape.left_bottom(), shape.left_top()];
            for side in corners.windows(2) {
                painter.add(egui::Shape::dashed_line(&[side[0], side[1]], stroke, 3.0, 2.0));
            }
        }
        Overlay::Skeletons => {
            let joints = [pos2(c.x, r.top()), c, pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())];
            painter.line_segment([joints[0], joints[1]], stroke);
            painter.line_segment([joints[1], joints[2]], stroke);
            painter.line_segment([joints[1], joints[3]], stroke);
            for joint in joints {
                painter.circle_filled(joint, 2.0, stroke.color);
            }
        }
        Overlay::Effects => {
            // A four-pointed sparkle.
            let points = (0..8).map(|i| {
                let a = i as f32 / 8.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let reach = if i % 2 == 0 { 1.0 } else { 0.3 };
                c + vec2(a.cos() * w, a.sin() * h) * reach
            });
            let mut outline: Vec<Pos2> = points.collect();
            outline.push(outline[0]);
            painter.add(egui::Shape::line(outline, stroke));
        }
        Overlay::Icons => {
            // A light bulb.
            painter.circle_stroke(pos2(c.x, c.y - h * 0.25), w * 0.6, stroke);
            painter.line_segment([pos2(c.x - w * 0.3, r.bottom() - h * 0.25), pos2(c.x + w * 0.3, r.bottom() - h * 0.25)], stroke);
            painter.line_segment([pos2(c.x - w * 0.2, r.bottom()), pos2(c.x + w * 0.2, r.bottom())], stroke);
        }
        Overlay::ViewLines => {
            // A camera's view opening out from its eye.
            let eye = pos2(r.left(), c.y);
            let (top, bottom) = (r.right_top(), r.right_bottom());
            painter.line_segment([eye, top], stroke);
            painter.line_segment([eye, bottom], stroke);
            painter.line_segment([top, bottom], stroke);
            painter.line_segment([pos2(c.x, c.y - h * 0.5), pos2(c.x, c.y + h * 0.5)], Stroke::new(1.0, stroke.color));
        }
        Overlay::Scripts => {
            // A pencil drawing a line.
            painter.line_segment([r.left_bottom(), pos2(c.x, r.bottom())], stroke);
            let (tip, end) = (pos2(c.x - w * 0.2, c.y + h * 0.6), r.right_top());
            painter.line_segment([tip, end], Stroke::new(stroke.width * 2.0, stroke.color));
            painter.circle_filled(tip, 1.5, stroke.color);
        }
        Overlay::Navigation => {
            let path = vec![r.left_bottom(), pos2(c.x - w * 0.3, c.y), pos2(c.x + w * 0.3, c.y + h * 0.4), r.right_top()];
            painter.add(egui::Shape::line(path, stroke));
            painter.circle_filled(r.right_top(), 2.2, stroke.color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_has_its_own_key() {
        let mut keys: Vec<String> = DrawMode::ALL.iter().map(|m| mode_key(*m).name().to_owned()).collect();
        keys.extend(Overlay::ALL.iter().map(|o| format!("Shift+{}", o.key().name())));
        let count = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), count, "two options share a key");
    }

    #[test]
    fn the_palette_steps_off_the_tool_palette_on_the_same_edge() {
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let tools = Rect::from_min_size(pos2(8.0, 8.0), vec2(38.0, 200.0));
        let mine = Rect::from_min_size(pos2(8.0, 8.0), vec2(38.0, 300.0));
        let moved = clear_of(mine, tools, view, false);
        assert!(!moved.intersects(tools) && view.contains_rect(moved), "{moved:?}");
        let apart = Rect::from_min_size(pos2(700.0, 8.0), vec2(38.0, 300.0));
        assert_eq!(clear_of(apart, tools, view, false), apart, "apart, it stays");
    }

    #[test]
    fn layouts_saved_before_the_palette_bring_it_back_shown_and_lit() {
        let remembered: Remembered = ron::from_str("()").unwrap();
        assert_eq!(remembered, Remembered::default());
        assert!(remembered.shown && remembered.overlays.grid && !remembered.overlays.colliders);
    }
}

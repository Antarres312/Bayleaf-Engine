//! The colour stops of a Value to Color, on its node in the Graph panel and in the Inspector: a bar
//! of the colours they make, a marker under it for each stop, and a row for the chosen stop.
//!
//! A marker is chosen by a click or by Tab (each takes the keyboard focus) and moved by dragging it
//! or with the arrow keys (Shift for finer steps); Delete removes it. A click on the bar adds a stop
//! there in the colour the bar has there, as Add Stop does in the middle of the widest gap. The row
//! sets the chosen stop's position and colour (with alpha) and removes it. Edits come back as the
//! whole list, which the caller sets with `graph.node.set` on `stops`, so they undo like any other
//! graph edit: a drag or typing is one step, and when it ends the stops are put in order of
//! position, the chosen one staying chosen.

use bayleaf_engine::graph::{MAX_STOPS, Stop};
use bayleaf_render::material::{ramp_color, sort_stops};
use egui::{Rect, Sense, pos2, vec2};

use crate::i18n::{tf, tl};
use crate::theme::{self, Tokens};

/// How large the editor's parts are.
#[derive(Clone, Copy)]
pub(crate) struct Sizes {
    bar: f32,
    markers: f32,
    row: f32,
    /// The chosen stop's row says its name (there is room for it).
    named: bool,
}

/// On a node, where it takes two of the node's rows.
pub(crate) const ON_NODE: Sizes = Sizes { bar: 14.0, markers: 10.0, row: 22.0, named: false };
/// In the Inspector.
pub(crate) const IN_PANEL: Sizes = Sizes { bar: 24.0, markers: 14.0, row: theme::ROW_HEIGHT, named: true };

/// Width of a stop's marker.
const MARKER: f32 = 10.0;
/// How far an arrow key moves a stop, and with Shift.
const KEY_STEP: f32 = 0.01;
const FINE_STEP: f32 = 0.001;

/// Height of the editor with `sizes`.
pub(crate) fn height(sizes: Sizes) -> f32 {
    sizes.bar + sizes.markers + 4.0 + sizes.row
}

/// What the editor did this frame: the stops as they are now when they changed, and whether the
/// gesture that changed them is over (the next change is a step of its own).
#[derive(Default)]
pub(crate) struct Edited {
    pub stops: Option<Vec<Stop>>,
    pub ended: bool,
}

/// Draws the editor for `stops` (as the node keeps them, never empty) with `interpolation` (of
/// `material::INTERPOLATIONS`) in `rect`, keeping which stop is chosen under `id`.
pub(crate) fn show(ui: &mut egui::Ui, rect: Rect, id: egui::Id, stops: &[Stop], interpolation: usize, sizes: Sizes) -> Edited {
    let t = theme::tokens(ui);
    let mut stops = stops.to_vec();
    if stops.is_empty() {
        return Edited::default();
    }
    let chosen_id = id.with("chosen");
    let mut chosen = ui.data(|d| d.get_temp::<usize>(chosen_id)).unwrap_or(0).min(stops.len() - 1);
    let mut changed = false;
    let mut ended = false;

    // The bar, inset by half a marker so stops at 0 and 1 show whole.
    let bar = Rect::from_min_size(rect.min + vec2(MARKER / 2.0, 0.0), vec2((rect.width() - MARKER).max(8.0), sizes.bar));
    let mut sorted = stops.clone();
    sort_stops(&mut sorted);
    let described = describe(&sorted);
    let bar_response = ui.interact(bar, id.with("bar"), Sense::CLICK);
    bar_response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            ui.is_enabled(),
            tf("Color stops: {stops}. A click on the bar adds a stop there", &[("stops", &described)]),
        )
    });
    crate::graph_view::screen_bounds(ui, &bar_response);
    paint_bar(ui.painter(), t, bar, &sorted, interpolation);
    let bar_response = bar_response.on_hover_text(tl("Click to add a stop here, in the colour the bar has here"));
    if bar_response.clicked()
        && stops.len() < MAX_STOPS
        && let Some(at) = bar_response.interact_pointer_pos()
    {
        let position = ((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        stops.push(Stop::new(position, ramp_color(&sorted, interpolation, position)));
        chosen = stops.len() - 1;
        changed = true;
        ended = true;
    }

    // A marker under the bar for each stop.
    let marker_top = bar.bottom() + 1.0;
    let mut remove = None;
    for i in 0..stops.len() {
        let Some(stop) = stops.get(i).copied() else { continue };
        let x = bar.left() + stop.position.clamp(0.0, 1.0) * bar.width();
        let marker = Rect::from_min_size(pos2(x - MARKER / 2.0, marker_top), vec2(MARKER, sizes.markers));
        let response = ui.interact(marker, id.with(("stop", i)), Sense::click_and_drag());
        if response.clicked() || response.drag_started() || response.gained_focus() {
            chosen = i;
        }
        if response.dragged()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(moved) = stops.get_mut(i)
        {
            moved.position = ((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            changed = true;
        }
        if response.drag_stopped() || response.lost_focus() {
            ended = true;
        }
        if response.has_focus() {
            // The arrow keys move the stop rather than the focus.
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            // Taken here, so the graph does not also move or delete its selected nodes with them.
            let (left, right, fine, delete) = ui.input_mut(|input| {
                let fine = input.modifiers.shift;
                let mods = input.modifiers;
                (
                    input.consume_key(mods, egui::Key::ArrowLeft),
                    input.consume_key(mods, egui::Key::ArrowRight),
                    fine,
                    input.consume_key(mods, egui::Key::Delete) | input.consume_key(mods, egui::Key::Backspace),
                )
            });
            let step = if fine { FINE_STEP } else { KEY_STEP };
            let by = f32::from(u8::from(right)) * step - f32::from(u8::from(left)) * step;
            if by != 0.0
                && let Some(moved) = stops.get_mut(i)
            {
                moved.position = (moved.position + by).clamp(0.0, 1.0);
                changed = true;
            }
            if delete && stops.len() > 1 {
                remove = Some(i);
            }
        }
        let name = stop_name(i, &stop);
        response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(stop.position), name.as_str()));
        crate::graph_view::screen_bounds(ui, &response);
        let response = response.on_hover_text(tl("Drag, or use the arrow keys (Shift for finer steps), to move this stop; Delete removes it"));
        paint_marker(ui.painter(), t, marker, stop.color, i == chosen, response.has_focus());
    }

    // The chosen stop's position and colour, and the buttons that remove it and add another.
    let row = Rect::from_min_size(pos2(rect.left(), marker_top + sizes.markers + 3.0), vec2(rect.width(), sizes.row));
    let mut left = row.left();
    let gap = 4.0;
    let n = (chosen + 1).to_string();
    if sizes.named {
        let label = tf("Stop {n}", &[("n", &n)]);
        let width = 52.0;
        ui.put(Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height())), egui::Label::new(egui::RichText::new(label).color(t.text)).truncate());
        left += width + gap;
    }
    let buttons = 2.0 * (row.height() + gap);
    let color_width = if sizes.named { 56.0 } else { 40.0 };
    let field_width = (row.right() - left - buttons - color_width - gap).max(36.0);
    if let Some(stop) = stops.get_mut(chosen) {
        let mut position = stop.position;
        let field = ui.put(
            Rect::from_min_size(pos2(left, row.top()), vec2(field_width, row.height())),
            egui::DragValue::new(&mut position).range(0.0..=1.0).speed(0.005).max_decimals(3),
        );
        let field = field.on_hover_text(tl("Where the stop lies, from 0 to 1"));
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tf("Position of stop {n}", &[("n", &n)])));
        crate::graph_view::screen_bounds(ui, &field);
        if field.changed() && position.is_finite() {
            stop.position = position.clamp(0.0, 1.0);
            changed = true;
        }
        ended |= field.drag_stopped() || field.lost_focus();
        left += field_width + gap;

        let swatch = Rect::from_min_size(pos2(left, row.top()), vec2(color_width, row.height()));
        let [r, g, b, a] = stop.color.map(|c| c.clamp(0.0, 1.0));
        let mut rgba = egui::Rgba::from_rgba_unmultiplied(r, g, b, a);
        let button = ui.put(swatch, |ui: &mut egui::Ui| {
            ui.spacing_mut().interact_size = swatch.size();
            egui::color_picker::color_edit_button_rgba(ui, &mut rgba, egui::color_picker::Alpha::OnlyBlend)
        });
        let button = button.on_hover_text(format!("R {:.2}  G {:.2}  B {:.2}  A {:.2}", rgba.r(), rgba.g(), rgba.b(), rgba.a()));
        ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tf("Color of stop {n}", &[("n", &n)])));
        crate::graph_view::screen_bounds(ui, &button);
        // egui goes through HSV every frame, so only a real edit counts.
        if button.changed() {
            let alpha = rgba.a();
            let [r, g, b] = if alpha > 0.0 { [rgba.r() / alpha, rgba.g() / alpha, rgba.b() / alpha] } else { [0.0; 3] };
            stop.color = [r, g, b, alpha].map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 });
            changed = true;
        }
        ended |= button.clicked_elsewhere();
        left += color_width + gap;
    }
    let side = row.height();
    let remove_rect = Rect::from_min_size(pos2(left, row.top()), vec2(side, side));
    let can_remove = stops.len() > 1;
    let removed = ui.put(remove_rect, egui::Button::new("−").min_size(vec2(side, side))).on_hover_text(tl("Remove this stop"));
    ui.ctx().accesskit_node_builder(removed.id, |node| node.set_label(tf("Remove stop {n}", &[("n", &n)])));
    crate::graph_view::screen_bounds(ui, &removed);
    if removed.clicked() && can_remove {
        remove = Some(chosen);
    }
    left += side + gap;
    let add_rect = Rect::from_min_size(pos2(left, row.top()), vec2(side, side));
    let can_add = stops.len() < MAX_STOPS;
    let added = ui.add_enabled_ui(can_add, |ui| ui.put(add_rect, egui::Button::new("+").min_size(vec2(side, side)))).inner;
    let added = added
        .on_hover_text(tl("Add a stop in the middle of the widest gap between stops"))
        .on_disabled_hover_text(tf("A Value to Color has at most {n} stops", &[("n", &MAX_STOPS.to_string())]));
    ui.ctx().accesskit_node_builder(added.id, |node| node.set_label(tl("Add Stop").to_owned()));
    crate::graph_view::screen_bounds(ui, &added);
    if added.clicked() && can_add {
        let position = widest_gap(&sorted);
        stops.push(Stop::new(position, ramp_color(&sorted, interpolation, position)));
        chosen = stops.len() - 1;
        changed = true;
        ended = true;
    }
    if let Some(i) = remove.filter(|_| stops.len() > 1) {
        stops.remove(i);
        chosen = chosen.min(stops.len() - 1);
        changed = true;
        ended = true;
    }
    // When a gesture ends, the stops go in order of position, the chosen one staying chosen.
    if ended {
        let mut order: Vec<usize> = (0..stops.len()).collect();
        order.sort_by(|a, b| stops[*a].position.total_cmp(&stops[*b].position));
        if order.iter().enumerate().any(|(at, from)| at != *from) {
            chosen = order.iter().position(|from| *from == chosen).unwrap_or(0);
            stops = order.iter().filter_map(|from| stops.get(*from).copied()).collect();
            changed = true;
        }
    }
    ui.data_mut(|d| d.insert_temp(chosen_id, chosen));
    Edited { stops: changed.then_some(stops), ended }
}

/// The stops for assistive technology: each one's place and colour, in order.
pub(crate) fn describe(sorted: &[Stop]) -> String {
    sorted
        .iter()
        .map(|s| tf("{color} at {position}", &[("color", &color_text(s.color)), ("position", &format!("{:.2}", s.position))]))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Stop `i`'s name: its number, colour and place.
fn stop_name(i: usize, stop: &Stop) -> String {
    tf("Stop {n}, {color}", &[("n", &(i + 1).to_string()), ("color", &color_text(stop.color))])
}

/// A colour in words a screen reader can say: its channels, and its opacity when it is not opaque.
fn color_text([r, g, b, a]: [f32; 4]) -> String {
    let rgb = tf("red {r}, green {g}, blue {b}", &[("r", &format!("{r:.2}")), ("g", &format!("{g:.2}")), ("b", &format!("{b:.2}"))]);
    if a < 1.0 { tf("{rgb}, opacity {a}", &[("rgb", &rgb), ("a", &format!("{a:.2}"))]) } else { rgb }
}

/// The middle of the widest gap between stops in order (or of the ends of the bar and the stops).
fn widest_gap(sorted: &[Stop]) -> f32 {
    let mut edges: Vec<f32> = vec![0.0];
    edges.extend(sorted.iter().map(|s| s.position));
    edges.push(1.0);
    edges.windows(2).map(|w| (w[1] - w[0], (w[0] + w[1]) / 2.0)).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.5, |(_, middle)| middle)
}

/// A colour with alpha (linear) as egui paints it.
fn shown(color: [f32; 4]) -> egui::Color32 {
    let [r, g, b, a] = color.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 });
    egui::Rgba::from_rgba_unmultiplied(r, g, b, a).into()
}

/// The ramp across `rect`, over squares that show where it lets what is behind through.
fn paint_bar(painter: &egui::Painter, t: &Tokens, rect: Rect, sorted: &[Stop], interpolation: usize) {
    let cell = (rect.height() / 2.0).max(2.0);
    painter.rect_filled(rect, 0.0, t.surface);
    let (columns, rows) = ((rect.width() / cell).ceil() as usize, 2);
    for col in 0..columns {
        for row in 0..rows {
            if (col + row) % 2 == 0 {
                let min = pos2(rect.left() + col as f32 * cell, rect.top() + row as f32 * cell);
                let square = Rect::from_min_size(min, vec2(cell, cell)).intersect(rect);
                painter.rect_filled(square, 0.0, t.backdrop);
            }
        }
    }
    // One slice a point wide, coloured as the shader colours that value.
    let slices = rect.width().max(1.0).ceil() as usize;
    for i in 0..slices {
        let left = rect.left() + i as f32;
        let value = (i as f32 + 0.5) / slices as f32;
        let slice = Rect::from_min_max(pos2(left, rect.top()), pos2((left + 1.0).min(rect.right()), rect.bottom()));
        painter.rect_filled(slice, 0.0, shown(ramp_color(sorted, interpolation, value)));
    }
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, t.guide), egui::StrokeKind::Outside);
}

/// A stop's marker: a point up to the bar over a square of its colour; the chosen one taller and
/// outlined in the accent colour (not by colour alone), the focused one ringed.
fn paint_marker(painter: &egui::Painter, t: &Tokens, rect: Rect, color: [f32; 4], chosen: bool, focused: bool) {
    let top = pos2(rect.center().x, rect.top());
    let square = Rect::from_min_max(pos2(rect.left(), rect.top() + rect.height() * 0.4), rect.max);
    let outline = if chosen { egui::Stroke::new(2.0, t.accent) } else { egui::Stroke::new(1.0, t.text) };
    painter.add(egui::Shape::convex_polygon(
        vec![top, pos2(square.right(), square.top()), pos2(square.left(), square.top())],
        outline.color,
        egui::Stroke::NONE,
    ));
    painter.rect_filled(square, 1.0, shown([color[0], color[1], color[2], 1.0]));
    painter.rect_stroke(square, 1.0, outline, egui::StrokeKind::Inside);
    if chosen {
        painter.line_segment([pos2(square.left(), square.bottom() + 2.0), pos2(square.right(), square.bottom() + 2.0)], egui::Stroke::new(2.0, t.accent));
    }
    if focused {
        painter.rect_stroke(rect.expand(2.0), 2.0, egui::Stroke::new(1.5, t.focus), egui::StrokeKind::Outside);
    }
}

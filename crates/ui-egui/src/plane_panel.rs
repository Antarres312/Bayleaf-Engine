//! The points of a Mix on a Plane in animation states, left of the graph while one is selected: each
//! linked motion's point (X and Y) as two number fields, and a small picture of the plane with the
//! points on it. Changes go through `graph.node.set` on the node's `points`, a drag being one undo
//! step, so they undo like any other graph edit.

use bayleaf_engine::anim::states::{PLANE_INPUTS, PLANE_POINTS};
use bayleaf_engine::graph::{Graph, as_points};
use serde_json::json;

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, Tokens};

/// The Mix on a Plane among `selected`, when exactly one node is selected and it is one.
pub(crate) fn selected_plane(graph: &Graph, selected: &[u32]) -> Option<u32> {
    match selected {
        [one] => graph.nodes.iter().find(|n| n.id == *one && n.kind == "mixPlane").map(|n| n.id),
        _ => None,
    }
}

/// The node's points, each motion's from the node or else its default.
fn points_of(graph: &Graph, node: u32) -> Vec<[f32; 2]> {
    let own = graph.value(node, "points").and_then(as_points).unwrap_or_default();
    (0..PLANE_INPUTS.len()).map(|i| own.get(i).or_else(|| PLANE_POINTS.get(i)).copied().unwrap_or([0.0, 0.0])).collect()
}

/// Draws the panel for the Mix on a Plane `node`.
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, graph: &Graph, node: u32) {
    let t = theme::tokens(ui);
    let mut points = points_of(graph, node);
    let linked: Vec<usize> = (0..PLANE_INPUTS.len()).filter(|i| PLANE_INPUTS.get(*i).is_some_and(|pin| graph.link_into(node, pin).is_some())).collect();
    let mut changed = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        theme::headed(t, "Mix on a Plane").show(ui, |ui| {
            if linked.is_empty() {
                crate::hint::info(
                    ui,
                    tl("Mix on a Plane"),
                    tl("Link motions into it to place each at a point of the plane; X and Y pick where between them it plays."),
                );
                return;
            }
            plane_picture(ui, t, &points, &linked);
            ui.add_space(4.0);
            for &i in &linked {
                let Some(point) = points.get_mut(i) else { continue };
                let motion = tf("Motion {n}", &[("n", &(i + 1).to_string())]);
                ui.push_id(("plane point", i), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([70.0, theme::ROW_HEIGHT], egui::Label::new(egui::RichText::new(motion.as_str()).color(t.text)).truncate());
                        let [x, y] = point;
                        for (axis, value) in [("X", x), ("Y", y)] {
                            ui.label(egui::RichText::new(tl(axis)).color(t.text_muted));
                            let field = ui.add(crate::number::stepped(value, 0.1, |d| d.speed(0.01).max_decimals(3)));
                            ui.ctx()
                                .accesskit_node_builder(field.id, |n| n.set_label(tf("{motion} {axis}", &[("motion", motion.as_str()), ("axis", tl(axis))])));
                            changed |= field.changed() && value.is_finite();
                        }
                    });
                });
            }
        });
    });
    if changed {
        let value: Vec<[f32; 2]> = points;
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "points", "value": value }), Some(&format!("plane points {node}")));
    }
}

/// The plane with each linked motion's point on it, numbered, in a square fitting the points.
fn plane_picture(ui: &mut egui::Ui, t: &Tokens, points: &[[f32; 2]], linked: &[usize]) {
    let side = ui.available_width().clamp(80.0, 200.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let described = linked
        .iter()
        .filter_map(|i| {
            points.get(*i).map(|p| tf("Motion {n} at {x}, {y}", &[("n", &(i + 1).to_string()), ("x", &format!("{:.2}", p[0])), ("y", &format!("{:.2}", p[1]))]))
        })
        .collect::<Vec<_>>()
        .join("; ");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tf("Points on the plane: {points}", &[("points", &described)])));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, theme::SECTION_RADIUS, t.backdrop);
    let shown: Vec<[f32; 2]> = linked.iter().filter_map(|i| points.get(*i).copied()).collect();
    let (mut low, mut high) = ([-1.0f32, -1.0], [1.0f32, 1.0]);
    for p in &shown {
        for a in 0..2 {
            low[a] = low[a].min(p[a]);
            high[a] = high[a].max(p[a]);
        }
    }
    let inner = rect.shrink(12.0);
    let at = |p: [f32; 2]| {
        let fx = (p[0] - low[0]) / (high[0] - low[0]).max(f32::EPSILON);
        let fy = (p[1] - low[1]) / (high[1] - low[1]).max(f32::EPSILON);
        egui::pos2(inner.left() + fx * inner.width(), inner.bottom() - fy * inner.height())
    };
    // The axes through 0, then the points numbered as their motions.
    let origin = at([0.0, 0.0]);
    let axis = egui::Stroke::new(1.0, t.text_muted);
    painter.line_segment([egui::pos2(inner.left(), origin.y), egui::pos2(inner.right(), origin.y)], axis);
    painter.line_segment([egui::pos2(origin.x, inner.top()), egui::pos2(origin.x, inner.bottom())], axis);
    for &i in linked {
        let Some(p) = points.get(i) else { continue };
        let centre = at(*p);
        painter.circle_filled(centre, 7.0, t.accent);
        painter.text(centre, egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(10.0), t.on_accent);
    }
}

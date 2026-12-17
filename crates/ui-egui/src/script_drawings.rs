//! Scripts that draw: the shapes scripts draw for a frame (`bayleaf_engine::drawings`), painted over
//! the Scene view while its Script Drawings overlay is on, and over the Game view while the game
//! plays and its Script Drawings toggle is on. The engine runs the scripts' drawing events once a
//! frame, however many views paint them, with the editor's selection.

use std::sync::Arc;

use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_engine::drawings::{Drawn, LineStyle, Shape};
use egui::{Color32, Pos2, Stroke, vec2};

use crate::Editor;
use crate::gizmo::Projector;
use crate::theme;

/// Segments in a drawn circle.
const SEGMENTS: usize = 32;
/// Width of drawn lines, in points.
const LINE: f32 = 1.5;
/// Length of an arrow's head, in points.
const HEAD: f32 = 10.0;

/// What scripts drew, kept for the frame it was drawn in.
#[derive(Default)]
pub(crate) struct Cache {
    pass: Option<u64>,
    drawn: Arc<Vec<Drawn>>,
}

/// What scripts draw this frame: the engine runs their drawing events at most once a frame.
pub(crate) fn this_frame(editor: &mut Editor, ctx: &egui::Context) -> Arc<Vec<Drawn>> {
    let pass = ctx.cumulative_pass_nr();
    if editor.script_drawings.pass != Some(pass) {
        let selected = editor.selection();
        editor.script_drawings = Cache { pass: Some(pass), drawn: Arc::new(editor.session.draw_scripts(&selected)) };
    }
    Arc::clone(&editor.script_drawings.drawn)
}

/// Who drew the shapes [`paint`] paints, which says how they show where a surface covers them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawer {
    /// Scripts: each shape in its own line style ([`crate::overlay::styled_path`]).
    Scripts,
    /// A plugin's Scene view tool: its shapes are the tool's handles and cursors, which always show
    /// whole, as the editor's own tools' do.
    Tool,
}

/// Paints `drawn` as `projector` sees the world, inside `clip`: lines and points a surface covers
/// in the look of their line style ([`crate::overlay`]), or whole for a tool's; text always as
/// drawn, so it stays readable.
pub(crate) fn paint(ui: &egui::Ui, drawn: &[Drawn], projector: &Projector, clip: egui::Rect, drawer: Drawer) {
    let painter = ui.painter().with_clip_rect(clip);
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let at = |p: [f32; 3]| (DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])) - projector.origin).as_vec3();
    for d in drawn {
        let [r, g, b, a] = d.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let color = Color32::from_rgba_unmultiplied(r, g, b, a);
        let stroke = Stroke::new(LINE, color);
        let style = d.style;
        let line = |from: Vec3, to: Vec3| match drawer {
            Drawer::Scripts => crate::overlay::styled_path(&painter, projector, &[from, to], stroke, style),
            Drawer::Tool => crate::overlay::whole_path(&painter, projector, &[from, to], stroke),
        };
        match &d.shape {
            Shape::Line { from, to } => line(at(*from), at(*to)),
            Shape::Ray { from, direction } => line(at(*from), at(*from) + Vec3::from(*direction)),
            Shape::Arrow { from, to } => {
                let (from, to) = (at(*from), at(*to));
                line(from, to);
                if let (Some(a), Some(b)) = (projector.project(from), projector.project(to)) {
                    let back = (a - b).normalized() * HEAD;
                    if back.is_finite() {
                        let side = vec2(-back.y, back.x) * 0.5;
                        let (covered, style) = match drawer {
                            Drawer::Scripts => (projector.covered(to), style),
                            Drawer::Tool => (false, LineStyle::Solid),
                        };
                        crate::overlay::screen_line(&painter, [b, b + back + side], stroke, covered, style);
                        crate::overlay::screen_line(&painter, [b, b + back - side], stroke, covered, style);
                    }
                }
            }
            Shape::WireBox { center, size } => {
                let (c, h) = (at(*center), Vec3::from(*size) * 0.5);
                let corner =
                    |i: usize| c + h * Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 });
                for i in 0..8 {
                    for bit in [1, 2, 4] {
                        if i & bit == 0 {
                            line(corner(i), corner(i | bit));
                        }
                    }
                }
            }
            Shape::WireSphere { center, radius } => {
                let c = at(*center);
                for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                    circle(&line, c, u * *radius, v * *radius);
                }
            }
            Shape::WireCircle { center, normal, radius } => {
                let n = Vec3::from(*normal).try_normalize().unwrap_or(Vec3::Y);
                let u = n.any_orthonormal_vector();
                circle(&line, at(*center), u * *radius, n.cross(u) * *radius);
            }
            Shape::Point { at: p, size } => match drawer {
                Drawer::Scripts => crate::overlay::styled_dot(&painter, projector, at(*p), size * 0.5, (color, Stroke::NONE), style),
                Drawer::Tool => crate::overlay::whole_dot(&painter, projector, at(*p), size * 0.5, (color, Stroke::NONE)),
            },
            Shape::Text { at: p, text } => {
                if let Some(p) = projector.project(at(*p)) {
                    label(&painter, p, (text, font.clone()), color, t);
                }
            }
        }
    }
}

/// A circle around `center` through `center + u` and `center + v`.
fn circle(line: &impl Fn(Vec3, Vec3), center: Vec3, u: Vec3, v: Vec3) {
    let point = |i: usize| {
        let a = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        center + u * a.cos() + v * a.sin()
    };
    for i in 0..SEGMENTS {
        line(point(i), point(i + 1));
    }
}

/// Text in the script's colour on the panel colour, so it reads over any scene.
fn label(painter: &egui::Painter, at: Pos2, (text, font): (&str, egui::FontId), color: Color32, t: &theme::Tokens) {
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let rect = egui::Align2::CENTER_BOTTOM.anchor_size(at, galley.size()).expand(2.0);
    painter.rect_filled(rect, theme::RADIUS, t.panel.gamma_multiply(0.85));
    painter.galley(rect.min + vec2(2.0, 2.0), galley, color);
}

//! The Scene view's overlays in two looks: as seen, and where a surface covers them, in the same
//! colour fainter ([`theme::HIDDEN_OPACITY`]) and dashed, or hollow for marks and icons, so colour
//! is not the only sign. What covers what comes from the projector's depth picture
//! ([`Projector::depth`]); without one (no GPU, the Game view) everything shows as seen. Grips and
//! handles the pointer holds or is over always show whole.

use bayleaf_core::math::Vec3;
use bayleaf_render::depth_picture::Run;
use egui::{Color32, Painter, Pos2, Shape, Stroke};

use crate::gizmo::Projector;
use crate::theme;

/// `color` as it shows behind a surface.
pub(crate) fn faint(color: Color32) -> Color32 {
    color.gamma_multiply(theme::HIDDEN_OPACITY)
}

/// A line's look behind a surface: the same width and colour, fainter.
fn faint_stroke(stroke: Stroke) -> Stroke {
    Stroke::new(stroke.width, faint(stroke.color))
}

/// The screen lines through `points` (in the world, measured from the projector's origin) as
/// seen (`[0]`) and as covered (`[1]`). A segment with an end behind the camera is left out.
pub(crate) fn split(projector: &Projector, points: &[Vec3]) -> [Vec<Vec<Pos2>>; 2] {
    let mut out: [Vec<Vec<Pos2>>; 2] = [Vec::new(), Vec::new()];
    let mut current: Option<(bool, Vec<Pos2>)> = None;
    let flush = |current: &mut Option<(bool, Vec<Pos2>)>, out: &mut [Vec<Vec<Pos2>>; 2]| {
        if let Some((hidden, line)) = current.take()
            && line.len() >= 2
        {
            out[usize::from(hidden)].push(line);
        }
    };
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if projector.project(a).is_none() || projector.project(b).is_none() {
            flush(&mut current, &mut out);
            continue;
        }
        let runs = match projector.depth {
            Some(depth) => depth.runs(a, b, projector.origin),
            None => vec![Run { from: 0.0, to: 1.0, hidden: false }],
        };
        for run in runs {
            let (Some(from), Some(to)) = (projector.project(a.lerp(b, run.from)), projector.project(a.lerp(b, run.to))) else {
                flush(&mut current, &mut out);
                continue;
            };
            match &mut current {
                // Runs follow on from each other, and so do the segments of a path.
                Some((hidden, line)) if *hidden == run.hidden => line.push(to),
                _ => {
                    flush(&mut current, &mut out);
                    current = Some((run.hidden, vec![from, to]));
                }
            }
        }
    }
    flush(&mut current, &mut out);
    out
}

/// A line from `a` to `b` in the world (measured from the projector's origin), in two looks.
pub(crate) fn line(painter: &Painter, projector: &Projector, (a, b): (Vec3, Vec3), stroke: Stroke) {
    path(painter, projector, &[a, b], stroke);
}

/// Lines through `points` in turn, in two looks: covered parts faint and dashed.
pub(crate) fn path(painter: &Painter, projector: &Projector, points: &[Vec3], stroke: Stroke) {
    let [seen, hidden] = split(projector, points);
    for line in hidden {
        painter.extend(Shape::dashed_line(&line, faint_stroke(stroke), theme::HIDDEN_DASH, theme::HIDDEN_GAP));
    }
    for line in seen {
        painter.add(Shape::line(line, stroke));
    }
}

/// A line already dashed (`dash`, `gap`) as seen; its covered parts faint and thinner.
pub(crate) fn dashed(painter: &Painter, projector: &Projector, (a, b): (Vec3, Vec3), stroke: Stroke, (dash, gap): (f32, f32)) {
    let [seen, hidden] = split(projector, &[a, b]);
    let thin = Stroke::new((stroke.width * 0.6).max(1.0), faint(stroke.color));
    for line in hidden {
        painter.extend(Shape::dashed_line(&line, thin, dash, gap));
    }
    for line in seen {
        painter.extend(Shape::dashed_line(&line, stroke, dash, gap));
    }
}

/// A short line on screen (an arrow's head, a mark's tick) in the look of the point it belongs to.
pub(crate) fn screen_line(painter: &Painter, ends: [Pos2; 2], stroke: Stroke, hidden: bool) {
    if hidden {
        painter.extend(Shape::dashed_line(&ends, faint_stroke(stroke), theme::HIDDEN_DASH * 0.5, theme::HIDDEN_GAP * 0.5));
    } else {
        painter.line_segment(ends, stroke);
    }
}

/// Whether a mark (a grip, a dot, an icon) at `at` shows in the covered look: covered, and not
/// held or under the pointer (`lit`), which always shows whole.
pub(crate) fn hidden_mark(projector: &Projector, at: Vec3, lit: bool) -> bool {
    !lit && projector.covered(at)
}

/// A filled mark's fill and edge in its look: covered, it is hollow, outlined in its fill's colour,
/// fainter.
pub(crate) fn mark(fill: Color32, edge: Stroke, hidden: bool) -> (Color32, Stroke) {
    if hidden { (Color32::TRANSPARENT, Stroke::new(edge.width.max(1.5), faint(fill))) } else { (fill, edge) }
}

/// A round dot at `at` in the world, in its look.
pub(crate) fn dot(painter: &Painter, projector: &Projector, at: Vec3, radius: f32, (fill, edge): (Color32, Stroke)) {
    let Some(center) = projector.project(at) else { return };
    let (fill, edge) = mark(fill, edge, projector.covered(at));
    painter.circle(center, radius, fill, edge);
}

#[cfg(test)]
mod tests {
    use super::split;
    use crate::gizmo::Projector;
    use bayleaf_core::math::{DVec3, Mat4, Vec3};
    use egui::{Rect, pos2, vec2};

    #[test]
    fn a_path_behind_a_surface_splits_into_seen_and_covered_screen_lines_that_meet() {
        let view_proj = Mat4::perspective_rh(60f32.to_radians(), 1.0, 0.1, 100.0) * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let wall = view_proj.project_point3(Vec3::ZERO).z;
        // A wall over the left half of the view.
        let depths = (0..64 * 64).map(|i| if i % 64 < 32 { wall } else { 1.0 }).collect();
        let depth = bayleaf_render::DepthPicture::new(64, 64, view_proj, DVec3::ZERO, depths).unwrap();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
        let mut projector = Projector { view_proj, rect, eye: Vec3::new(0.0, 0.0, 5.0), origin: DVec3::ZERO, depth: None };
        let path = [Vec3::new(-1.5, 0.5, -1.0), Vec3::new(1.5, 0.5, -1.0), Vec3::new(1.5, -0.5, -1.0)];
        let [seen, hidden] = split(&projector, &path);
        assert!(hidden.is_empty() && seen.len() == 1, "without a depth picture everything is seen");
        projector.depth = Some(&depth);
        let [seen, hidden] = split(&projector, &path);
        assert_eq!((seen.len(), hidden.len()), (1, 1), "one part behind the wall, the rest beside it");
        assert!(hidden[0][0].x < seen[0][0].x, "the covered part is the one on the wall's side");
        assert!(hidden[0].last().unwrap().distance(seen[0][0]) < 0.01, "the two looks meet with no gap");
        assert_eq!(seen[0].len(), 3, "the seen part goes on round the corner as one line");
    }
}

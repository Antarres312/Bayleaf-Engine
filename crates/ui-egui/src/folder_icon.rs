//! The Project panel's folder icon: a back with a tab and a front flap, drawn with egui shapes and
//! snapped to whole pixels, so it stays crisp from the folder tree's 14 points to the icon view's
//! 128. A folder open in the tree tilts its front forward. A folder takes the colour its style
//! names, in the theme's shade of it ([`crate::theme::Tokens::folders`]), and may carry a badge: a
//! small symbol of our own in its lower-right corner, on a disc in the text colour ringed in the
//! panel's, so it reads on every folder colour and every background. Our own drawing throughout.

use bayleaf_engine::folder_styles::{FolderBadge, FolderColor, FolderStyle};
use egui::emath::GuiRounding;
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, pos2, vec2};

use crate::i18n::{tf, tl};
use crate::theme::Tokens;

/// Below this size (in points) the icon keeps a taller tab and back strip, so both still show.
const SMALL: f32 = 20.0;

/// The theme's shade of a folder colour.
pub(crate) fn base(t: &Tokens, color: FolderColor) -> Color32 {
    FolderColor::ALL.iter().zip(t.folders).find(|(c, _)| **c == color).map_or(t.folders[0], |(_, shade)| shade)
}

/// Whether the theme draws light on dark.
fn dark(t: &Tokens) -> bool {
    let sum = |c: Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
    sum(t.panel) < sum(t.text)
}

/// `a` moved toward `b` by `amount` (0 to 1), channel by channel.
fn mix(a: Color32, b: Color32, amount: f32) -> Color32 {
    let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * amount).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

/// The back (the tab and the strip behind the front) and the front of a folder of `color`. The
/// front is the lighter; both stand at least as far from the panel as the theme's shade, which
/// meets 3:1: in a dark theme the front is lightened, in a light theme the back is darkened.
pub(crate) fn shades(t: &Tokens, color: FolderColor) -> (Color32, Color32) {
    let base = base(t, color);
    if dark(t) { (base, mix(base, Color32::WHITE, 0.3)) } else { (mix(base, Color32::BLACK, 0.28), base) }
}

/// What a screen reader adds to a folder's name for its style, translated: its colour and its
/// badge ("Teal, Star badge"); `None` for a folder drawn as every folder is.
pub(crate) fn described(style: FolderStyle) -> Option<String> {
    let mut parts = Vec::new();
    if style.color != FolderColor::Default {
        parts.push(tl(style.color.name()).to_owned());
    }
    if style.badge != FolderBadge::None {
        parts.push(tf("{badge} badge", &[("badge", tl(style.badge.name()))]));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Paints a folder into `rect` (a square; a wider one is drawn in its middle).
pub(crate) fn paint(painter: &egui::Painter, rect: Rect, open: bool, style: FolderStyle, t: &Tokens) {
    painter.extend(shapes(rect, painter.pixels_per_point(), open, style, t));
}

/// Paints a badge on its own into `rect`, as the Badge menu shows each one; no badge is an empty ring.
pub(crate) fn paint_badge(painter: &egui::Painter, rect: Rect, badge: FolderBadge, t: &Tokens) {
    let ppp = painter.pixels_per_point();
    let r = (rect.width().min(rect.height()) * 0.5 - 1.0).max(2.0);
    let center = rect.center().round_to_pixels(ppp);
    if badge == FolderBadge::None {
        painter.circle_stroke(center, r - 0.5, Stroke::new(1.0, t.text_muted));
        return;
    }
    let mut out = vec![Shape::circle_filled(center, r, t.text)];
    symbol(&mut out, center, r * 0.66, badge, t.panel, t.text);
    painter.extend(out);
}

/// The shapes of a folder in `rect`, at `ppp` pixels a point.
pub(crate) fn shapes(rect: Rect, ppp: f32, open: bool, style: FolderStyle, t: &Tokens) -> Vec<Shape> {
    let side = rect.width().min(rect.height());
    let rect = Rect::from_center_size(rect.center(), vec2(side, side)).round_to_pixels(ppp);
    let s = rect.width();
    let px = 1.0 / ppp;
    let snap = |v: f32| (v * ppp).round() / ppp;
    let x = |f: f32| snap(rect.left() + f * s);
    let y = |f: f32| snap(rect.top() + f * s);
    let small = s < SMALL;
    let (left, right, bottom) = (x(0.06), x(0.94), y(0.86));
    let tab_top = y(if small { 0.12 } else { 0.14 });
    // The back shows a strip above the front, and the tab above that, each at least a pixel.
    let back_top = y(if small { 0.24 } else { 0.25 }).max(tab_top + px);
    let front_top = y(if small { 0.40 } else { 0.39 }).max(back_top + px);
    let radius = (s * 0.07).clamp(1.0, 6.0);
    let corner = CornerRadius::same(radius.round() as u8);
    let (back, front) = shades(t, style.color);
    let mut out = Vec::new();

    // The tab, with a sloped right edge, then the back it rises from.
    let tab_right = x(0.40);
    let slope = (back_top - tab_top).max(px);
    let tab = Rect::from_min_max(pos2(left, tab_top), pos2(tab_right, back_top + radius));
    out.push(Shape::rect_filled(tab, CornerRadius { nw: corner.nw, ne: 0, sw: 0, se: 0 }, back));
    out.push(Shape::convex_polygon(vec![pos2(tab_right, tab_top), pos2(tab_right + slope, back_top), pos2(tab_right, back_top)], back, Stroke::NONE));
    out.push(Shape::rect_filled(Rect::from_min_max(pos2(left, back_top), pos2(right, bottom)), corner, back));

    if open {
        // Tilted forward: its top edge leans right over its foot, and it sits lower than a closed
        // front, so more of the back shows.
        let top = y(if small { 0.46 } else { 0.44 }).max(front_top);
        let lean = x(0.12) - left;
        let front_shape = [pos2(left + lean, top), pos2((right + lean).min(rect.right()), top), pos2(right, bottom), pos2(left, bottom)];
        out.push(Shape::convex_polygon(round_corners(&front_shape, radius), front, Stroke::NONE));
    } else {
        out.push(Shape::rect_filled(Rect::from_min_max(pos2(left, front_top), pos2(right, bottom)), corner, front));
    }

    if style.badge != FolderBadge::None {
        // On a disc in the text colour, ringed in the panel's, in the lower right corner.
        // Small enough on a small icon that most of the folder's colour still shows.
        let r = (s * 0.22).max(3.0);
        let ring = (s * 0.045).max(px).round_to_pixels(ppp).max(px);
        let center = pos2(rect.right() - r - ring, rect.bottom() - r - ring).round_to_pixels(ppp);
        out.push(Shape::circle_filled(center, r + ring, t.panel));
        out.push(Shape::circle_filled(center, r, t.text));
        symbol(&mut out, center, r * 0.66, style.badge, t.panel, t.text);
    }
    out
}

/// `points` (a closed outline) with each corner rounded off by up to `radius`, as a curve.
pub(crate) fn round_corners(points: &[egui::Pos2], radius: f32) -> Vec<egui::Pos2> {
    let n = points.len();
    let mut out = Vec::with_capacity(n * 5);
    for (i, corner) in points.iter().enumerate() {
        let (before, after) = (points[(i + n - 1) % n], points[(i + 1) % n]);
        let r = radius.min(corner.distance(before) * 0.5).min(corner.distance(after) * 0.5);
        let (from, to) = (*corner + (before - *corner).normalized() * r, *corner + (after - *corner).normalized() * r);
        for step in 0..=4 {
            let k = step as f32 / 4.0;
            let a = from + (*corner - from) * k;
            let b = *corner + (to - *corner) * k;
            out.push(a + (b - a) * k);
        }
    }
    out
}

/// A point `r` from `c` at `degrees` (0 to the right, 90 down).
fn polar(c: Pos2, r: f32, degrees: f32) -> Pos2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    c + vec2(cos, sin) * r
}

/// Points along an arc around `c`, from `from` to `to` degrees.
fn arc(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=10).map(|i| polar(c, r, from + (to - from) * i as f32 / 10.0)).collect()
}

/// A badge's symbol, centred on `c` within `q` of it, in `fg`; `bg` (the disc's colour) cuts
/// details out of it.
fn symbol(out: &mut Vec<Shape>, c: Pos2, q: f32, badge: FolderBadge, fg: Color32, bg: Color32) {
    let w = (q * 0.3).max(1.0);
    let line = |points: Vec<Pos2>, color: Color32| Shape::line(points, Stroke::new(w, color));
    let at = |dx: f32, dy: f32| c + vec2(dx * q, dy * q);
    match badge {
        FolderBadge::None => {}
        FolderBadge::Star => {
            // Five points around a pentagon, each a triangle of its own, so every part is convex.
            let outer: Vec<Pos2> = (0..5).map(|i| polar(c, q * 1.05, -90.0 + 72.0 * i as f32)).collect();
            let inner: Vec<Pos2> = (0..5).map(|i| polar(c, q * 0.45, -54.0 + 72.0 * i as f32)).collect();
            out.push(Shape::convex_polygon(inner.clone(), fg, Stroke::NONE));
            for (i, tip) in outer.iter().enumerate() {
                let before = inner[(i + 4) % 5];
                out.push(Shape::convex_polygon(vec![before, *tip, inner[i]], fg, Stroke::NONE));
            }
        }
        FolderBadge::Heart => {
            out.push(Shape::circle_filled(at(-0.42, -0.28), q * 0.48, fg));
            out.push(Shape::circle_filled(at(0.42, -0.28), q * 0.48, fg));
            out.push(Shape::convex_polygon(vec![at(-0.88, -0.12), at(0.88, -0.12), at(0.0, 0.88)], fg, Stroke::NONE));
        }
        FolderBadge::Flag => {
            out.push(Shape::line_segment([at(-0.55, -0.9), at(-0.55, 0.9)], Stroke::new(w, fg)));
            out.push(Shape::convex_polygon(vec![at(-0.55, -0.9), at(0.8, -0.45), at(-0.55, 0.05)], fg, Stroke::NONE));
        }
        FolderBadge::Lock => {
            let body = Rect::from_min_max(at(-0.72, -0.1), at(0.72, 0.85));
            out.push(line(arc(at(0.0, -0.12), q * 0.42, 180.0, 360.0), fg));
            out.push(Shape::rect_filled(body, CornerRadius::same((q * 0.15) as u8), fg));
            if q >= 5.0 {
                out.push(Shape::circle_filled(at(0.0, 0.32), q * 0.15, bg));
            }
        }
        FolderBadge::Tools => {
            // A gear: teeth around a wheel with a hole.
            for i in 0..8 {
                let angle = 45.0 * i as f32;
                let (a, b) = (polar(c, q * 0.6, angle - 14.0), polar(c, q * 0.6, angle + 14.0));
                let (d, e) = (polar(c, q * 1.0, angle - 12.0), polar(c, q * 1.0, angle + 12.0));
                out.push(Shape::convex_polygon(vec![a, d, e, b], fg, Stroke::NONE));
            }
            out.push(Shape::circle_filled(c, q * 0.7, fg));
            out.push(Shape::circle_filled(c, q * 0.28, bg));
        }
        FolderBadge::Image => {
            let frame = Rect::from_min_max(at(-0.85, -0.7), at(0.85, 0.7));
            out.push(Shape::rect_filled(frame, CornerRadius::same(1), fg));
            let inner = frame.shrink(w * 0.8);
            out.push(Shape::rect_filled(inner, CornerRadius::ZERO, bg));
            out.push(Shape::convex_polygon(
                vec![pos2(inner.left(), inner.bottom()), at(-0.15, -0.15), pos2(at(0.45, 0.0).x, inner.bottom())],
                fg,
                Stroke::NONE,
            ));
            out.push(Shape::circle_filled(at(0.42, -0.3), q * 0.16, fg));
        }
        FolderBadge::Sound => {
            out.push(Shape::rect_filled(Rect::from_min_max(at(-0.85, -0.28), at(-0.4, 0.28)), CornerRadius::ZERO, fg));
            out.push(Shape::convex_polygon(vec![at(-0.42, -0.28), at(0.08, -0.78), at(0.08, 0.78), at(-0.42, 0.28)], fg, Stroke::NONE));
            out.push(line(arc(at(0.1, 0.0), q * 0.62, -45.0, 45.0), fg));
        }
        FolderBadge::Code => {
            out.push(line(vec![at(-0.3, -0.6), at(-0.85, 0.0), at(-0.3, 0.6)], fg));
            out.push(line(vec![at(0.3, -0.6), at(0.85, 0.0), at(0.3, 0.6)], fg));
            if q >= 5.0 {
                out.push(Shape::line_segment([at(0.12, -0.75), at(-0.12, 0.75)], Stroke::new(w * 0.8, fg)));
            }
        }
        FolderBadge::Scene => {
            // A cube seen from above: filled, its edges cut out.
            let (top, left, right, mid, bottom, lb, rb) =
                (at(0.0, -0.95), at(-0.85, -0.48), at(0.85, -0.48), at(0.0, 0.0), at(0.0, 0.95), at(-0.85, 0.48), at(0.85, 0.48));
            out.push(Shape::convex_polygon(vec![top, right, rb, bottom, lb, left], fg, Stroke::NONE));
            let edge = Stroke::new((w * 0.6).max(1.0), bg);
            out.push(Shape::line(vec![left, mid, right], edge));
            out.push(Shape::line_segment([mid, bottom], edge));
        }
        FolderBadge::Warning => {
            out.push(Shape::convex_polygon(vec![at(0.0, -0.95), at(0.98, 0.78), at(-0.98, 0.78)], fg, Stroke::NONE));
            out.push(Shape::line_segment([at(0.0, -0.32), at(0.0, 0.2)], Stroke::new((w * 0.7).max(1.0), bg)));
            out.push(Shape::circle_filled(at(0.0, 0.48), (w * 0.4).max(0.5), bg));
        }
        FolderBadge::Check => {
            out.push(Shape::line(vec![at(-0.7, 0.02), at(-0.18, 0.55), at(0.75, -0.55)], Stroke::new(w * 1.2, fg)));
        }
        FolderBadge::Package => {
            out.push(Shape::rect_filled(Rect::from_min_max(at(-0.72, -0.45), at(0.72, 0.85)), CornerRadius::ZERO, fg));
            out.push(Shape::rect_filled(Rect::from_min_max(at(-0.88, -0.85), at(0.88, -0.38)), CornerRadius::ZERO, fg));
            out.push(Shape::line_segment([at(-0.88, -0.38), at(0.88, -0.38)], Stroke::new((w * 0.5).max(1.0), bg)));
            out.push(Shape::line_segment([at(0.0, -0.85), at(0.0, 0.85)], Stroke::new((w * 0.6).max(1.0), bg)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FolderBadge, FolderColor, FolderStyle, shades, shapes};
    use crate::theme::ThemeId;
    use crate::theme::tests::contrast;

    #[test]
    fn every_folder_colour_and_badge_keeps_3_to_1_in_every_theme() {
        for id in ThemeId::ALL {
            let t = id.tokens();
            for color in FolderColor::ALL {
                let (back, front) = shades(t, color);
                for (part, shade) in [("back", back), ("front", front)] {
                    for (on, bg) in [("panel", t.panel), ("stripe", t.stripe), ("hovered tile", t.surface_hover)] {
                        let ratio = contrast(shade, bg);
                        assert!(ratio >= 3.0, "{}: a {} folder's {part} on {on} is {ratio:.2}:1", id.name(), color.name());
                    }
                }
                // The badge's ring is the panel's colour: it stands apart from every folder colour.
                let ratio = contrast(t.panel, front).min(contrast(t.panel, back));
                assert!(ratio >= 3.0, "{}: a badge's ring on a {} folder is {ratio:.2}:1", id.name(), color.name());
            }
            assert!(contrast(t.text, t.panel) >= 3.0, "{}: a badge's disc within its ring", id.name());
        }
    }

    #[test]
    fn a_folder_stays_inside_its_place_on_whole_pixels_at_every_size_and_scale() {
        let t = ThemeId::Dark.tokens();
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            for size in [14.0, 16.0, 24.0, 40.0, 72.0, 128.0] {
                let place = egui::Rect::from_min_size(egui::pos2(10.3, 7.6), egui::vec2(size, size));
                for open in [false, true] {
                    for badge in FolderBadge::ALL {
                        let drawn = shapes(place, ppp, open, FolderStyle { color: FolderColor::Teal, badge }, t);
                        for shape in &drawn {
                            let bounds = shape.visual_bounding_rect();
                            // Half a pixel for a line's width and the rounding of the place itself.
                            assert!(place.expand(1.0 / ppp).contains_rect(bounds), "{size} at {ppp}: {badge:?} drawn at {bounds:?} outside {place:?}");
                        }
                        // The back and the closed front are rectangles on whole pixels, so their edges are crisp.
                        for shape in drawn.iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.rect) } else { None }).take(2) {
                            for edge in [shape.left(), shape.right(), shape.top()] {
                                let pixels = edge * ppp;
                                assert!((pixels - pixels.round()).abs() < 1e-3, "{size} at {ppp}: an edge at {edge} is between pixels");
                            }
                        }
                    }
                }
                let closed = shapes(place, ppp, false, FolderStyle::default(), t);
                let open = shapes(place, ppp, true, FolderStyle::default(), t);
                assert_ne!(closed, open, "{size} at {ppp}: an open folder looks open");
                let badged = shapes(place, ppp, false, FolderStyle { badge: FolderBadge::Star, ..FolderStyle::default() }, t);
                assert!(badged.len() > closed.len(), "a badge adds to the folder");
            }
        }
    }

    #[test]
    fn every_badge_draws_something_of_its_own() {
        let t = ThemeId::Light.tokens();
        let place = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 40.0));
        let plain = shapes(place, 1.0, false, FolderStyle::default(), t);
        let mut seen: Vec<Vec<egui::Shape>> = Vec::new();
        for badge in FolderBadge::ALL.into_iter().filter(|b| *b != FolderBadge::None) {
            let drawn = shapes(place, 1.0, false, FolderStyle { badge, ..FolderStyle::default() }, t);
            let own = drawn[plain.len()..].to_vec();
            assert!(!seen.contains(&own), "{badge:?} looks like another badge");
            seen.push(own);
        }
    }
}

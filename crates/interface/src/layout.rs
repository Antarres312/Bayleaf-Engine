//! Flexible boxes, one line each: a box lays its children along its direction with a gap, gives
//! the room left over to those that grow (or takes it from those that shrink when there is too
//! little), and places them across by `alignItems` (or their own `alignSelf`). Sizes are fixed
//! (`px`), shares of the parent's inner size (`%`), or `auto`: what the content needs. Hidden
//! elements take no room. The same layout and screen size always give the same places.

use crate::style::{Align, Direction, Justify, Length, Style, StyleSheet};
use crate::{Element, Kind};

/// A box on screen, in points from the top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The part of this box inside `other` (empty when they do not meet).
    pub fn intersect(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (r, b) = (self.right().min(other.right()), self.bottom().min(other.bottom()));
        Rect { x, y, w: (r - x).max(0.0), h: (b - y).max(0.0) }
    }

    /// This box less `padding` (top, right, bottom, left).
    fn inset(&self, padding: [f32; 4]) -> Rect {
        Rect { x: self.x + padding[3], y: self.y + padding[0], w: (self.w - padding[1] - padding[3]).max(0.0), h: (self.h - padding[0] - padding[2]).max(0.0) }
    }
}

/// Turns placed elements for a language read from right to left: each box mirrored across a
/// screen `width` points wide, so a row starts on the right and a box's left padding is on its
/// right. Pictures are not flipped; text's start and end, and which way bars fill, are the
/// drawing's to follow.
pub fn mirror(placed: &mut [Placed<'_>], width: f32) {
    for item in placed {
        item.rect.x = width - item.rect.right();
        item.clip.x = width - item.clip.right();
        item.style.padding.swap(1, 3);
    }
}

/// The parts [`nine_slices`] gives for `rect`, drawn as in a mirror: each part on the other side
/// of `rect`, its picture read from its right edge to its left (its `shows` width below 0).
pub fn mirror_slices(parts: &mut [(Rect, Rect)], rect: Rect) {
    for (place, shows) in parts {
        place.x = rect.x + rect.right() - place.right();
        shows.x += shows.w;
        shows.w = -shows.w;
    }
}

/// How far from a stick's middle, over its reach, a finger must be before it leans the stick.
pub const STICK_DEAD_ZONE: f32 = 0.15;

/// How a virtual stick placed at `rect` leans with a finger (or the pointer) at `point`: -1 to 1
/// each way (x right, y up), at most 1 long, reaching its full lean at the box's edge (the smaller
/// side's half); zeros inside the dead zone near the middle, and rescaled past it so the lean
/// starts at 0.
pub fn stick_value(rect: Rect, point: [f32; 2]) -> [f32; 2] {
    let reach = rect.w.min(rect.h) / 2.0;
    if reach.is_nan() || reach <= 0.0 || !point.iter().all(|v| v.is_finite()) {
        return [0.0, 0.0];
    }
    let (x, y) = ((point[0] - (rect.x + rect.w / 2.0)) / reach, ((rect.y + rect.h / 2.0) - point[1]) / reach);
    let length = x.hypot(y);
    if length <= STICK_DEAD_ZONE {
        return [0.0, 0.0];
    }
    let lean = ((length - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE)).min(1.0);
    [x / length * lean, y / length * lean]
}

/// An image `image` pixels big drawn into `rect` cut in nine: `slices` are its borders in its own
/// pixels (top, right, bottom, left) and `size` how wide they are drawn. The corners keep that
/// size and the edges and middle stretch between them. Borders wider than the image, or drawn
/// wider than `rect`, shrink alike on both sides. Returns each part's box and the part of the image
/// it shows (0 to 1 across and down), leaving out parts with no room; one part, the whole image,
/// when there are no slices.
pub fn nine_slices(rect: Rect, image: [f32; 2], slices: [f32; 4], size: [f32; 4]) -> Vec<(Rect, Rect)> {
    let whole = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    let [iw, ih] = image;
    if !(iw > 0.0 && ih > 0.0) || slices.iter().all(|s| *s <= 0.0) || !slices.iter().chain(&size).all(|s| s.is_finite()) {
        return vec![(rect, whole)];
    }
    // A pair of borders no wider together than `room`.
    let fit = |a: f32, b: f32, room: f32| {
        let (a, b) = (a.max(0.0), b.max(0.0));
        if a + b > room && a + b > 0.0 { (a * room / (a + b), b * room / (a + b)) } else { (a, b) }
    };
    let (st, sb) = fit(slices[0], slices[2], ih);
    let (sl, sr) = fit(slices[3], slices[1], iw);
    let (dt, db) = fit(size[0], size[2], rect.h.max(0.0));
    let (dl, dr) = fit(size[3], size[1], rect.w.max(0.0));
    let xs = [rect.x, rect.x + dl, rect.right() - dr, rect.right()];
    let ys = [rect.y, rect.y + dt, rect.bottom() - db, rect.bottom()];
    let us = [0.0, sl / iw, 1.0 - sr / iw, 1.0];
    let vs = [0.0, st / ih, 1.0 - sb / ih, 1.0];
    let mut parts = Vec::with_capacity(9);
    for row in 0..3 {
        for column in 0..3 {
            let place = Rect { x: xs[column], y: ys[row], w: xs[column + 1] - xs[column], h: ys[row + 1] - ys[row] };
            let shows = Rect { x: us[column], y: vs[row], w: us[column + 1] - us[column], h: vs[row + 1] - vs[row] };
            if place.w > 0.0 && place.h > 0.0 && shows.w > 0.0 && shows.h > 0.0 {
                parts.push((place, shows));
            }
        }
    }
    parts
}

/// How big text and images are, from whoever draws them (the fonts live there).
pub trait TextMeasure {
    /// Width and height of `text` in `style`'s font at its font size (points, already scaled),
    /// wrapped at `wrap` points when given.
    fn text(&self, text: &str, style: &crate::Style, wrap: Option<f32>) -> [f32; 2];
    /// An image's size in points, when it can be read.
    fn image(&self, path: &str) -> Option<[f32; 2]>;
}

/// An element placed on screen, with its look (lengths already scaled).
#[derive(Clone, Debug)]
pub struct Placed<'a> {
    pub element: &'a Element,
    pub style: Style,
    pub rect: Rect,
    /// What of it shows: its parents' boxes cut it (a list's entries past its bottom).
    pub clip: Rect,
    /// The index of its parent in the placed list.
    pub parent: Option<usize>,
    /// A list that holds more than it shows: how far it is scrolled, and how far it can be (in
    /// points along its direction).
    pub scroll: Option<[f32; 2]>,
}

struct Node<'a> {
    element: &'a Element,
    style: Style,
    children: Vec<Node<'a>>,
}

/// Places every visible element of `root` on a screen `screen` points wide and high, with every
/// length times `scale`. Parents come before their children, in the order they are drawn.
pub fn layout<'a>(root: &'a Element, sheets: &[StyleSheet], screen: [f32; 2], scale: f32, measure: &dyn TextMeasure) -> Vec<Placed<'a>> {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let Some(root) = build(root, sheets, scale) else { return Vec::new() };
    let screen_rect = Rect { x: 0.0, y: 0.0, w: screen[0].max(0.0), h: screen[1].max(0.0) };
    let [w, h] = outer_size(&root, Some(screen_rect.w), screen_rect.w, screen_rect.h, measure);
    let mut out = Vec::new();
    place(&root, Rect { x: 0.0, y: 0.0, w, h }, screen_rect, None, measure, &mut out);
    out
}

fn build<'a>(element: &'a Element, sheets: &[StyleSheet], scale: f32) -> Option<Node<'a>> {
    let mut style = Style::of(element, sheets);
    if !style.visible {
        return None;
    }
    scale_style(&mut style, scale);
    let children = element.children.iter().filter_map(|c| build(c, sheets, scale)).collect();
    Some(Node { element, style, children })
}

fn scale_style(style: &mut Style, scale: f32) {
    let length = |l: &mut Length| {
        if let Length::Px(v) = l {
            *v *= scale;
        }
    };
    for l in [&mut style.width, &mut style.height, &mut style.min_width, &mut style.min_height, &mut style.max_width, &mut style.max_height] {
        length(l);
    }
    style.gap *= scale;
    for p in &mut style.padding {
        *p *= scale;
    }
    style.border_width *= scale;
    style.radius *= scale;
    style.font_size *= scale;
    for s in &mut style.slice_size {
        *s *= scale;
    }
}

/// A length against its parent's size along the same axis; `None` for `auto` (or a share of an
/// unknown size).
fn resolve(length: Length, parent: f32) -> Option<f32> {
    match length {
        Length::Auto => None,
        Length::Px(v) => Some(v),
        Length::Percent(p) => Some(parent * p / 100.0),
    }
}

/// `size` kept between the style's smallest and largest sizes on one axis.
fn clamp(size: f32, style: &Style, parent: f32, horizontal: bool) -> f32 {
    let (min, max) = if horizontal { (style.min_width, style.max_width) } else { (style.min_height, style.max_height) };
    let mut size = size.max(0.0);
    if let Some(max) = resolve(max, parent) {
        size = size.min(max);
    }
    if let Some(min) = resolve(min, parent) {
        size = size.max(min);
    }
    size
}

fn pad_w(style: &Style) -> f32 {
    style.padding[1] + style.padding[3] + style.border_width * 2.0
}

fn pad_h(style: &Style) -> f32 {
    style.padding[0] + style.padding[2] + style.border_width * 2.0
}

/// What a node needs, padding included, when `width` points are there for it (to wrap text in).
fn content_size(node: &Node<'_>, width: Option<f32>, measure: &dyn TextMeasure) -> [f32; 2] {
    let style = &node.style;
    let e = node.element;
    let inner_width = width.map(|w| (w - pad_w(style)).max(0.0));
    let line = style.font_size * 1.25;
    let inner = match e.kind {
        Kind::Text => measure.text(&e.text, style, inner_width),
        Kind::Button | Kind::TextField => {
            let [w, h] = measure.text(&e.text, style, inner_width);
            [w, h.max(line)]
        }
        Kind::Toggle => {
            let [w, h] = measure.text(&e.text, style, inner_width.map(|w| (w - line - style.gap).max(0.0)));
            [line + style.gap + w, h.max(line)]
        }
        Kind::Image => measure.image(&e.image).unwrap_or([0.0, 0.0]),
        // A part left in place (one that could not be read) takes no room.
        Kind::Slider | Kind::Progress | Kind::Part | Kind::Stick | Kind::ScreenButton => [0.0, 0.0],
        Kind::Panel | Kind::Row | Kind::Column | Kind::List => {
            let row = style.direction == Direction::Row;
            let (mut main, mut cross) = (0.0f32, 0.0f32);
            for (i, child) in node.children.iter().enumerate() {
                let [w, h] = outer_size(child, if row { None } else { inner_width }, inner_width.unwrap_or(0.0), 0.0, measure);
                let (m, c) = if row { (w, h) } else { (h, w) };
                main += m + if i > 0 { style.gap } else { 0.0 };
                cross = cross.max(c);
            }
            // A row given a width wraps its text there, and is as tall as the tallest child then.
            if let (true, Some(width)) = (row, inner_width) {
                let shared = shared_sizes(node, Rect { x: 0.0, y: 0.0, w: width, h: 0.0 }, measure);
                cross = shared.iter().fold(0.0, |most, s| most.max(s[1]));
            }
            if row { [main, cross] } else { [cross, main] }
        }
    };
    [inner[0] + pad_w(style), inner[1] + pad_h(style)]
}

/// How much `node` gives up along a row (`row`) or a column. Text gives room by wrapping, which
/// only a row's width can ask of it: down a column it keeps the height of its lines, and what does
/// not fit is cut off at the box instead of drawn over the text under it.
fn shrink(node: &Node<'_>, row: bool) -> f32 {
    let holds_text = matches!(node.element.kind, Kind::Text | Kind::Button | Kind::TextField | Kind::Toggle) && !node.element.text.is_empty();
    if !row && holds_text && node.style.height == Length::Auto { 0.0 } else { node.style.shrink }
}

/// A child's size before growing and shrinking: fixed, a share of the parent, or its content.
fn outer_size(node: &Node<'_>, width: Option<f32>, parent_w: f32, parent_h: f32, measure: &dyn TextMeasure) -> [f32; 2] {
    // A share of a size not known yet counts as `auto`.
    let known = |length: Length, parent: f32| match length {
        Length::Percent(_) if parent <= 0.0 => None,
        length => resolve(length, parent),
    };
    let fixed_w = known(node.style.width, parent_w);
    let fixed_h = known(node.style.height, parent_h);
    let content = content_size(node, fixed_w.or(width), measure);
    [clamp(fixed_w.unwrap_or(content[0]), &node.style, parent_w, true), clamp(fixed_h.unwrap_or(content[1]), &node.style, parent_h, false)]
}

/// Each child's size along `node` and across it, inside `inner`: its own size, then the room left
/// over shared by `grow` or the room missing given up by `shrink`, inside the sizes each allows.
/// Across a row, text is measured again at the width it is given, so text that wraps there makes
/// its row as tall as its lines.
fn shared_sizes(node: &Node<'_>, inner: Rect, measure: &dyn TextMeasure) -> Vec<[f32; 2]> {
    let style = &node.style;
    let row = style.direction == Direction::Row;
    let inner_main = if row { inner.w } else { inner.h };
    // Each child's size along the box and across it, before the room left over is shared.
    let mut sizes: Vec<[f32; 2]> = node
        .children
        .iter()
        .map(|child| {
            let stretch = child.style.align_self.unwrap_or(style.align_items) == Align::Stretch;
            // Across a column, a child that stretches wraps its text at the column's width.
            let width = if row {
                None
            } else if stretch || child.style.width == Length::Auto {
                Some(inner.w)
            } else {
                None
            };
            let [w, h] = outer_size(child, width, inner.w, inner.h, measure);
            if row { [w, h] } else { [h, w] }
        })
        .collect();
    let own: Vec<f32> = sizes.iter().map(|s| s[0]).collect();
    let gaps = style.gap * node.children.len().saturating_sub(1) as f32;
    let used: f32 = sizes.iter().map(|s| s[0]).sum::<f32>() + gaps;
    let free = inner_main - used;
    let total_grow: f32 = node.children.iter().map(|c| c.style.grow).sum();
    if free > 0.0 && total_grow > 0.0 {
        for (size, child) in sizes.iter_mut().zip(&node.children) {
            size[0] += free * child.style.grow / total_grow;
        }
    } else if free < 0.0 && node.element.kind != Kind::List {
        // A list keeps its entries whole and cuts off what does not fit.
        let weight: f32 = sizes.iter().zip(&node.children).map(|(s, c)| s[0] * shrink(c, row)).sum();
        if weight > 0.0 {
            for (size, child) in sizes.iter_mut().zip(&node.children) {
                size[0] = (size[0] + free * size[0] * shrink(child, row) / weight).max(0.0);
            }
        }
    }
    // Sizes stay inside the smallest and largest each child allows.
    for ((size, child), own) in sizes.iter_mut().zip(&node.children).zip(own) {
        size[0] = clamp(size[0], &child.style, inner_main, row);
        // Only a child narrower than its own width wraps further.
        if row && child.style.height == Length::Auto && size[0] < own - 0.01 {
            size[1] = clamp(content_size(child, Some(size[0]), measure)[1], &child.style, inner.h, false);
        }
    }
    sizes
}

fn place<'a>(node: &Node<'a>, rect: Rect, clip: Rect, parent: Option<usize>, measure: &dyn TextMeasure, out: &mut Vec<Placed<'a>>) {
    let index = out.len();
    let clip = rect.intersect(&clip);
    out.push(Placed { element: node.element, style: node.style.clone(), rect, clip, parent, scroll: None });
    if node.children.is_empty() {
        return;
    }
    let style = &node.style;
    let inner = rect.inset([
        style.padding[0] + style.border_width,
        style.padding[1] + style.border_width,
        style.padding[2] + style.border_width,
        style.padding[3] + style.border_width,
    ]);
    let row = style.direction == Direction::Row;
    let (inner_main, inner_cross) = if row { (inner.w, inner.h) } else { (inner.h, inner.w) };
    let sizes = shared_sizes(node, inner, measure);
    let gaps = style.gap * node.children.len().saturating_sub(1) as f32;
    let left_over = (inner_main - sizes.iter().map(|s| s[0]).sum::<f32>() - gaps).max(0.0);
    let (mut cursor, between) = match style.justify {
        Justify::Start => (0.0, 0.0),
        Justify::Center => (left_over / 2.0, 0.0),
        Justify::End => (left_over, 0.0),
        Justify::SpaceBetween if node.children.len() > 1 => (0.0, left_over / (node.children.len() - 1) as f32),
        Justify::SpaceBetween => (0.0, 0.0),
    };
    // A list's entries past its box are cut off there, and it scrolls by its value (in points).
    let child_clip = if node.element.kind == Kind::List { inner.intersect(&clip) } else { clip };
    if node.element.kind == Kind::List {
        let content = sizes.iter().map(|s| s[0]).sum::<f32>() + gaps;
        let most = (content - inner_main).max(0.0);
        let offset = (node.element.value as f32).clamp(0.0, most);
        cursor -= offset;
        if most > 0.0 {
            out[index].scroll = Some([offset, most]);
        }
    }
    for (child, size) in node.children.iter().zip(sizes) {
        let align = child.style.align_self.unwrap_or(style.align_items);
        let fixed_cross = if row { child.style.height } else { child.style.width };
        let cross = if align == Align::Stretch && fixed_cross == Length::Auto { clamp(inner_cross, &child.style, inner_cross, !row) } else { size[1] };
        let offset = match align {
            Align::Start | Align::Stretch => 0.0,
            Align::Center => (inner_cross - cross) / 2.0,
            Align::End => inner_cross - cross,
        };
        let child_rect = if row {
            Rect { x: inner.x + cursor, y: inner.y + offset, w: size[0], h: cross }
        } else {
            Rect { x: inner.x + offset, y: inner.y + cursor, w: cross, h: size[0] }
        };
        place(child, child_rect, child_clip, Some(index), measure, out);
        cursor += size[0] + style.gap + between;
    }
}

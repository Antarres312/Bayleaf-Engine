//! Scripts that draw: shapes a script adds for one frame (a line, a ray, an arrow, a wire box,
//! sphere and circle, a point, a text label), which the Scene view draws over the scene and, while
//! playing, the Game view too. Two events run only to draw: `bayleaf_draw` for every object of a
//! script each time the Scene view draws, and `bayleaf_draw_selected` only while the object is
//! selected (see `docs/script-abi.md`, Drawing). They run in the editor outside play too, and never
//! change the scene.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bayleaf_core::StableId;
use serde::{Deserialize, Serialize};

/// Most shapes one script of one object may draw in a step, and again in each drawing pass.
pub const MAX_SHAPES: u32 = 1024;
/// Longest text label, in bytes.
pub const MAX_TEXT: usize = 256;
/// A point's size in pixels when the script gives 0.
pub const POINT_SIZE: f32 = 6.0;

/// One shape, in world space. Read back too: a plugin's Scene view tool answers shapes to draw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    Line {
        from: [f32; 3],
        to: [f32; 3],
    },
    /// From `from`, as long as `direction`.
    Ray {
        from: [f32; 3],
        direction: [f32; 3],
    },
    /// A line with a head at `to`.
    Arrow {
        from: [f32; 3],
        to: [f32; 3],
    },
    /// The edges of a box lined up with the world's axes: its centre and full size.
    WireBox {
        center: [f32; 3],
        size: [f32; 3],
    },
    /// Three circles across the axes.
    WireSphere {
        center: [f32; 3],
        radius: f32,
    },
    /// A circle around `normal`.
    WireCircle {
        center: [f32; 3],
        normal: [f32; 3],
        radius: f32,
    },
    /// A dot `size` pixels across, whatever the distance.
    Point {
        at: [f32; 3],
        size: f32,
    },
    /// Text in the world, facing the view.
    Text {
        at: [f32; 3],
        text: String,
    },
}

/// The ABI's shape kinds for `draw` (see `docs/script-abi.md`).
pub const KIND_LINE: i32 = 0;
pub const KIND_RAY: i32 = 1;
pub const KIND_ARROW: i32 = 2;
pub const KIND_BOX: i32 = 3;
pub const KIND_SPHERE: i32 = 4;
pub const KIND_CIRCLE: i32 = 5;
pub const KIND_POINT: i32 = 6;
/// `draw`'s kind keeps the shape in its low 8 bits and the line style above them
/// ([`LineStyle::of`]): `kind | style << STYLE_SHIFT`. Modules built before styles give 0 there.
pub const STYLE_SHIFT: u32 = 8;

/// How a drawn shape's lines show where a surface covers them in the Scene view. Text always
/// shows whole, so it stays readable, and has no style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineStyle {
    /// Solid where seen; fainter and dashed where a surface covers it (a point: hollow).
    #[default]
    DashedWhenHidden,
    /// Never dashed; fainter where a surface covers it, so covered and seen still differ.
    Solid,
    /// Always dashed (a point: hollow); fainter where a surface covers it.
    Dashed,
}

impl LineStyle {
    /// The ABI's styles, in order of their numbers.
    pub const ALL: [LineStyle; 3] = [LineStyle::DashedWhenHidden, LineStyle::Solid, LineStyle::Dashed];

    /// The shape kind and the style a `draw` kind holds ([`STYLE_SHIFT`]); a style number the host
    /// does not know draws in the default style.
    pub fn of(kind: i32) -> (i32, LineStyle) {
        let style = kind >> STYLE_SHIFT;
        let shape = kind & ((1 << STYLE_SHIFT) - 1);
        (shape, usize::try_from(style).ok().and_then(|s| Self::ALL.get(s).copied()).unwrap_or_default())
    }

    /// Its number in the ABI.
    pub const fn number(self) -> i32 {
        match self {
            LineStyle::DashedWhenHidden => 0,
            LineStyle::Solid => 1,
            LineStyle::Dashed => 2,
        }
    }

    /// Its English name, as visual scripts' Line Style setting and the docs say it.
    pub const fn label(self) -> &'static str {
        match self {
            LineStyle::DashedWhenHidden => "Dashed When Hidden",
            LineStyle::Solid => "Solid",
            LineStyle::Dashed => "Dashed",
        }
    }
}

impl Shape {
    /// The shape `draw` describes: its kind, two points (or a point and a direction or size) and a
    /// size; `None` for a kind the ABI does not have. Sizes count by their absolute values.
    pub fn of(kind: i32, a: [f32; 3], b: [f32; 3], size: f32) -> Option<Self> {
        let size = size.abs();
        Some(match kind {
            KIND_LINE => Shape::Line { from: a, to: b },
            KIND_RAY => Shape::Ray { from: a, direction: b },
            KIND_ARROW => Shape::Arrow { from: a, to: b },
            KIND_BOX => Shape::WireBox { center: a, size: b.map(f32::abs) },
            KIND_SPHERE => Shape::WireSphere { center: a, radius: size },
            KIND_CIRCLE => Shape::WireCircle { center: a, normal: b, radius: size },
            KIND_POINT => Shape::Point { at: a, size: if size > 0.0 { size } else { POINT_SIZE } },
            _ => return None,
        })
    }
}

/// A shape one script drew, with its colour (red, green, blue, opacity, each 0 to 1) and line style.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub object: StableId,
    /// The script's place on its object.
    pub index: usize,
    pub shape: Shape,
    pub color: [f32; 4],
    /// Unused for text, which always shows whole.
    pub style: LineStyle,
}

/// What a store keeps of the drawing of the objects it runs, between the host's sweeps.
pub(crate) struct Pad {
    /// The host collects drawings (the editor); off, drawing calls answer 0 and keep nothing.
    pub(crate) on: bool,
    /// A drawing event runs: calls that would change the scene or the game are left out.
    pub(crate) event: bool,
    pub(crate) shapes: Vec<Drawn>,
    /// Shapes drawn so far by each slot's object, since the host last started counting.
    pub(crate) counts: Vec<u32>,
    /// Objects (and their script's place) that reached the limit since the host last asked.
    pub(crate) over: Vec<(StableId, usize)>,
    /// Shared with the host: set when any store drew, so the host looks through stores only then.
    pub(crate) drew: Arc<AtomicBool>,
}

impl Default for Pad {
    fn default() -> Self {
        Self { on: false, event: false, shapes: Vec::new(), counts: Vec::new(), over: Vec::new(), drew: Arc::new(AtomicBool::new(false)) }
    }
}

impl Pad {
    /// Keeps a shape of `object`'s script at `index` (slot `slot` of its store), unless that one
    /// already drew its fill since counting started. Whether it was kept.
    pub(crate) fn add(&mut self, slot: usize, object: StableId, index: usize, shape: Shape, (color, style): ([f32; 4], LineStyle)) -> bool {
        if !self.on {
            return false;
        }
        if self.counts.len() <= slot {
            self.counts.resize(slot + 1, 0);
        }
        let count = &mut self.counts[slot];
        if *count >= MAX_SHAPES {
            if *count == MAX_SHAPES {
                *count += 1;
                self.over.push((object, index));
                self.drew.store(true, Ordering::Relaxed);
            }
            return false;
        }
        *count += 1;
        self.shapes.push(Drawn { object, index, shape, color, style });
        self.drew.store(true, Ordering::Relaxed);
        true
    }

    /// Starts counting again.
    pub(crate) fn recount(&mut self) {
        self.counts.clear();
    }
}

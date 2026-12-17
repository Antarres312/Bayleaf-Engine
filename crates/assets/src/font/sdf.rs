//! Glyph pictures from outlines: a signed distance field (each pixel says how far it is from the
//! glyph's edge, inside or out, so the edge can be drawn sharp at any size from one small picture),
//! or plain coverage (how much of each pixel the glyph covers, for one size). Outlines are closed
//! polylines; curves are cut into short lines first ([`Flattener`]).

/// A glyph's outline: closed polylines in pixels, y up. Their direction does not matter: inside is
/// where a ray crosses them an odd or non-zero number of times (non-zero winding).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub contours: Vec<Vec<[f32; 2]>>,
}

impl Outline {
    /// The smallest and largest corner round every point; `None` for an empty outline (a space).
    pub fn bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        let mut points = self.contours.iter().flatten();
        let first = *points.next()?;
        Some(points.fold((first, first), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])))
    }

    /// Each contour's lines, closing it back to its first point.
    fn segments(&self) -> Vec<[[f32; 2]; 2]> {
        let mut lines = Vec::new();
        for contour in self.contours.iter().filter(|c| c.len() >= 2) {
            for (i, a) in contour.iter().enumerate() {
                let b = contour[(i + 1) % contour.len()];
                if *a != b {
                    lines.push([*a, b]);
                }
            }
        }
        lines
    }
}

/// Where a picture of an outline lies: its top left corner in the outline's pixels (y up) and its
/// size in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f32,
    pub top: f32,
    pub width: u32,
    pub height: u32,
}

/// For each row of `frame`, top first, the x where the outline crosses the row's middle and which
/// way (+1 up, -1 down), left to right.
fn row_crossings(lines: &[[[f32; 2]; 2]], frame: Frame, row: u32) -> Vec<(f32, i32)> {
    let y = frame.top - row as f32 - 0.5;
    let mut crossings: Vec<(f32, i32)> = lines
        .iter()
        .filter_map(|[a, b]| {
            // Half-open, so a row through a corner counts it once.
            let (up, low, high) = if a[1] < b[1] { (1, a, b) } else { (-1, b, a) };
            if !(low[1] <= y && y < high[1]) {
                return None;
            }
            let t = (y - low[1]) / (high[1] - low[1]);
            Some((low[0] + (high[0] - low[0]) * t, up))
        })
        .collect();
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    crossings
}

/// Whether each pixel's middle along a row is inside: non-zero winding.
fn row_inside(crossings: &[(f32, i32)], frame: Frame, out: &mut [bool]) {
    let mut winding = 0;
    let mut next = 0;
    for (column, inside) in out.iter_mut().enumerate() {
        let x = frame.left + column as f32 + 0.5;
        while next < crossings.len() && crossings[next].0 <= x {
            winding += crossings[next].1;
            next += 1;
        }
        *inside = winding != 0;
    }
}

fn distance_to(p: [f32; 2], [a, b]: [[f32; 2]; 2]) -> f32 {
    let (ax, ay, bx, by) = (b[0] - a[0], b[1] - a[1], p[0] - a[0], p[1] - a[1]);
    let length = ax * ax + ay * ay;
    let t = if length > 0.0 { ((bx * ax + by * ay) / length).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (bx - ax * t, by - ay * t);
    (dx * dx + dy * dy).sqrt()
}

/// The outline's signed distance field over `frame`: one byte a pixel, rows top first. 128 lies
/// on the edge; inside is higher, reaching 255 `spread` pixels in, and outside lower, reaching 0
/// `spread` pixels out.
pub fn distance_field(outline: &Outline, frame: Frame, spread: f32) -> Vec<u8> {
    let lines = outline.segments();
    let spread = spread.max(0.5);
    let (width, height) = (frame.width as usize, frame.height as usize);
    let mut field = vec![0u8; width * height];
    let mut inside = vec![false; width];
    // A line farther than `spread` from a pixel cannot change it: each row checks only the lines
    // whose box, grown by `spread`, reaches it.
    let boxes: Vec<[f32; 4]> = lines.iter().map(|[a, b]| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]).collect();
    for row in 0..frame.height {
        row_inside(&row_crossings(&lines, frame, row), frame, &mut inside);
        let y = frame.top - row as f32 - 0.5;
        let near: Vec<usize> = (0..lines.len()).filter(|i| boxes[*i][1] - spread <= y && y <= boxes[*i][3] + spread).collect();
        for column in 0..width {
            let p = [frame.left + column as f32 + 0.5, y];
            let mut nearest = spread;
            for i in &near {
                let b = boxes[*i];
                if p[0] < b[0] - nearest || p[0] > b[2] + nearest {
                    continue;
                }
                nearest = nearest.min(distance_to(p, lines[*i]));
            }
            let signed = if inside[column] { nearest } else { -nearest };
            let value = 0.5 + 0.5 * (signed / spread).clamp(-1.0, 1.0);
            field[row as usize * width + column] = (value * 255.0).round() as u8;
        }
    }
    field
}

/// How much of each pixel of `frame` the outline covers, 0 to 255, rows top first: each pixel
/// sampled at 4 x 4 points.
pub fn coverage(outline: &Outline, frame: Frame) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let lines = outline.segments();
    let (width, height) = (frame.width as usize, frame.height as usize);
    let mut hits = vec![0u32; width * height];
    // The frame at four times the detail: each of its pixels is one sample.
    let fine = Frame { left: frame.left * SAMPLES as f32, top: frame.top * SAMPLES as f32, width: frame.width * SAMPLES, height: frame.height * SAMPLES };
    let scaled: Vec<[[f32; 2]; 2]> = lines.iter().map(|[a, b]| [a.map(|v| v * SAMPLES as f32), b.map(|v| v * SAMPLES as f32)]).collect();
    let mut inside = vec![false; fine.width as usize];
    for row in 0..fine.height {
        row_inside(&row_crossings(&scaled, fine, row), fine, &mut inside);
        let at = (row / SAMPLES) as usize * width;
        for (column, hit) in inside.iter().enumerate() {
            if *hit {
                hits[at + column / SAMPLES as usize] += 1;
            }
        }
    }
    let most = SAMPLES * SAMPLES;
    hits.into_iter().map(|h| ((h * 255 + most / 2) / most) as u8).collect()
}

/// Turns a font's path commands into an [`Outline`], curves cut into lines about a pixel long.
#[derive(Default)]
pub struct Flattener {
    pub outline: Outline,
    current: Vec<[f32; 2]>,
}

impl Flattener {
    pub fn finish(mut self) -> Outline {
        self.end_contour();
        self.outline
    }

    fn last(&self) -> [f32; 2] {
        self.current.last().copied().unwrap_or([0.0, 0.0])
    }

    fn end_contour(&mut self) {
        let contour = std::mem::take(&mut self.current);
        if contour.len() >= 3 {
            self.outline.contours.push(contour);
        }
    }

    /// How many lines a curve over these points is cut into: about one a pixel and a half, 1 to 32.
    fn steps(points: &[[f32; 2]]) -> u32 {
        let length: f32 = points.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum();
        if length.is_finite() { (length / 1.5).ceil().clamp(1.0, 32.0) as u32 } else { 1 }
    }
}

impl skrifa::outline::OutlinePen for Flattener {
    fn move_to(&mut self, x: f32, y: f32) {
        self.end_contour();
        self.current.push([x, y]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push([x, y]);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let p0 = self.last();
        let steps = Self::steps(&[p0, [cx0, cy0], [x, y]]);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            self.current.push([u * u * p0[0] + 2.0 * u * t * cx0 + t * t * x, u * u * p0[1] + 2.0 * u * t * cy0 + t * t * y]);
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let p0 = self.last();
        let steps = Self::steps(&[p0, [cx0, cy0], [cx1, cy1], [x, y]]);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.current.push([a * p0[0] + b * cx0 + c * cx1 + d * x, a * p0[1] + b * cy0 + c * cy1 + d * y]);
        }
    }

    fn close(&mut self) {
        self.end_contour();
    }
}

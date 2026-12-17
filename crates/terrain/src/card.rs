//! Far cards made from a scattered thing's model itself: pictures of the model taken from
//! [`VIEWS`] directions round it, side by side in one image, drawn once (on the CPU, so no GPU is
//! needed) and kept while the model stays the same. A card past its layer's card distance shows
//! the picture taken from nearest the way the camera sees the thing.
//!
//! Each picture looks at the model level, from a direction about its up axis, without
//! perspective: across it spans the card's width (the model's box's widest side, centred on its
//! origin, as the card stands), up it spans the box's height. The model's own colours are kept (its
//! materials' base colour and image, and vertex colours), lightly shaded by how each point faces
//! up and towards the viewer so its shape shows; where it has nothing (or a cut-out material leaves
//! it out) the picture is see-through.

use bayleaf_core::math::{Vec2, Vec3};
use bayleaf_render::assets::{AlphaMode, Image, MeshData, ModelMaterial};

/// Pictures taken round a model, one every 45 degrees.
pub const VIEWS: u32 = 8;
/// Pixels along each side of each picture.
pub const SIDE: u32 = 64;

/// The part of a card's image ([`picture`]) that view `view` takes up, as a [`bayleaf_render::DrawItem`]'s
/// `uv_rect`.
pub fn view_rect(view: u32) -> [f32; 4] {
    let width = 1.0 / VIEWS as f32;
    [(view % VIEWS) as f32 * width, 0.0, width, 1.0]
}

/// Which picture of a card shows a thing turned `turn` radians about its up axis, seen from the
/// direction `seen` radians about that axis (both from +Z towards +X).
pub fn view_for(seen: f32, turn: f32) -> u32 {
    let step = std::f32::consts::TAU / VIEWS as f32;
    let k = ((seen - turn) / step).round();
    if k.is_finite() { (k as i64).rem_euclid(i64::from(VIEWS)) as u32 } else { 0 }
}

/// The pictures of `model` from round it, side by side (view 0 seen from +Z, each next one turned
/// a further step towards +X), spanning the box `lo` to `hi` as a card of it stands. `id` names
/// the image for the renderer.
pub fn picture(id: u64, model: &MeshData, lo: Vec3, hi: Vec3) -> Image {
    let (width, height) = (SIDE * VIEWS, SIDE);
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let mut nearest = vec![f32::NEG_INFINITY; width as usize * height as usize];
    let half = ((hi.x - lo.x).max(hi.z - lo.z) * 0.5).max(1e-3);
    let (bottom, top) = (lo.y, hi.y.max(lo.y + 1e-3));
    let parts: Vec<(usize, usize, Option<&ModelMaterial>)> = if model.parts.is_empty() {
        vec![(0, model.indices.len(), model.material.as_ref())]
    } else {
        model.parts.iter().map(|p| (p.first as usize, p.count as usize, p.material.as_ref().or(model.material.as_ref()))).collect()
    };
    for view in 0..VIEWS {
        let angle = view as f32 * std::f32::consts::TAU / VIEWS as f32;
        let toward = Vec3::new(angle.sin(), 0.0, angle.cos());
        let right = Vec3::new(angle.cos(), 0.0, -angle.sin());
        let light = (toward + Vec3::Y).normalize();
        let left_edge = (view * SIDE) as f32;
        let project =
            |p: Vec3| Vec3::new(left_edge + (p.dot(right) / half * 0.5 + 0.5) * SIDE as f32, (top - p.y) / (top - bottom) * SIDE as f32, p.dot(toward));
        for (first, count, material) in &parts {
            let Some(indices) = model.indices.get(*first..first.saturating_add(*count)) else { continue };
            for tri in indices.as_chunks::<3>().0 {
                let corner = |i: usize| tri.get(i).and_then(|v| model.positions.get(*v as usize)).map(|p| Vec3::from(*p));
                let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else { continue };
                let screen = [project(a), project(b), project(c)];
                let lo_px = screen.iter().fold(Vec2::splat(f32::MAX), |m, p| m.min(p.truncate()));
                let hi_px = screen.iter().fold(Vec2::splat(f32::MIN), |m, p| m.max(p.truncate()));
                let x0 = lo_px.x.floor().max(left_edge) as i64;
                let x1 = hi_px.x.ceil().min(left_edge + SIDE as f32 - 1.0) as i64;
                let y0 = lo_px.y.floor().max(0.0) as i64;
                let y1 = hi_px.y.ceil().min(height as f32 - 1.0) as i64;
                let area = edge(screen[0].truncate(), screen[1].truncate(), screen[2].truncate());
                if area.abs() < 1e-9 || !area.is_finite() {
                    continue;
                }
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let w = [
                            edge(screen[1].truncate(), screen[2].truncate(), p) / area,
                            edge(screen[2].truncate(), screen[0].truncate(), p) / area,
                            edge(screen[0].truncate(), screen[1].truncate(), p) / area,
                        ];
                        if w.iter().any(|v| *v < 0.0) {
                            continue;
                        }
                        let depth = w[0] * screen[0].z + w[1] * screen[1].z + w[2] * screen[2].z;
                        let at = y as usize * width as usize + x as usize;
                        if nearest.get(at).is_none_or(|d| depth <= *d) {
                            continue;
                        }
                        let Some(colour) = colour_at(model, *material, tri, w, toward, light) else { continue };
                        nearest[at] = depth;
                        rgba[at * 4..at * 4 + 4].copy_from_slice(&colour);
                    }
                }
            }
        }
    }
    let mut image = Image::new(id, width, height, rgba);
    // The pictures are small and seen far away: no smaller copies to blur the views into each other.
    image.mipmaps = false;
    image
}

/// Twice the signed area of the triangle `a`, `b`, `p`.
fn edge(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    (b - a).perp_dot(p - a)
}

/// The picture's colour (sRGB bytes, opaque) where weights `w` fall on triangle `tri`, or `None`
/// where a cut-out material leaves it out.
fn colour_at(model: &MeshData, material: Option<&ModelMaterial>, tri: &[u32], w: [f32; 3], toward: Vec3, light: Vec3) -> Option<[u8; 4]> {
    let blend2 = |list: &[[f32; 2]]| -> Option<Vec2> {
        let mut out = Vec2::ZERO;
        for (k, v) in tri.iter().enumerate() {
            out += Vec2::from(*list.get(*v as usize)?) * w[k];
        }
        Some(out)
    };
    let blend3 = |list: &[[f32; 3]]| -> Option<Vec3> {
        let mut out = Vec3::ZERO;
        for (k, v) in tri.iter().enumerate() {
            out += Vec3::from(*list.get(*v as usize)?) * w[k];
        }
        Some(out)
    };
    let mut linear = material.map_or([1.0; 4], |m| m.base_color);
    if let Some(image) = material.and_then(|m| m.image.as_deref())
        && let Some(uv) = blend2(&model.uvs)
    {
        let texel = sample(image, uv);
        for i in 0..3 {
            linear[i] *= to_linear(texel[i]);
        }
        linear[3] *= f32::from(texel[3]) / 255.0;
    }
    if !model.colors.is_empty() {
        let mut vertex = [0.0f32; 4];
        for (k, v) in tri.iter().enumerate() {
            let c = model.colors.get(*v as usize)?;
            for i in 0..4 {
                vertex[i] += c[i] * w[k];
            }
        }
        for i in 0..4 {
            linear[i] *= vertex[i];
        }
    }
    if let Some(AlphaMode::Mask(cut)) = material.map(|m| m.alpha)
        && linear[3] < cut
    {
        return None;
    }
    // Turned towards the viewer (both sides show), shaded a little by the light from above.
    let normal = blend3(&model.normals).map(|n| n.normalize_or_zero()).unwrap_or(toward);
    let normal = if normal.dot(toward) < 0.0 { -normal } else { normal };
    let shade = 0.7 + 0.3 * normal.dot(light).max(0.0);
    let byte = |v: f32| (to_srgb(v * shade) * 255.0).round().clamp(0.0, 255.0) as u8;
    Some([byte(linear[0]), byte(linear[1]), byte(linear[2]), 255])
}

/// The nearest pixel of `image` at texture coordinates `uv` (repeating), as its bytes.
fn sample(image: &Image, uv: Vec2) -> [u8; 4] {
    if image.width == 0 || image.height == 0 || !uv.is_finite() {
        return [255; 4];
    }
    let x = ((uv.x - uv.x.floor()) * image.width as f32) as u32;
    let y = ((uv.y - uv.y.floor()) * image.height as f32) as u32;
    let at = (y.min(image.height - 1) as usize * image.width as usize + x.min(image.width - 1) as usize) * 4;
    match image.rgba.get(at..at + 4) {
        Some(px) => [px[0], px[1], px[2], px[3]],
        None => [255; 4],
    }
}

fn to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

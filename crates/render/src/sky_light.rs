//! An image of the surroundings (a panorama, 2 by 1) as light. Its smaller copies, each half the
//! size of the one before, are what rougher surfaces reflect (a blur that grows with roughness);
//! the light it gives a surface facing each way is kept as nine spherical harmonics (Ramamoorthi
//! and Hanrahan, "An Efficient Representation for Irradiance Environment Maps", 2001), so a shader
//! works it out from a few numbers instead of the whole image.
//!
//! A point `u` across and `v` down the image (0 to 1) looks along [`direction`]: its middle is
//! straight ahead (−Z), its top straight up.

use bayleaf_assets::Image;
use bayleaf_core::math::Vec3;

/// The widest the largest copy is kept: a larger image is halved until it fits.
pub const MAX_WIDTH: u32 = 1024;
/// The harmonics are summed over the first copy at most this wide.
const HARMONICS_WIDTH: u32 = 128;

/// An image of the surroundings, ready to light a scene.
#[derive(Clone, Debug)]
pub struct SkyLight {
    /// Each size of the panorama, largest first: width, height and RGBA light as half floats.
    pub levels: Vec<(u32, u32, Vec<u16>)>,
    /// For a surface facing `n`, the sum of these (rgb in xyz) times [`harmonics_at`] `n` is the
    /// light reaching it divided by π: what a white matte surface gives back.
    pub harmonics: [[f32; 4]; 9],
}

/// The direction a point `u` across and `v` down the panorama (each 0 to 1) looks along.
pub fn direction(u: f32, v: f32) -> Vec3 {
    let (across, down) = ((u - 0.5) * std::f32::consts::TAU, v * std::f32::consts::PI);
    let ring = down.sin();
    Vec3::new(across.sin() * ring, down.cos(), -across.cos() * ring)
}

/// The nine harmonics at direction `n` (unit length), in the order [`SkyLight::harmonics`] keeps.
pub fn harmonics_at(n: Vec3) -> [f32; 9] {
    [
        0.282_095,
        0.488_603 * n.y,
        0.488_603 * n.z,
        0.488_603 * n.x,
        1.092_548 * n.x * n.y,
        1.092_548 * n.y * n.z,
        0.315_392 * (3.0 * n.z * n.z - 1.0),
        1.092_548 * n.x * n.z,
        0.546_274 * (n.x * n.x - n.y * n.y),
    ]
}

/// The light reaching a surface facing `n` divided by π, from `harmonics`.
pub fn light_facing(harmonics: &[[f32; 4]; 9], n: Vec3) -> Vec3 {
    harmonics_at(n.normalize_or(Vec3::Y)).iter().zip(harmonics).fold(Vec3::ZERO, |sum, (y, c)| sum + Vec3::new(c[0], c[1], c[2]) * *y)
}

/// `image`'s light (its light brighter than 1 when it has it, else its colours as light), its
/// smaller copies and its harmonics.
pub fn prepare(image: &Image) -> SkyLight {
    let (mut w, mut h) = (image.width.max(1), image.height.max(1));
    let pixels = (w * h) as usize;
    let mut light: Vec<f32> = match image.light.as_deref() {
        Some(light) if light.len() == pixels * 4 => light.iter().map(|v| half::f16::from_bits(*v).to_f32()).collect(),
        _ if image.rgba.len() == pixels * 4 => {
            image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [srgb_to_linear(p[0]), srgb_to_linear(p[1]), srgb_to_linear(p[2]), 1.0]).collect()
        }
        _ => {
            (w, h) = (1, 1);
            vec![0.0; 4]
        }
    };
    while w > MAX_WIDTH {
        (w, h, light) = halved(w, h, &light);
    }
    let mut levels = vec![(w, h, light)];
    while w > 1 || h > 1 {
        let (nw, nh, smaller) = halved(w, h, &levels[levels.len() - 1].2);
        levels.push((nw, nh, smaller));
        (w, h) = (nw, nh);
    }
    let (hw, hh, small) = levels.iter().find(|(w, _, _)| *w <= HARMONICS_WIDTH).unwrap_or(&levels[0]);
    let harmonics = harmonics_of(*hw, *hh, small);
    let levels = levels
        .into_iter()
        .map(|(w, h, light)| (w, h, light.iter().map(|v| half::f16::from_f32(v.min(f32::from(half::f16::MAX))).to_bits()).collect()))
        .collect();
    SkyLight { levels, harmonics }
}

/// The image half the size (rounded down, at least 1), each pixel the average of the four under it.
fn halved(w: u32, h: u32, light: &[f32]) -> (u32, u32, Vec<f32>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0.0f32; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let at = ((y * nw + x) * 4) as usize;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let from = (((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4) as usize;
                for c in 0..4 {
                    out[at + c] += light[from + c] / 4.0;
                }
            }
        }
    }
    (nw, nh, out)
}

/// The harmonics of the light reaching a surface from the panorama `light` (`w` by `h`), each
/// already turned into light given back (the cosine's share of each band, over π).
fn harmonics_of(w: u32, h: u32, light: &[f32]) -> [[f32; 4]; 9] {
    // The cosine lobe's share of each band (π, 2π/3, π/4), over π.
    const BAND: [f32; 9] = [1.0, 2.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0, 0.25, 0.25, 0.25, 0.25, 0.25];
    let mut sums = [[0.0f32; 4]; 9];
    let pixel = std::f32::consts::TAU / w as f32 * (std::f32::consts::PI / h as f32);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let area = pixel * (v * std::f32::consts::PI).sin();
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            let colour = Vec3::new(light[at], light[at + 1], light[at + 2]) * area;
            for (sum, y) in sums.iter_mut().zip(harmonics_at(direction((x as f32 + 0.5) / w as f32, v))) {
                sum[0] += colour.x * y;
                sum[1] += colour.y * y;
                sum[2] += colour.z * y;
            }
        }
    }
    for (sum, band) in sums.iter_mut().zip(BAND) {
        for c in &mut sum[..3] {
            *c *= band;
        }
    }
    sums
}

fn srgb_to_linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panorama `w` by `h` whose light is `at` each direction.
    fn panorama(w: u32, h: u32, at: impl Fn(Vec3) -> Vec3) -> Image {
        let mut light = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = at(direction((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32));
                light.extend([c.x, c.y, c.z, 1.0].map(|v| half::f16::from_f32(v).to_bits()));
            }
        }
        Image { light: Some(light.into()), ..Image::new(1, w, h, vec![255; (w * h * 4) as usize]) }
    }

    #[test]
    fn the_middle_of_the_panorama_is_ahead_and_its_top_is_up() {
        assert!(direction(0.5, 0.5).distance(Vec3::NEG_Z) < 1e-5);
        assert!(direction(0.75, 0.5).distance(Vec3::X) < 1e-5, "a quarter to the right is right");
        assert!(direction(0.3, 0.0).distance(Vec3::Y) < 1e-5);
    }

    #[test]
    fn light_all_around_gives_a_matte_surface_the_same_back_whichever_way_it_faces() {
        let sky = prepare(&panorama(64, 32, |_| Vec3::new(0.5, 1.0, 2.0)));
        for n in [Vec3::Y, Vec3::NEG_Y, Vec3::X, Vec3::new(0.3, -0.5, 0.8)] {
            let back = light_facing(&sky.harmonics, n);
            assert!(back.distance(Vec3::new(0.5, 1.0, 2.0)) < 0.03, "facing {n}: {back}");
        }
    }

    #[test]
    fn a_bright_side_lights_surfaces_turned_to_it_more_than_those_turned_away() {
        // Bright to the right (+X) and dark everywhere else.
        let sky = prepare(&panorama(128, 64, |d| Vec3::splat(if d.x > 0.5 { 10.0 } else { 0.0 })));
        let (towards, away, up) = (light_facing(&sky.harmonics, Vec3::X), light_facing(&sky.harmonics, Vec3::NEG_X), light_facing(&sky.harmonics, Vec3::Y));
        assert!(towards.x > up.x && up.x > away.x, "towards {towards}, up {up}, away {away}");
        assert!(away.x < towards.x * 0.1, "almost nothing from behind: {away}");
    }

    #[test]
    fn a_large_image_is_halved_to_fit_and_its_copies_go_down_to_one_pixel() {
        let sky = prepare(&panorama(2048, 1024, |_| Vec3::ONE));
        assert!(sky.levels[0].0 <= MAX_WIDTH);
        let last = sky.levels.last().unwrap();
        assert_eq!((last.0, last.1), (1, 1));
        assert!(sky.levels.windows(2).all(|w| w[1].0 == (w[0].0 / 2).max(1) && w[1].1 == (w[0].1 / 2).max(1)), "each half the one before");
    }
}

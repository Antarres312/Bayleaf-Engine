//! A built-in material that blends up to four image layers by weights carried in the vertex colour:
//! how a Terrain's material layers are painted (a splat map). The terrain module makes its chunks'
//! vertex colours from its weight map; the blending is in the shader (`shaders/splat.wgsl`). Layers
//! with a normal map bend the surface by it: the four maps come as one image of four quarters in
//! texture slot 4 (see [`normal_atlas`]), each quarter repeated as its layer's image is.

use std::fmt::Write;
use std::hash::{Hash, Hasher};

use bayleaf_scene::terrain::{MAX_LAYERS, TerrainLayer};

use crate::material::{CompiledMaterial, lit};

/// The material blending `layers` (at most four; the rest are left out), their images in
/// texture slots 0 to 3 in order.
pub fn splat_material(layers: &[TerrainLayer]) -> CompiledMaterial {
    let mut surface = String::new();
    let layer = |i: usize| layers.get(i);
    for i in 0..MAX_LAYERS {
        let color = layer(i).map_or([0.0; 4], |l| l.color);
        let _ = writeln!(surface, "const SPLAT_COLOR_{i}: vec4<f32> = vec4<f32>({});", color.map(lit).join(", "));
    }
    let tiling: Vec<String> = (0..MAX_LAYERS).map(|i| lit(layer(i).map_or(1.0, |l| l.tiling.max(0.01)))).collect();
    let _ = writeln!(surface, "const SPLAT_TILING: vec4<f32> = vec4<f32>({});", tiling.join(", "));
    let roughness: Vec<String> = (0..MAX_LAYERS).map(|i| lit(layer(i).map_or(1.0, |l| l.roughness))).collect();
    let _ = writeln!(surface, "const SPLAT_ROUGHNESS: vec4<f32> = vec4<f32>({});", roughness.join(", "));
    let normals: Vec<String> = (0..MAX_LAYERS).map(|i| lit(if layer(i).is_some_and(|l| !l.normal.is_empty()) { 1.0 } else { 0.0 })).collect();
    // Without normal maps the shader reads no fifth image, and is as it was before they came.
    if normals.iter().any(|n| n != &lit(0.0)) {
        let _ = writeln!(surface, "const SPLAT_NORMALS: vec4<f32> = vec4<f32>({});", normals.join(", "));
        surface.push_str(include_str!("shaders/splat_normals.wgsl"));
        surface.push_str(&include_str!("shaders/splat.wgsl").replace("s.normal, 1.0);", "splat_normal(s, w, total), 1.0);"));
    } else {
        surface.push_str(include_str!("shaders/splat.wgsl"));
    }
    surface.push_str(crate::material::NO_EACH_LIGHT);
    surface.push_str(crate::material::NO_BENT_NORMAL);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    surface.hash(&mut hasher);
    CompiledMaterial {
        textures: layers.iter().take(MAX_LAYERS).map(|l| l.image.clone()).collect(),
        surface,
        key: hasher.finish() | 1,
        transparent: false,
        animated: false,
        outline: None,
        lights: false,
        values: Vec::new(),
        values_key: 0,
        roughness: None,
        properties: Vec::new(),
        reads_second_uvs: false,
    }
}

/// Most pixels along a quarter of [`normal_atlas`]'s image.
pub const NORMAL_QUARTER: u32 = 1024;

/// The layers' normal maps as one image for texture slot 4: four quarters, the first layer's at the
/// top left, the second's at the top right, the third's and fourth's below; each the size of the
/// largest map (at most [`NORMAL_QUARTER`] a side), a map of another size stretched to it, and a
/// layer without one flat. `id` names it (odd, as images from files are).
pub fn normal_atlas(maps: &[Option<&bayleaf_assets::Image>], id: u64) -> bayleaf_assets::Image {
    let side = maps.iter().flatten().map(|m| m.width.max(m.height)).max().unwrap_or(1).clamp(1, NORMAL_QUARTER);
    let width = side as usize * 2;
    let mut rgba = vec![0u8; width * width * 4];
    for quarter in 0..MAX_LAYERS {
        let (ox, oy) = ((quarter % 2) * side as usize, (quarter / 2) * side as usize);
        let map = maps.get(quarter).copied().flatten().filter(|m| m.width > 0 && m.height > 0 && m.rgba.len() >= (m.width * m.height * 4) as usize);
        for y in 0..side as usize {
            for x in 0..side as usize {
                let pixel = match map {
                    Some(m) => {
                        let sx = (x * m.width as usize / side as usize).min(m.width as usize - 1);
                        let sy = (y * m.height as usize / side as usize).min(m.height as usize - 1);
                        let at = (sy * m.width as usize + sx) * 4;
                        [m.rgba[at], m.rgba[at + 1], m.rgba[at + 2], 255]
                    }
                    None => [128, 128, 255, 255],
                };
                let at = ((oy + y) * width + ox + x) * 4;
                rgba[at..at + 4].copy_from_slice(&pixel);
            }
        }
    }
    let mut image = bayleaf_assets::Image::new(id | 1, width as u32, width as u32, rgba);
    image.data = true;
    image
}

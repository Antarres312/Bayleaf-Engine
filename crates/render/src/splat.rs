//! A built-in material that blends up to four image layers by weights carried in the vertex colour:
//! how a Terrain's material layers are painted (a splat map). The terrain module makes its chunks'
//! vertex colours from its weight map; the blending is in the shader (`shaders/splat.wgsl`).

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
    surface.push_str(include_str!("shaders/splat.wgsl"));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    surface.hash(&mut hasher);
    CompiledMaterial {
        textures: layers.iter().take(MAX_LAYERS).map(|l| l.image.clone()).collect(),
        surface,
        key: hasher.finish() | 1,
        transparent: false,
        animated: false,
        outline: None,
    }
}

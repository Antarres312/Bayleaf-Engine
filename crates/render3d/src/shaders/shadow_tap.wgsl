@group(1) @binding(0) var shadow_map: texture_depth_2d_array;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;

// How lit a point is by one tap of shadow map layer `layer` at `uv`: 1 where the depth there is at
// or beyond `reference`, blended between the four nearest texels.
fn shadow_tap(uv: vec2<f32>, layer: i32, reference: f32) -> f32 {
    return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, layer, reference);
}

// On OpenGL the shadow map is read as plain numbers and compared here, as the comparison sampler
// does with linear filtering and its edges clamped. It is read through a plain sampler of the
// nearest texel (`shadow_sampler` in `gpu.rs`), at each texel's middle, rather than loaded without
// one: WebGL then reads 0 everywhere, as if every shape were in shadow.
@group(1) @binding(0) var shadow_map: texture_2d_array<f32>;
@group(1) @binding(1) var shadow_sampler: sampler;

// The depth at texel `p` of layer `layer`.
fn shadow_depth(p: vec2<i32>, size: vec2<i32>, layer: i32) -> f32 {
    return textureSampleLevel(shadow_map, shadow_sampler, (vec2<f32>(p) + vec2<f32>(0.5)) / vec2<f32>(size), layer, 0.0).x;
}

// How lit a point is by one tap of shadow map layer `layer` at `uv`: 1 where the depth there is at
// or beyond `reference`, blended between the four nearest texels.
fn shadow_tap(uv: vec2<f32>, layer: i32, reference: f32) -> f32 {
    let size = vec2<i32>(textureDimensions(shadow_map));
    let at = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let corner = vec2<i32>(floor(at));
    let blend = at - floor(at);
    let last = size - vec2<i32>(1);
    let p00 = clamp(corner, vec2<i32>(0), last);
    let p11 = clamp(corner + vec2<i32>(1), vec2<i32>(0), last);
    let l00 = select(0.0, 1.0, reference <= shadow_depth(p00, size, layer));
    let l10 = select(0.0, 1.0, reference <= shadow_depth(vec2<i32>(p11.x, p00.y), size, layer));
    let l01 = select(0.0, 1.0, reference <= shadow_depth(vec2<i32>(p00.x, p11.y), size, layer));
    let l11 = select(0.0, 1.0, reference <= shadow_depth(p11, size, layer));
    return mix(mix(l00, l10, blend.x), mix(l01, l11, blend.x), blend.y);
}

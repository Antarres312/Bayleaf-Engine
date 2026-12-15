// On OpenGL the shadow map is read as plain numbers and compared here, as the comparison sampler
// does with linear filtering and its edges clamped. The comparison sampler stays bound, unread.
@group(1) @binding(0) var shadow_map: texture_2d_array<f32>;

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
    let l00 = select(0.0, 1.0, reference <= textureLoad(shadow_map, p00, layer, 0).x);
    let l10 = select(0.0, 1.0, reference <= textureLoad(shadow_map, vec2<i32>(p11.x, p00.y), layer, 0).x);
    let l01 = select(0.0, 1.0, reference <= textureLoad(shadow_map, vec2<i32>(p00.x, p11.y), layer, 0).x);
    let l11 = select(0.0, 1.0, reference <= textureLoad(shadow_map, p11, layer, 0).x);
    return mix(mix(l00, l10, blend.x), mix(l01, l11, blend.x), blend.y);
}

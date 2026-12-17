// Text in the world: each glyph a quad showing its part of the font's atlas. A distance-field
// atlas holds how far each pixel is from the letters' edge (0.5 on it, more inside): the edge is
// found at any size, softened over about a screen pixel, and an outline grows out from it. A
// coverage atlas holds how much of each pixel the letters cover, shown as it is. Fogged like the
// scene.

@group(2) @binding(0) var atlas: texture_2d<f32>;
@group(2) @binding(4) var atlas_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    // xy: the texture coordinates across the quad, (0, 0) at its top left.
    @location(11) uv: vec4<f32>,
};

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    // The outline's colour.
    @location(6) outline_color: vec4<f32>,
    // x: how far the outline reaches past the edge, in the field's distance; y: 1 for a distance
    // field, 0 for coverage.
    @location(7) text: vec4<f32>,
    @location(9) color: vec4<f32>,
    // The glyph's part of the atlas: offset x and y, then width and height.
    @location(12) uv_rect: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) outline_color: vec4<f32>,
    @location(4) @interpolate(flat) text: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let world = model * vec4<f32>(v.position, 1.0);
    var out: VertexOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.color = i.color;
    out.uv = v.uv.xy * i.uv_rect.zw + i.uv_rect.xy;
    out.outline_color = i.outline_color;
    out.text = i.text;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let field = textureSample(atlas, atlas_sampler, in.uv).a;
    var color = in.color.rgb;
    var alpha = in.color.a * field;
    // About one screen pixel of the field, so edges are smooth near and far. Worked out before the
    // branch: a derivative must be taken where every pixel takes the same path, or browsers refuse
    // the shader.
    let soft = max(fwidth(field) * 0.75, 1e-4);
    if (in.text.y > 0.5) {
        let fill = smoothstep(0.5 - soft, 0.5 + soft, field);
        let edge = 0.5 - in.text.x;
        let outer = smoothstep(edge - soft, edge + soft, field);
        if (in.text.x > 0.0) {
            color = mix(in.outline_color.rgb, in.color.rgb, fill);
            alpha = outer * mix(in.outline_color.a, in.color.a, fill);
        } else {
            alpha = in.color.a * fill;
        }
    }
    if (globals.fog.w > 0.0) {
        let hidden = 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, in.world_pos));
        color = mix(color, globals.fog.rgb, hidden);
    }
    if (alpha <= 0.002) {
        discard;
    }
    return vec4<f32>(color, alpha);
}

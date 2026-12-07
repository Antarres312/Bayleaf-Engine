// 2D drawing: sprites, without light: their colour times their image, fogged like the scene.

@group(2) @binding(0) var image: texture_2d<f32>;
@group(2) @binding(4) var image_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(11) uv: vec2<f32>,
};

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(9) color: vec4<f32>,
    // The part of the image shown: offset x and y, then width and height.
    @location(12) uv_rect: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let world = model * vec4<f32>(v.position, 1.0);
    var out: VertexOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.color = i.color;
    out.uv = v.uv * i.uv_rect.zw + i.uv_rect.xy;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = textureSample(image, image_sampler, in.uv);
    var color = in.color.rgb * texel.rgb;
    if (globals.fog.w > 0.0) {
        let hidden = 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, in.world_pos));
        color = mix(color, globals.fog.rgb, hidden);
    }
    return vec4<f32>(color, in.color.a * texel.a);
}

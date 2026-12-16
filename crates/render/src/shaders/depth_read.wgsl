// The depth a frame drew, made small for lines drawn over the picture (see depth_picture.rs): each
// texel keeps the farthest depth of its block of pixels and of their samples, so a line lying on a
// surface or along its edge counts as seen.

// The depth read as plain numbers: GLSL (OpenGL, WebGL) cannot load texels from a depth texture.
@group(0) @binding(0) var scene_depth: texture_multisampled_2d<f32>;
// x: pixels across a block, y: samples a pixel
@group(0) @binding(1) var<uniform> read: vec4<u32>;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let block = i32(read.x);
    let start = vec2<i32>(at.xy) * block;
    var farthest = 0.0;
    for (var y = 0; y < block; y++) {
        for (var x = 0; x < block; x++) {
            let p = min(start + vec2<i32>(x, y), size - vec2<i32>(1, 1));
            for (var s = 0; s < i32(read.y); s++) {
                farthest = max(farthest, textureLoad(scene_depth, p, s).x);
            }
        }
    }
    return vec4<f32>(farthest, 0.0, 0.0, 1.0);
}

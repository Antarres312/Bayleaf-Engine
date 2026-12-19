// An object's reflection face (Object Reflections, see reflections.rs): the scene's colour as drawn,
// and in alpha how far from where the face was drawn what each pixel shows lies, from the depth the
// face drew (the sky, where nothing was drawn, as far as SKY). The face's camera sees a quarter
// turn each way, so a pixel's ray is (x, y, 1) long for each unit of depth along it.

// The colour the face drew, resolved, and its depth: read as plain numbers (GLSL, on OpenGL and
// WebGL, cannot load texels from a depth texture); multisampled or not as the face was drawn.
@group(0) @binding(0) var face_color: texture_2d<f32>;
@group(0) @binding(1) var face_depth: texture_multisampled_2d<f32>;

// How near and far the faces' cameras see, and the sky's distance (put in by reflections.rs).
const NEAR: f32 = @near;
const FAR: f32 = @far;
const SKY: f32 = @sky;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_store(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let color = textureLoad(face_color, p, 0);
    let depth = textureLoad(face_depth, p, 0).x;
    if (depth >= 1.0) {
        return vec4<f32>(color.rgb, SKY);
    }
    // The depth along the face's own axis (a perspective's depth back to distance), then along the
    // pixel's ray.
    let along = NEAR * FAR / (FAR - depth * (FAR - NEAR));
    let ndc = at.xy / vec2<f32>(textureDimensions(face_color)) * 2.0 - vec2<f32>(1.0);
    return vec4<f32>(color.rgb, min(along * sqrt(1.0 + dot(ndc, ndc)), SKY));
}

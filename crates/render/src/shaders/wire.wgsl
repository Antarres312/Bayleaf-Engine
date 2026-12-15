// Wireframe: the edges of each shape's triangles as lines (a line list made from its triangles),
// placed as the shapes are, skin and wind included. Pulled a little toward the eye, so a line lies
// over the surface it edges rather than flickering with it.

// How far toward the eye a line is pulled, in depth (0 near, 1 far).
const PULL: f32 = 0.00003;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(13) joints: vec4<u32>,
    @location(14) weights: vec4<f32>,
};

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(15) skin: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let placed = model * bl_skin(v.joints, v.weights, i.skin) * vec4<f32>(v.position, 1.0);
    let world = vec4<f32>(placed.xyz + bl_sway(model, placed.xyz, i.skin, globals.camera_pos.w), 1.0);
    var clip = globals.view_proj * world;
    clip.z = max(clip.z - PULL * clip.w, 0.0);
    return clip;
}

// Light lines over the background in the wireframe view; dark ones over the lit shapes.
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    if (globals.view_mode.x < 2.5) {
        return vec4<f32>(0.8, 0.8, 0.8, 1.0);
    }
    return vec4<f32>(0.01, 0.01, 0.012, 1.0);
}

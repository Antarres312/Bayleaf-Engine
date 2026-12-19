// Reflection Volumes' pictures made ready for the shapes (see reflections.rs): the six faces the
// scene was drawn into get their smaller copies, then the reflection map's levels are filled from
// them, each blurred over a wider cone for rougher surfaces.

struct Step {
    // x: the face a smaller copy is made of; y: how far round from each direction the taps reach
    // (radians); z: the faces' level the taps read; w: 1 when alpha keeps the faces' distances
    // (an object's pictures, the map's sharpest level), which are read unblurred from the sharpest
    // faces.
    a: vec4<f32>,
};

@group(0) @binding(0) var source: texture_cube<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> pass_info: Step;

struct FullOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> FullOut {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FullOut;
    out.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// The direction a cube map reads through the point `uv` (0 to 1, from the top left) of its face
// `face` (+X, -X, +Y, -Y, +Z, -Z).
fn face_dir(face: u32, uv: vec2<f32>) -> vec3<f32> {
    let s = uv.x * 2.0 - 1.0;
    let t = uv.y * 2.0 - 1.0;
    switch face {
        case 0u: { return normalize(vec3<f32>(1.0, -t, -s)); }
        case 1u: { return normalize(vec3<f32>(-1.0, -t, s)); }
        case 2u: { return normalize(vec3<f32>(s, 1.0, t)); }
        case 3u: { return normalize(vec3<f32>(s, -1.0, -t)); }
        case 4u: { return normalize(vec3<f32>(s, -t, 1.0)); }
        default: { return normalize(vec3<f32>(-s, -t, -1.0)); }
    }
}

// The faces hold the scene upside down (each drawn by an ordinary camera, see reflections.rs): the
// cube's direction that shows the world's direction `d`.
fn in_cube(d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(d.x, -d.y, d.z);
}

// The direction through the point `uv` of an octahedral map (the inverse of bl_octahedral in
// common.wgsl: the fold of the lower half undoes itself).
fn octahedral_dir(uv: vec2<f32>) -> vec3<f32> {
    let p = uv * 2.0 - vec2<f32>(1.0);
    var d = vec3<f32>(p.x, 1.0 - abs(p.x) - abs(p.y), p.y);
    if (d.y < 0.0) {
        let folded = (vec2<f32>(1.0) - abs(d.zx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), d.xz >= vec2<f32>(0.0));
        d = vec3<f32>(folded.x, d.y, folded.y);
    }
    return normalize(d);
}

// A face's next smaller copy: the level above read through this texel's middle, which blends the
// four texels it covers. Alpha is how much of it shapes cover (Scene Reflections draw no sky; a
// Reflection Volume's pictures are covered everywhere), and the colour is already multiplied by it.
@fragment
fn fs_down(in: FullOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(source, source_sampler, face_dir(u32(pass_info.a.x), in.uv), 0.0);
}

// A level of the reflection map: the faces seen around this texel's direction, over a cone as wide
// as the level's roughness calls for (its middle, then three rings of eight, nearer ones counting
// more).
@fragment
fn fs_convert(in: FullOut) -> @location(0) vec4<f32> {
    let d = octahedral_dir(in.uv);
    let spread = pass_info.a.y;
    let level = pass_info.a.z;
    var sum = textureSampleLevel(source, source_sampler, in_cube(d), level);
    var weights = 1.0;
    if (spread > 0.0) {
        let side = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(d.y) > 0.9);
        let t = normalize(cross(side, d));
        let b = cross(d, t);
        for (var ring = 1; ring <= 3; ring = ring + 1) {
            let outward = f32(ring) / 3.0;
            let r = spread * outward;
            let w = exp(-2.0 * outward * outward);
            for (var k = 0; k < 8; k = k + 1) {
                let around = (f32(k) + 0.5 * f32(ring)) * 0.7853982;
                let dir = normalize(d * cos(r) + (t * cos(around) + b * sin(around)) * sin(r));
                sum = sum + textureSampleLevel(source, source_sampler, in_cube(dir), level) * w;
                weights = weights + w;
            }
        }
    }
    var out = sum / weights;
    if (pass_info.a.w > 0.5) {
        out.a = textureSampleLevel(source, source_sampler, in_cube(d), 0.0).a;
    }
    return out;
}

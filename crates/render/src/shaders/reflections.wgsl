// Reflection Volumes' pictures made ready for the shapes (see reflections.rs): the six faces the
// scene was drawn into get their smaller copies, then the reflection map's levels are filled from
// them, each blurred over a wider cone for rougher surfaces.

struct Step {
    // x: the face a smaller copy is made of; y: how far round from each direction the taps reach
    // (radians); z: the faces' level the taps read.
    a: vec4<f32>,
};

@group(0) @binding(0) var source: texture_cube<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> pass_info: Step;
// The same faces read a texel at a time (an object's distances, which blending would smear across
// outlines): only by fs_texels, as OpenGL and WebGL read a texture with one sampler in a shader.
@group(0) @binding(3) var source_texels: sampler;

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

// The face (+X, -X, +Y, -Y, +Z, -Z) and the point on it (0 to 1, from the top left) a cube map
// reads in direction `d`: the inverse of face_dir.
fn face_of(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    if (a.x >= a.y && a.x >= a.z) {
        if (d.x > 0.0) {
            return vec3<f32>(0.0, vec2<f32>(-d.z, -d.y) / a.x * 0.5 + vec2<f32>(0.5));
        }
        return vec3<f32>(1.0, vec2<f32>(d.z, -d.y) / a.x * 0.5 + vec2<f32>(0.5));
    }
    if (a.y >= a.z) {
        if (d.y > 0.0) {
            return vec3<f32>(2.0, vec2<f32>(d.x, d.z) / a.y * 0.5 + vec2<f32>(0.5));
        }
        return vec3<f32>(3.0, vec2<f32>(d.x, -d.z) / a.y * 0.5 + vec2<f32>(0.5));
    }
    if (d.z > 0.0) {
        return vec3<f32>(4.0, vec2<f32>(d.x, -d.y) / a.z * 0.5 + vec2<f32>(0.5));
    }
    return vec3<f32>(5.0, vec2<f32>(-d.x, -d.y) / a.z * 0.5 + vec2<f32>(0.5));
}

// Distances this many times apart (or more) belong to different surfaces: as bl_object_apart in
// common.wgsl, for faces `size` texels a side (the map has twice as many).
fn apart(size: f32) -> f32 {
    return 1.1 + 20.0 / size;
}

// A distance with how much of its pixel that surface covers (0 to 1), as an object's pictures keep
// them in alpha: the distance as a half float whose lowest three bits are the share, in sevenths.
fn pack_far(far: f32, cover: f32) -> f32 {
    let bits = pack2x16float(vec2<f32>(far, 0.0)) & 0xfff8u;
    return unpack2x16float(bits | u32(round(clamp(cover, 0.0, 1.0) * 7.0))).x;
}

// The distance and share `pack_far` kept in `a`.
fn unpack_far(a: f32) -> vec2<f32> {
    let bits = pack2x16float(vec2<f32>(a, 0.0));
    return vec2<f32>(unpack2x16float(bits & 0xfff8u).x, f32(bits & 7u) / 7.0);
}

// Which of four neighbouring texels own a point between them, with distances `far`, shares of their
// own pixels `cover` (see pack_far) and blend weights `w`: the nearest surface where it covers at
// least half of the point (its texels by their shares, the others by what their own surface leaves
// of them), so its outline runs between texels where their shares put it; else the nearest of the
// rest, or what lies past that. xyzw: each texel's weight in what the point shows (not adding up to
// 1); returned with how much of the point that surface covers.
struct Owned {
    weights: vec4<f32>,
    cover: f32,
};

fn own(far: vec4<f32>, cover: vec4<f32>, w: vec4<f32>, apart: f32) -> Owned {
    let one = vec4<f32>(1.0);
    let none = vec4<f32>(0.0);
    let near = min(min(far.x, far.y), min(far.z, far.w));
    let in_near = select(none, one, far <= vec4<f32>(near * apart));
    let covered = dot(mix(one - cover, cover, in_near), w);
    var owner = in_near;
    var out: Owned;
    out.cover = covered;
    let rest = one - in_near;
    // Past the nearest surface: the nearest of the rest (when there is any), or what is left.
    if (covered < 0.5 && dot(rest, w + vec4<f32>(1e-4)) > 0.0) {
        let huge = vec4<f32>(3.0e38);
        let others = select(far, huge, rest < vec4<f32>(0.5));
        let next = min(min(others.x, others.y), min(others.z, others.w));
        let in_next = rest * select(none, one, far <= vec4<f32>(next * apart));
        owner = select(rest - in_next, in_next, dot(in_next, w) >= 0.5 * dot(rest, w));
        out.cover = 1.0 - covered;
    }
    // A hair for each owning texel, so a point right on another texel still reads its owners.
    out.weights = (w + vec4<f32>(1e-4)) * owner;
    return out;
}

// An object's sharpest level (Object Reflections): the four face texels around direction `d` (the
// cube's), blended as bl_object_seen in common.wgsl blends the map's, only those of the surface
// that owns the point (so no distance lies between a near outline and what is behind it), with how
// much of the map's texel that surface covers.
fn object_texels(d: vec3<f32>) -> vec4<f32> {
    let size = f32(textureDimensions(source, 0).x);
    let on = face_of(d);
    let face = u32(on.x);
    let at = on.yz * size - vec2<f32>(0.5);
    let f = at - floor(at);
    let first = floor(at);
    // Each texel read at its middle, a texel at a time; one past the face's edge reads the
    // neighbouring face.
    let t00 = textureSampleLevel(source, source_texels, face_dir(face, (first + vec2<f32>(0.5, 0.5)) / size), 0.0);
    let t10 = textureSampleLevel(source, source_texels, face_dir(face, (first + vec2<f32>(1.5, 0.5)) / size), 0.0);
    let t01 = textureSampleLevel(source, source_texels, face_dir(face, (first + vec2<f32>(0.5, 1.5)) / size), 0.0);
    let t11 = textureSampleLevel(source, source_texels, face_dir(face, (first + vec2<f32>(1.5, 1.5)) / size), 0.0);
    let k00 = unpack_far(t00.a);
    let k10 = unpack_far(t10.a);
    let k01 = unpack_far(t01.a);
    let k11 = unpack_far(t11.a);
    let far = vec4<f32>(k00.x, k10.x, k01.x, k11.x);
    let w = vec4<f32>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    let owned = own(far, vec4<f32>(k00.y, k10.y, k01.y, k11.y), w, apart(size));
    let weights = owned.weights;
    let total = dot(weights, vec4<f32>(1.0));
    let color = (t00.rgb * weights.x + t10.rgb * weights.y + t01.rgb * weights.z + t11.rgb * weights.w) / total;
    return vec4<f32>(color, pack_far(dot(far, weights) / total, owned.cover));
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
    return sum / weights;
}

// An object's pictures' sharpest level (Object Reflections): what the sharpest faces show around
// this texel's direction, with its distance in alpha, a surface at a time (object_texels).
@fragment
fn fs_texels(in: FullOut) -> @location(0) vec4<f32> {
    return object_texels(in_cube(octahedral_dir(in.uv)));
}

// Ambient occlusion, in two passes over what the shapes' surface pass wrote (see mesh.wgsl's
// fs_surface): `fs_open` works out how open each point is, `fs_open_blur` smooths that and turns it
// into how much of the pixel's colour stays.
//
// `fs_open` samples the half sphere above each point (around the surface's own normal) and counts
// the samples that the visible surface hides. Each pixel turns its samples by its place in a 4 by 4
// pattern, so neighbouring pixels sample different directions; `fs_open_blur` averages a 4 by 4
// window (a 5 by 5 one whose outer rows and columns count half), which holds every turn of the
// pattern once, so the pattern leaves no grain. It averages only across the same surface: points
// near the pixel's plane, facing its way.
//
// Occlusion darkens only the light from all around: the share of the colour that is (the surface
// pass's weight alpha) the diffuse light from around, and the reflection from around as much as
// the surface is rough (roughness squared). A mirror's reflection and the light from lights stay.

struct Open {
    // x: strength (0 to 1), y: radius (world units), z, w: the picture's size in pixels
    a: vec4<f32>,
};

@group(1) @binding(0) var surface_depth: texture_2d<f32>;
// xyz: the normal, w: roughness
@group(1) @binding(1) var surface_normal: texture_2d<f32>;
// a: the share of the colour that occlusion darkens
@group(1) @binding(2) var surface_weight: texture_2d<f32>;
// How open each point is (`fs_open`), for the blur. (The first pass binds another picture here,
// which it does not read.)
@group(1) @binding(3) var openness: texture_2d<f32>;
@group(1) @binding(4) var<uniform> open: Open;

// Samples a point takes.
const SAMPLES: i32 = 16;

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

fn picture_size() -> vec2<i32> {
    return max(vec2<i32>(open.a.zw), vec2<i32>(1));
}

fn depth_at(p: vec2<i32>) -> f32 {
    return textureLoad(surface_depth, clamp(p, vec2<i32>(0), picture_size() - vec2<i32>(1)), 0).x;
}

// The world position of pixel `p` at `depth`.
fn world_at(p: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(p) + vec2<f32>(0.5)) / vec2<f32>(picture_size());
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = globals.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// The surface's normal at pixel `p`, turned to face the eye from `here`.
fn normal_at(p: vec2<i32>, here: vec3<f32>) -> vec3<f32> {
    let stored = textureLoad(surface_normal, p, 0).xyz;
    var n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(stored), dot(stored, stored) > 1e-6);
    if (dot(n, globals.camera_pos.xyz - here) < 0.0) {
        n = -n;
    }
    return n;
}

// The pixel's place in a 4 by 4 ordered pattern, as a number from 0 to 1: neighbours far apart.
fn pattern(p: vec2<i32>) -> f32 {
    let x = u32(p.x) & 3u;
    let y = u32(p.y) & 3u;
    let both = x ^ y;
    let v = ((both & 1u) << 3u) | ((y & 1u) << 2u) | (both & 2u) | ((y >> 1u) & 1u);
    return (f32(v) + 0.5) / 16.0;
}

// How open the point at pixel `p` is: 1 open, less where surfaces nearby hide the half sphere above
// it (a corner where a wall meets the floor, a crease, the ground under a low shape).
@fragment
fn fs_open(in: FullOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(in.clip.xy));
    let depth = depth_at(p);
    if (depth >= 1.0) {
        return vec4<f32>(1.0);
    }
    let here = world_at(p, depth);
    let n = normal_at(p, here);
    let side = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(side, n));
    let b = cross(n, t);
    let radius = max(open.a.y, 0.01);
    let turn = pattern(p) * 6.2831853;
    // Lifted a little off the surface, so it does not hide itself.
    let start = here + n * radius * 0.03;
    let distance_here = distance(here, globals.camera_pos.xyz);
    let size = vec2<f32>(picture_size());
    var blocked = 0.0;
    for (var i = 0; i < SAMPLES; i = i + 1) {
        let k = (f32(i) + 0.5) / f32(SAMPLES);
        // Spread over the half sphere: round it by the golden angle, from low to high.
        let angle = f32(i) * 2.39996 + turn;
        let height = 0.1 + 0.9 * fract(k * 7.0);
        let flat_part = sqrt(1.0 - height * height);
        let direction = t * (cos(angle) * flat_part) + b * (sin(angle) * flat_part) + n * height;
        // Nearer samples count more often: closer surfaces darken more.
        let reach = radius * mix(0.15, 1.0, k * k);
        let sample = start + direction * reach;
        let clip = globals.view_proj * vec4<f32>(sample, 1.0);
        if (clip.w <= 1e-6) {
            continue;
        }
        let ndc = clip.xy / clip.w;
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if (any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
            continue;
        }
        let q = vec2<i32>(uv * size);
        let d = depth_at(q);
        if (d >= 1.0) {
            continue;
        }
        let surface = distance(world_at(q, d), globals.camera_pos.xyz);
        // The visible surface there stands in front of the sample, and not far in front of this
        // point (a shape far nearer the eye casts no occlusion here).
        if (surface < distance(sample, globals.camera_pos.xyz) - radius * 0.02) {
            blocked = blocked + smoothstep(0.0, 1.0, radius / max(abs(distance_here - surface), 1e-4));
        }
    }
    return vec4<f32>(vec3<f32>(1.0 - clamp(blocked / f32(SAMPLES) * 1.5, 0.0, 1.0)), 1.0);
}

// How much of the pixel's colour stays: its openness averaged over the same surface around it,
// then darkening only the share of the colour that is light from around, by the strength.
@fragment
fn fs_open_blur(in: FullOut) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(in.clip.xy));
    let depth = depth_at(p);
    let share = textureLoad(surface_weight, p, 0).a;
    if (depth >= 1.0 || share <= 0.0) {
        return vec4<f32>(1.0);
    }
    let here = world_at(p, depth);
    let n = normal_at(p, here);
    // How far off the pixel's plane a neighbour may lie and still be the same surface.
    let near = max(open.a.y * 0.1, distance(here, globals.camera_pos.xyz) * 0.01);
    var total = 0.0;
    var sum = 0.0;
    for (var dy = -2; dy <= 2; dy = dy + 1) {
        for (var dx = -2; dx <= 2; dx = dx + 1) {
            let q = clamp(p + vec2<i32>(dx, dy), vec2<i32>(0), picture_size() - vec2<i32>(1));
            let dq = depth_at(q);
            if (dq >= 1.0) {
                continue;
            }
            let point = world_at(q, dq);
            let off_plane = abs(dot(point - here, n));
            let facing = max(dot(normal_at(q, point), n), 0.0);
            let edge = select(1.0, 0.5, abs(dx) == 2) * select(1.0, 0.5, abs(dy) == 2);
            let w = edge * (1.0 - smoothstep(0.0, near, off_plane)) * facing * facing * facing * facing;
            sum = sum + textureLoad(openness, q, 0).r * w;
            total = total + w;
        }
    }
    let opened = select(textureLoad(openness, p, 0).r, sum / total, total > 1e-3);
    let kept = 1.0 - clamp(open.a.x, 0.0, 1.0) * (1.0 - opened) * clamp(share, 0.0, 1.0);
    return vec4<f32>(vec3<f32>(kept), 1.0);
}

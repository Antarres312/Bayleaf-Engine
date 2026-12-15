// Screen reflections: for each pixel of a smooth shape, its reflected ray is followed in steps
// across the picture's depth (a linear march with a refinement by halves at the end, as in McGuire
// and Mara 2014, "Efficient GPU Screen-Space Ray Tracing", without its hierarchy). Where the ray
// passes just behind a surface the picture shows, that surface's colour takes the place of the
// reflection the shape was drawn with (a Reflection Volume's or the sky's), faded out toward the
// picture's edges, toward the ray's end, for rougher shapes and for rays coming back toward the
// eye. Where it meets nothing, the shape keeps its own reflection.

struct Reflect {
    // x: how much of what the ray meets replaces the reflection, y: how far a ray goes (world
    // units), z: steps along it
    a: vec4<f32>,
};

@group(1) @binding(0) var scene_color: texture_2d<f32>;
// What the shapes' surface pass wrote (see mesh.wgsl's fs_surface).
@group(1) @binding(1) var surface_normal: texture_2d<f32>;
@group(1) @binding(2) var surface_reflected: texture_2d<f32>;
@group(1) @binding(3) var surface_weight: texture_2d<f32>;
// Its depth, read as plain numbers.
@group(1) @binding(4) var surface_depth: texture_2d<f32>;
@group(1) @binding(5) var color_sampler: sampler;
@group(1) @binding(6) var<uniform> reflect_info: Reflect;

// Rougher shapes than this reflect nothing on the screen; they fade out on the way to it.
const ROUGHEST: f32 = 0.6;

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

fn texel_at(uv: vec2<f32>) -> vec2<i32> {
    let size = vec2<i32>(textureDimensions(surface_depth));
    return clamp(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(0), size - vec2<i32>(1));
}

// The world position a depth stands for at `uv`.
fn world_at(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = globals.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// How far behind what the picture shows at its spot the point `p` lies (less than 0: in front of
// it, or nothing there), and where it shows (xy, uv); z less than 0 when it is off the picture or
// behind the eye.
fn behind_at(p: vec3<f32>) -> vec4<f32> {
    let clip = globals.view_proj * vec4<f32>(p, 1.0);
    if (clip.w <= 1e-4) {
        return vec4<f32>(0.0, 0.0, -1.0, -1.0);
    }
    let ndc = clip.xy / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec4<f32>(uv, -1.0, -1.0);
    }
    let depth = textureLoad(surface_depth, texel_at(uv), 0).x;
    if (depth >= 1.0) {
        return vec4<f32>(uv, 1.0, -1.0);
    }
    let eye = globals.camera_pos.xyz;
    return vec4<f32>(uv, 1.0, distance(p, eye) - distance(world_at(uv, depth), eye));
}

// A number from 0 to 1 that changes from pixel to pixel, so neighbouring rays step differently.
fn pixel_noise(uv: vec2<f32>) -> f32 {
    let p = floor(uv * vec2<f32>(textureDimensions(surface_depth)));
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fs_reflect(in: FullOut) -> @location(0) vec4<f32> {
    let here = textureSampleLevel(scene_color, color_sampler, in.uv, 0.0);
    let at = texel_at(in.uv);
    let surface = textureLoad(surface_normal, at, 0);
    let reflected = textureLoad(surface_reflected, at, 0);
    let weight = textureLoad(surface_weight, at, 0).rgb;
    let roughness = surface.w;
    if (reflected.a < 0.5 || roughness >= ROUGHEST || max(weight.r, max(weight.g, weight.b)) <= 0.0) {
        return here;
    }
    let depth = textureLoad(surface_depth, at, 0).x;
    if (depth >= 1.0) {
        return here;
    }
    let eye = globals.camera_pos.xyz;
    let pos = world_at(in.uv, depth);
    let n = normalize(surface.xyz);
    let v = normalize(eye - pos);
    let r = reflect(-v, n);
    let reach = reflect_info.a.y;
    let steps = clamp(u32(reflect_info.a.z), 1u, 128u);
    let step_length = reach / f32(steps);
    // Lifted off the surface a little, so the ray does not meet the surface it leaves.
    let start = pos + n * (0.01 + distance(pos, eye) * 0.002);
    let jitter = pixel_noise(in.uv);
    var near = 0.0;
    var far = -1.0;
    for (var i = 0u; i < steps; i = i + 1u) {
        let t = (f32(i) + 0.5 + 0.5 * jitter) * step_length;
        let seen = behind_at(start + r * t);
        if (seen.z < 0.0) {
            break;
        }
        // Behind a surface, but not so far that the ray passed behind it instead of meeting it.
        let thickness = step_length * 2.0 + distance(start + r * t, eye) * 0.02;
        if (seen.w > 0.0 && seen.w < thickness) {
            far = t;
            break;
        }
        near = t;
    }
    if (far < 0.0) {
        return here;
    }
    for (var i = 0; i < 5; i = i + 1) {
        let mid = (near + far) * 0.5;
        if (behind_at(start + r * mid).w > 0.0) {
            far = mid;
        } else {
            near = mid;
        }
    }
    let hit = behind_at(start + r * far);
    if (hit.z < 0.0) {
        return here;
    }
    // A surface turned away from the ray shows its back, which the picture does not hold.
    let met = textureLoad(surface_normal, texel_at(hit.xy), 0).xyz;
    if (dot(met, r) > 0.1) {
        return here;
    }
    let color = textureSampleLevel(scene_color, color_sampler, hit.xy, 0.0).rgb;
    let border = min(min(hit.x, 1.0 - hit.x), min(hit.y, 1.0 - hit.y));
    let amount = reflect_info.a.x
        * smoothstep(0.0, 0.08, border)
        * (1.0 - smoothstep(0.7, 1.0, far / reach))
        * (1.0 - smoothstep(ROUGHEST * 0.5, ROUGHEST, roughness))
        * (1.0 - smoothstep(0.5, 0.9, dot(r, v)));
    return vec4<f32>(max(here.rgb + (color * weight - reflected.rgb) * amount, vec3<f32>(0.0)), here.a);
}

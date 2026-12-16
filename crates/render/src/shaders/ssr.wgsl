// Screen reflections, in two passes.
//
// `fs_trace` follows each smooth pixel's reflected ray across the picture, pixel by pixel where it
// matters and in large strides where it does not: the ray is a straight line in the picture's own
// space (across, down and depth, which a perspective keeps straight), walked through a pyramid of
// the picture's nearest depths (`hiz`: each level holds the nearest depth of four texels of the
// one below), as McGuire and Mara 2014 ("Efficient GPU Screen-Space Ray Tracing") and Uludag 2014
// ("Hi-Z Screen-Space Cone-Traced Reflections", GPU Pro 5) describe. In a cell whose nearest depth
// lies behind the ray, the ray can cross the whole cell, so it climbs to a coarser level; where it
// might meet something, it goes down a level; at the finest level it meets what the picture shows
// there when it lies just behind it (within a thickness that grows with the distance from the eye).
// Rougher surfaces send several rays, spread as their roughness spreads light (GGX), and read the
// colour they meet from blurred copies of the picture, the blurrier the wider the cone.
//
// `fs_resolve` puts what the rays met in place of the reflection the shape was drawn with (a
// Reflection Volume's or the sky's), as much as the rays were sure of it; rough surfaces average it
// with their neighbours' of the same surface. Rays that leave the picture, pass behind everything
// or come back toward the eye keep the shape's own reflection, fading into it smoothly.

struct Reflect {
    // x: how much of what the rays meet replaces the reflection, y: how far a ray goes (world
    // units), z: most steps through the depth pyramid, w: the depth pyramid's levels
    a: vec4<f32>,
    // x, y: the picture's size in pixels; z: the colour pyramid's levels
    b: vec4<f32>,
};

// The scene's colour and its blurred copies (smaller levels).
@group(1) @binding(0) var scene_color: texture_2d<f32>;
// What the shapes' surface pass wrote (see mesh.wgsl's fs_surface).
@group(1) @binding(1) var surface_normal: texture_2d<f32>;
@group(1) @binding(2) var surface_reflected: texture_2d<f32>;
@group(1) @binding(3) var surface_weight: texture_2d<f32>;
// The nearest depth of each cell, a level for each size of cell (level 0 the picture's depth).
@group(1) @binding(4) var hiz: texture_2d<f32>;
@group(1) @binding(5) var color_sampler: sampler;
@group(1) @binding(6) var<uniform> reflect_info: Reflect;
// What `fs_trace` found: rgb the colour the rays met times how sure each was, a how sure they were.
// (The trace pass binds another picture here, which it does not read.)
@group(1) @binding(7) var traced: texture_2d<f32>;

// Rougher shapes than this reflect nothing on the screen; they fade out on the way to it.
const ROUGHEST: f32 = 0.6;
// Smoother than this, one ray straight along the mirror direction.
const SMOOTH: f32 = 0.08;
// Most rays a pixel sends.
const MOST_RAYS: u32 = 4u;
// How deep the shapes the picture shows are taken to be: this share of their distance from the
// eye, and at least this much (world units).
const THICKNESS: f32 = 0.12;
const THINNEST: f32 = 0.1;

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

fn picture_size() -> vec2<f32> {
    return max(reflect_info.b.xy, vec2<f32>(1.0));
}

// The world position a depth stands for at `uv`.
fn world_at(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = globals.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// A clip-space point in the picture's own space: pixels across and down, and depth.
fn to_picture(clip: vec4<f32>) -> vec3<f32> {
    let ndc = clip.xyz / clip.w;
    return vec3<f32>((ndc.x * 0.5 + 0.5) * picture_size().x, (0.5 - ndc.y * 0.5) * picture_size().y, ndc.z);
}

// Numbers from 0 to 1 that change from pixel to pixel and from ray to ray (R2 sequence over a
// per-pixel hash), so neighbouring pixels spread their rays differently.
fn spread_noise(pixel: vec2<f32>, ray: u32) -> vec2<f32> {
    let seed = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    return fract(vec2<f32>(seed) + f32(ray + 1u) * vec2<f32>(0.7548776662, 0.5698402910));
}

// A direction around `n` as the GGX distribution of `roughness` spreads them (`u` from 0 to 1).
fn ggx_half(n: vec3<f32>, roughness: f32, u: vec2<f32>) -> vec3<f32> {
    let a = roughness * roughness;
    let phi = 6.2831853 * u.x;
    let cos_theta = sqrt((1.0 - u.y) / (1.0 + (a * a - 1.0) * u.y));
    let sin_theta = sqrt(max(1.0 - cos_theta * cos_theta, 0.0));
    let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.y) < 0.999);
    let tangent = normalize(cross(up, n));
    let bitangent = cross(n, tangent);
    return normalize(tangent * (cos(phi) * sin_theta) + bitangent * (sin(phi) * sin_theta) + n * cos_theta);
}

// What the picture shows at `cell` of `level` of the depth pyramid.
fn nearest_depth(cell: vec2<f32>, level: i32) -> f32 {
    let dims = vec2<i32>(textureDimensions(hiz, level));
    return textureLoad(hiz, clamp(vec2<i32>(cell), vec2<i32>(0), dims - vec2<i32>(1)), level).x;
}

// Where a ray from `start` (world) along `r` meets what the picture shows: xy its place (0 to 1),
// z how far along the ray (world units), w 1 when it met something, else 0.
fn trace(start: vec3<f32>, r: vec3<f32>, reach: f32) -> vec4<f32> {
    let miss = vec4<f32>(0.0);
    let c0 = globals.view_proj * vec4<f32>(start, 1.0);
    let cd = globals.view_proj * vec4<f32>(r, 0.0);
    if (c0.w <= 1e-5) {
        return miss;
    }
    // A ray coming back toward the eye ends a little in front of it.
    var length = reach;
    if (cd.w < 0.0) {
        length = min(length, (c0.w * 0.95) / -cd.w);
    }
    let s0 = to_picture(c0);
    let d = to_picture(c0 + cd * length) - s0;
    let size = picture_size();
    // Where it leaves the picture's sides, or passes the far end of its depth.
    var t_end = 1.0;
    if (d.x > 0.0) {
        t_end = min(t_end, (size.x - s0.x) / d.x);
    } else if (d.x < 0.0) {
        t_end = min(t_end, -s0.x / d.x);
    }
    if (d.y > 0.0) {
        t_end = min(t_end, (size.y - s0.y) / d.y);
    } else if (d.y < 0.0) {
        t_end = min(t_end, -s0.y / d.y);
    }
    if (d.z > 0.0) {
        t_end = min(t_end, (1.0 - s0.z) / d.z);
    }
    let across = max(abs(d.x), abs(d.y));
    if (across * t_end < 1.0) {
        return miss;
    }
    // A hundredth of a pixel along the ray, to step past a cell's side.
    let nudge = 0.01 / across;
    let up = vec2<f32>(step(vec2<f32>(0.0), d.xy));
    let safe = select(d.xy, vec2<f32>(1e-6), abs(d.xy) < vec2<f32>(1e-6));
    // Leaves its own pixel first.
    let first = (floor(s0.xy) + up - s0.xy) / safe;
    var t = min(first.x, first.y) + nudge;
    var level = 0;
    let top = max(i32(reflect_info.a.w) - 1, 0);
    let steps = u32(reflect_info.a.z);
    let eye = globals.camera_pos.xyz;
    for (var i = 0u; i < steps; i = i + 1u) {
        if (t >= t_end) {
            return miss;
        }
        let p = s0 + d * t;
        let cell_size = exp2(f32(level));
        let cell = floor(p.xy / cell_size);
        let sides = ((cell + up) * cell_size - s0.xy) / safe;
        let t_exit = min(sides.x, sides.y);
        let nearest = nearest_depth(cell, level);
        // Where in this cell the ray reaches the nearest depth (never, going toward the eye).
        var t_meet = t;
        if (p.z < nearest) {
            t_meet = select(1e30, (nearest - s0.z) / d.z, d.z > 0.0);
        }
        if (t_meet >= t_exit) {
            // In front of everything in this cell: across it, and look at larger cells.
            t = t_exit + nudge;
            level = min(level + 1, top);
            continue;
        }
        if (level > 0) {
            t = t_meet;
            level = level - 1;
            continue;
        }
        // The finest level: the ray has gone behind what this pixel shows. It meets it when it
        // lies just behind it; deeper, it passed behind it, and goes on.
        t = t_meet;
        let at = s0 + d * t;
        let uv = at.xy / size;
        if (nearest >= 1.0) {
            return miss;
        }
        let seen = distance(world_at(uv, nearest), eye);
        let ray = distance(world_at(uv, at.z), eye);
        let next = s0 + d * (t + 1.0 / across);
        let per_pixel = abs(distance(world_at(next.xy / size, next.z), eye) - ray);
        let thickness = max(max(seen * THICKNESS, THINNEST), per_pixel * 2.0);
        if (ray - seen < thickness) {
            // A surface turned away from the ray shows its back, which the picture does not hold.
            let met = textureLoad(surface_normal, vec2<i32>(at.xy), 0).xyz;
            if (dot(met, r) > 0.2) {
                return miss;
            }
            return vec4<f32>(uv, distance(world_at(uv, at.z), start), 1.0);
        }
        t = t_exit + nudge;
    }
    return miss;
}

@fragment
fn fs_trace(in: FullOut) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.clip.xy);
    let surface = textureLoad(surface_normal, at, 0);
    let reflected = textureLoad(surface_reflected, at, 0);
    let weight = textureLoad(surface_weight, at, 0).rgb;
    let roughness = surface.w;
    if (reflected.a < 0.5 || roughness >= ROUGHEST || max(weight.r, max(weight.g, weight.b)) <= 0.0) {
        return vec4<f32>(0.0);
    }
    let depth = textureLoad(hiz, at, 0).x;
    if (depth >= 1.0) {
        return vec4<f32>(0.0);
    }
    let eye = globals.camera_pos.xyz;
    let pos = world_at(in.uv, depth);
    let n = normalize(surface.xyz);
    let v = normalize(eye - pos);
    let reach = reflect_info.a.y;
    // Lifted off the surface a little, so the ray does not meet the surface it leaves.
    let start = pos + n * (0.005 + distance(pos, eye) * 0.002);
    // A mirror sends one ray; rougher surfaces more, spread as they spread light.
    var rays = 1u;
    if (roughness >= SMOOTH) {
        rays = clamp(u32(ceil(roughness / ROUGHEST * f32(MOST_RAYS))), 2u, MOST_RAYS);
    }
    let levels = reflect_info.b.z;
    var sum = vec4<f32>(0.0);
    for (var ray = 0u; ray < rays; ray = ray + 1u) {
        var r = reflect(-v, n);
        if (rays > 1u) {
            let h = ggx_half(n, roughness, spread_noise(in.clip.xy, ray));
            let spread = reflect(-v, h);
            if (dot(spread, n) > 0.01) {
                r = spread;
            }
        }
        let hit = trace(start, r, reach);
        if (hit.w <= 0.0) {
            continue;
        }
        // Blurred as wide as the cone of this ray's share of the surface's spread is where it met.
        let cone = roughness * roughness * hit.z / max(distance(pos, eye), 1e-3) * picture_size().y * 0.25 / sqrt(f32(rays));
        let color = textureSampleLevel(scene_color, color_sampler, hit.xy, clamp(log2(max(cone, 1.0)), 0.0, levels - 1.0)).rgb;
        let border = min(min(hit.x, 1.0 - hit.x), min(hit.y, 1.0 - hit.y));
        let sure = smoothstep(0.0, 0.06, border) * (1.0 - smoothstep(0.75, 1.0, hit.z / reach)) * (1.0 - smoothstep(0.6, 0.95, dot(r, v)));
        sum = sum + vec4<f32>(color * sure, sure);
    }
    return sum / f32(rays);
}

@fragment
fn fs_resolve(in: FullOut) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.clip.xy);
    let here = textureLoad(scene_color, at, 0);
    let surface = textureLoad(surface_normal, at, 0);
    let reflected = textureLoad(surface_reflected, at, 0);
    let weight = textureLoad(surface_weight, at, 0).rgb;
    let roughness = surface.w;
    if (reflected.a < 0.5 || roughness >= ROUGHEST || max(weight.r, max(weight.g, weight.b)) <= 0.0) {
        return here;
    }
    var found = textureLoad(traced, at, 0);
    if (roughness >= SMOOTH) {
        // Rough surfaces: what the rays found here and around, on the same surface (facing the same
        // way, at about the same distance), so their few rays a pixel add up to a smooth blur.
        let n = normalize(surface.xyz);
        let eye = globals.camera_pos.xyz;
        let size = vec2<i32>(textureDimensions(traced));
        let depth = distance(world_at(in.uv, textureLoad(hiz, at, 0).x), eye);
        let stride = i32(ceil(roughness / ROUGHEST * 2.0));
        var sum = vec4<f32>(0.0);
        var total = 0.0;
        for (var y = -1; y <= 1; y = y + 1) {
            for (var x = -1; x <= 1; x = x + 1) {
                let p = clamp(at + vec2<i32>(x, y) * stride, vec2<i32>(0), size - vec2<i32>(1));
                let other = textureLoad(surface_normal, p, 0);
                let uv = (vec2<f32>(p) + vec2<f32>(0.5)) / vec2<f32>(size);
                let apart = abs(distance(world_at(uv, textureLoad(hiz, p, 0).x), eye) - depth) / max(depth, 1e-3);
                let w = pow(max(dot(normalize(other.xyz + vec3<f32>(1e-6)), n), 0.0), 8.0) * (1.0 - smoothstep(0.01, 0.05, apart)) * select(0.0, 1.0, other.w < ROUGHEST);
                sum = sum + textureLoad(traced, p, 0) * w;
                total = total + w;
            }
        }
        if (total > 0.0) {
            found = sum / total;
        }
    }
    let fade = 1.0 - smoothstep(ROUGHEST * 0.5, ROUGHEST, roughness);
    let amount = reflect_info.a.x * fade;
    return vec4<f32>(max(here.rgb + (found.rgb * weight - reflected.rgb * found.a) * amount, vec3<f32>(0.0)), here.a);
}

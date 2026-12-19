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
// there where it passes through the pixel's small flat piece of surface (its point and normal), or
// failing that when it lies just behind it (within a thickness that grows with the distance from
// the eye), the piece facing it and the ray gone behind it only in the last pixel or two; a ray
// found deeper inside went in through a side the picture does not hold, and misses. The pyramid's first level holds the nearest depth anywhere on each pixel, so a ray is
// never carried past a pixel of a steeply slanting surface it passes through.
// Rougher surfaces send several rays, spread as their roughness spreads light (GGX), and read the
// colour they meet from blurred copies of the picture, the blurrier the wider the cone.
//
// `fs_resolve` puts what the rays met in place of the reflection the shape was drawn with (a
// Reflection Volume's, Scene Reflections' or the sky's), as much as the rays were sure of it; rough
// surfaces average it with their neighbours' of the same surface, and at a shape's outline each
// shape's part of the pixel changes by its share. Rays that leave the picture, pass behind
// everything or go into a shape through a side it does not show keep the shape's own reflection,
// fading into it smoothly.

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
// The nearest depth of each cell, a level for each size of cell (level 0 a pixel, see
// pyramid.wgsl's fs_depth).
@group(1) @binding(4) var hiz: texture_2d<f32>;
@group(1) @binding(5) var color_sampler: sampler;
@group(1) @binding(6) var<uniform> reflect_info: Reflect;
// What `fs_trace` found: rgb the colour the rays met times how sure each was, a how sure they were.
// (The trace pass binds another picture here, which it does not read.)
@group(1) @binding(7) var traced: texture_2d<f32>;
// The picture's depth itself, a pixel at a time (the pyramid's first level holds the nearest depth
// anywhere on each pixel instead).
@group(1) @binding(8) var scene_depth: texture_2d<f32>;

// Rougher shapes than this reflect nothing on the screen; they fade out on the way to it.
const ROUGHEST: f32 = 0.6;
// Smoother than this, one ray straight along the mirror direction.
const SMOOTH: f32 = 0.08;
// Most rays a pixel sends.
const MOST_RAYS: u32 = 4u;
// How deep the shapes the picture shows are taken to be: this share of their distance from the
// eye, and at least this much (world units). A ray found deeper behind what a pixel shows passed
// behind it.
const THICKNESS: f32 = 0.04;
const THINNEST: f32 = 0.04;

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

// Where a ray from `start` (world) along `r` meets what the picture shows: xy the middle of the
// pixel it met (0 to 1), z how far along the ray (world units), w how sure it is (0 when it met
// nothing). A ray met near where it would have left the picture, or near the end of its steps, is
// less sure, so the reflection fades into the shape's own where neighbouring rays leave the
// picture or give up, rather than stopping at a hard line.
fn sure_of(travelled: f32, spent: f32) -> f32 {
    return (1.0 - smoothstep(0.7, 1.0, travelled)) * (1.0 - smoothstep(0.75, 1.0, spent));
}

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
        // The finest level. What the pixel shows is taken as a small flat piece of surface, through
        // its point and across its normal: the ray meets it where it goes from the piece's front
        // to its back while crossing the pixel. This holds however steeply the surface leans away
        // from the eye, where one depth for the whole pixel would let the ray slip through.
        let shown = textureLoad(scene_depth, vec2<i32>(cell), 0).x;
        if (shown >= 1.0) {
            // The sky: nothing here to meet.
            t = t_exit + nudge;
            continue;
        }
        let t_out = min(t_exit, t_end);
        let enter = s0 + d * t;
        let leave = s0 + d * t_out;
        let facing = textureLoad(surface_normal, vec2<i32>(cell), 0).xyz;
        if (dot(facing, facing) > 1e-6) {
            let piece = world_at((cell + vec2<f32>(0.5)) / size, shown);
            let normal = normalize(facing);
            let before = dot(normal, world_at(enter.xy / size, enter.z) - piece);
            let after = dot(normal, world_at(leave.xy / size, leave.z) - piece);
            if (before >= 0.0 && after < 0.0) {
                // Where exactly the ray meets the piece's plane, so neighbouring rays meet
                // neighbouring points and a reflected edge stays as smooth as it is drawn.
                var along = distance(world_at((s0.xy + d.xy * mix(t, t_out, before / (before - after))) / size, mix(enter.z, leave.z, before / (before - after))), start);
                let slant = dot(r, normal);
                if (slant < -1e-4) {
                    along = dot(piece - start, normal) / slant;
                }
                let clip = globals.view_proj * vec4<f32>(start + r * along, 1.0);
                let met = clip.xy / max(clip.w, 1e-6);
                let uv = clamp(vec2<f32>(met.x * 0.5 + 0.5, 0.5 - met.y * 0.5), (cell - vec2<f32>(0.5)) / size, (cell + vec2<f32>(1.5)) / size);
                return vec4<f32>(uv, along, sure_of(t / t_end, f32(i) / f32(steps)));
            }
        }
        // Else it meets it when it lies just behind it; deeper, it passed behind it, and goes on.
        if (enter.z < shown) {
            if (d.z <= 0.0 || (shown - s0.z) / d.z >= t_out) {
                t = t_exit + nudge;
                continue;
            }
            t = (shown - s0.z) / d.z;
        }
        let at = s0 + d * t;
        let uv = at.xy / size;
        let seen = distance(world_at(uv, shown), eye);
        let ray = distance(world_at(uv, at.z), eye);
        let next = s0 + d * (t + 1.0 / across);
        let per_pixel = abs(distance(world_at(next.xy / size, next.z), eye) - ray);
        let thickness = max(max(seen * THICKNESS, THINNEST), per_pixel * 2.0);
        if (ray - seen < thickness) {
            // Taken to be inside the shape the pixel shows. It met a side of it the picture shows
            // only if it went in through a surface the picture shows: the one it shows a pixel or
            // so back along its way (a side seen nearly edge on, which it slipped past), or the
            // front the pixel shows, facing it, where the picture holds the point the ray went
            // through it. A ray that went in elsewhere went in through a side the picture does not
            // hold (its back, or a side turned away from the eye), so what it meets is not in the
            // picture: it misses, and the shape keeps its own reflection.
            let met = textureLoad(surface_normal, vec2<i32>(at.xy), 0).xyz;
            if (dot(met, met) <= 1e-6) {
                return miss;
            }
            let normal = normalize(met);
            let facing = -dot(normal, r);
            let here = world_at(uv, at.z);
            let piece = world_at((floor(at.xy) + vec2<f32>(0.5)) / size, shown);
            let behind = -dot(normal, here - piece);
            // Just behind a front facing it (by about the depth's precision), it went through it.
            let at_front = facing > 0.0 && behind <= seen * 0.002;
            let through_front = at_front || (facing > 1e-3 && shows_front(here - r * min(max(behind, 0.0) / facing, distance(here, start)), normal, piece, seen));
            let through = through_front || went_through(s0 + d * max(t - 0.5 / across, 0.0), here) || went_through(s0 + d * max(t - 1.5 / across, 0.0), here);
            if (!through) {
                return miss;
            }
            // The deeper behind the surface it was found, the less sure it met it rather than
            // passed behind it, so such hits fade into the shape's own reflection instead of ending
            // at a hard line.
            let depth_share = 1.0 - smoothstep(0.4, 1.0, (ray - seen) / thickness);
            return vec4<f32>(uv, distance(here, start), sure_of(t / t_end, f32(i) / f32(steps)) * depth_share);
        }
        t = t_exit + nudge;
    }
    return miss;
}

// Whether the picture shows `entry` (in the world) on the surface through `piece` across `normal`:
// the pixel `entry` falls on, or one beside it (the depth is taken at each pixel's middle, so a
// point near a shape's outline may fall just outside it), holds a surface facing the same way in
// the same plane (to a little of `seen`, how far the eye is from it).
fn shows_front(entry: vec3<f32>, normal: vec3<f32>, piece: vec3<f32>, seen: f32) -> bool {
    let clip = globals.view_proj * vec4<f32>(entry, 1.0);
    if (clip.w <= 1e-5) {
        return false;
    }
    let size = picture_size();
    let at = floor(to_picture(clip).xy);
    let around = array<vec2<f32>, 5>(vec2<f32>(0.0), vec2<f32>(1.0, 0.0), vec2<f32>(-1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0));
    for (var k = 0; k < 5; k = k + 1) {
        let cell = clamp(at + around[k], vec2<f32>(0.0), size - vec2<f32>(1.0));
        let shown = textureLoad(scene_depth, vec2<i32>(cell), 0).x;
        let facing = textureLoad(surface_normal, vec2<i32>(cell), 0).xyz;
        if (shown < 1.0 && dot(facing, facing) > 1e-6 && dot(normalize(facing), normal) >= 0.95
            && abs(dot(normal, world_at((cell + vec2<f32>(0.5)) / size, shown) - piece)) <= seen * 0.01) {
            return true;
        }
    }
    return false;
}

// Whether a ray went through the surface the picture shows at `back` (a point of the ray in the
// picture's pixels and depth) on its way from there to `here` (in the world): in front of that
// surface's plane there, behind it here.
fn went_through(back: vec3<f32>, here: vec3<f32>) -> bool {
    let size = picture_size();
    let cell = clamp(floor(back.xy), vec2<f32>(0.0), size - vec2<f32>(1.0));
    let shown = textureLoad(scene_depth, vec2<i32>(cell), 0).x;
    let facing = textureLoad(surface_normal, vec2<i32>(cell), 0).xyz;
    if (shown >= 1.0 || dot(facing, facing) <= 1e-6) {
        return false;
    }
    let normal = normalize(facing);
    let piece = world_at((cell + vec2<f32>(0.5)) / size, shown);
    return dot(normal, world_at(back.xy / size, back.z) - piece) >= 0.0 && dot(normal, here - piece) < 0.0;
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
    let depth = textureLoad(scene_depth, at, 0).x;
    if (depth >= 1.0) {
        return vec4<f32>(0.0);
    }
    let eye = globals.camera_pos.xyz;
    let pos = world_at(in.uv, depth);
    let n = normalize(surface.xyz);
    let v = normalize(eye - pos);
    // Lifted off the surface a little, so the ray does not meet the surface it leaves.
    let start = pos + n * (0.005 + distance(pos, eye) * 0.002);
    // A mirror sends one ray; rougher surfaces more, spread as they spread light.
    var rays = 1u;
    if (roughness >= SMOOTH) {
        rays = clamp(u32(ceil(roughness / ROUGHEST * f32(MOST_RAYS))), 2u, MOST_RAYS);
    }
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
        sum = sum + ray_meets(start, r, roughness * roughness / sqrt(f32(rays)), reflected.a - 1.0);
    }
    return sum / f32(rays);
}

// What a ray from `start` along `r` meets: rgb its colour times
// how sure it is, a how sure. `met` is how far along it the shape's own pictures (Object
// Reflections) found something: what the ray finds well beyond that lies behind something the
// picture does not show (beside or behind the camera), and fades into the shape's own reflection. Its colour is blurred as wide as its cone (`cone` wide a unit along
// it; 0 for a mirror's ray) is where it met. A ray coming back toward the eye is as sure as any
// other: `trace` takes only what it crossed into from the front of a surface the picture shows, so
// a mirror shows a shape beside it whole rather than faded into its own reflection.
fn ray_meets(start: vec3<f32>, r: vec3<f32>, cone: f32, met: f32) -> vec4<f32> {
    let reach = reflect_info.a.y;
    let hit = trace(start, r, reach);
    if (hit.w <= 0.0) {
        return vec4<f32>(0.0);
    }
    let pixels = cone * hit.z / max(distance(start, globals.camera_pos.xyz), 1e-3) * picture_size().y * 0.25;
    var color = textureSampleLevel(scene_color, color_sampler, hit.xy, clamp(log2(max(pixels, 1.0)), 0.0, reflect_info.b.z - 1.0)).rgb;
    if (pixels <= 1.0) {
        color = inside_outline(hit.xy, color);
    }
    let border = min(min(hit.x, 1.0 - hit.x), min(hit.y, 1.0 - hit.y));
    let blocked = smoothstep(met * 1.1 + 0.05, met * 1.4 + 0.2, hit.z);
    let sure = hit.w * smoothstep(0.0, 0.06, border) * (1.0 - smoothstep(0.75, 1.0, hit.z / reach)) * (1.0 - blocked);
    return vec4<f32>(color * sure, sure);
}

// The colour a sharp ray takes where it met the point `uv` of the picture, `seen` as read there. At
// a shape's outline the picture's pixel is part shape, part what lies beside it (its several
// samples a pixel), and a mirror would show that blend as a pale or dark line along the shape's
// reflected edge; there the pixel's neighbours on the same surface, on the side away from the
// other one, give the shape's own colour.
fn inside_outline(uv: vec2<f32>, seen: vec3<f32>) -> vec3<f32> {
    let size = picture_size();
    let at = clamp(vec2<i32>(floor(uv * size)), vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
    let depth = textureLoad(scene_depth, at, 0).x;
    let facing = textureLoad(surface_normal, at, 0).xyz;
    if (depth >= 1.0 || dot(facing, facing) <= 1e-6) {
        return seen;
    }
    let n = normalize(facing);
    let point = world_at((vec2<f32>(at) + vec2<f32>(0.5)) / size, depth);
    let far = distance(point, globals.camera_pos.xyz);
    let around = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    var sum = vec3<f32>(0.0);
    var count = 0.0;
    for (var k = 0; k < 4; k = k + 1) {
        let out = at + around[k];
        let inward = at - around[k];
        if (any(out < vec2<i32>(0)) || any(out >= vec2<i32>(size)) || any(inward < vec2<i32>(0)) || any(inward >= vec2<i32>(size))) {
            continue;
        }
        if (!same_surface(out, n, point, far, size) && same_surface(inward, n, point, far, size)) {
            sum = sum + textureLoad(scene_color, inward, 0).rgb;
            count = count + 1.0;
        }
    }
    return select(seen, sum / max(count, 1.0), count > 0.0);
}

// Whether the pixel `p` shows the surface through `point` across `n` (`far` from the eye): facing
// about the same way, in about the same plane.
fn same_surface(p: vec2<i32>, n: vec3<f32>, point: vec3<f32>, far: f32, size: vec2<f32>) -> bool {
    let depth = textureLoad(scene_depth, p, 0).x;
    let facing = textureLoad(surface_normal, p, 0).xyz;
    if (depth >= 1.0 || dot(facing, facing) <= 1e-6) {
        return false;
    }
    let off_plane = abs(dot(n, world_at((vec2<f32>(p) + vec2<f32>(0.5)) / size, depth) - point));
    return dot(normalize(facing), n) > 0.9 && off_plane < far * 0.01;
}

// Where a mirror's rays meet the edge of something (what neighbouring pixels' rays found differs
// sharply), one ray a pixel draws that edge in steps; there eight rays from across the pixel, each
// from where its part of the pixel shows the surface's plane, give it smooth edges, as a
// picture's several samples a pixel do.
fn reflection_edge(at: vec2<i32>, found: vec4<f32>) -> bool {
    let size = vec2<i32>(textureDimensions(traced));
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    let here = dot(found.rgb, luma);
    let around = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    for (var k = 0; k < 4; k = k + 1) {
        let p = clamp(at + around[k], vec2<i32>(0), size - vec2<i32>(1));
        let other = textureLoad(traced, p, 0);
        let there = dot(other.rgb, luma);
        if (abs(there - here) > 0.02 + 0.1 * max(there, here) || abs(other.a - found.a) > 0.2) {
            return true;
        }
    }
    return false;
}

fn across_pixel(at: vec2<i32>, pos: vec3<f32>, n: vec3<f32>, met: f32) -> vec4<f32> {
    let eye = globals.camera_pos.xyz;
    let size = picture_size();
    // Spread so that no two share a row or a column (sixteenths of a pixel from its middle).
    let offsets = array<vec2<f32>, 8>(
        vec2<f32>(1.0, -3.0), vec2<f32>(-1.0, 3.0), vec2<f32>(5.0, 1.0), vec2<f32>(-3.0, -5.0),
        vec2<f32>(-5.0, 5.0), vec2<f32>(-7.0, -1.0), vec2<f32>(3.0, 7.0), vec2<f32>(7.0, -7.0),
    );
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k = k + 1) {
        let uv = (vec2<f32>(at) + vec2<f32>(0.5) + offsets[k] / 16.0) / size;
        let toward = normalize(world_at(uv, 0.5) - eye);
        let facing = dot(toward, n);
        var point = pos;
        if (abs(facing) > 1e-4) {
            point = eye + toward * (dot(pos - eye, n) / facing);
        }
        let start = point + n * (0.005 + distance(point, eye) * 0.002);
        sum = sum + ray_meets(start, reflect(toward, n), 0.0, met);
    }
    return sum * 0.125;
}

// Whether the pixel at `p` has a surface screen reflections show in: its own drawn reflection
// marked replaceable, smooth enough, and reflecting at all.
fn reflects(p: vec2<i32>) -> bool {
    let reflected = textureLoad(surface_reflected, p, 0);
    let weight = textureLoad(surface_weight, p, 0).rgb;
    return reflected.a >= 0.5 && textureLoad(surface_normal, p, 0).w < ROUGHEST && max(weight.r, max(weight.g, weight.b)) > 0.0;
}

// What screen reflections change at the pixel at `p` (whose surface `reflects`), for what the rays
// found there: the surface's own reflection out, theirs in, as much as they were sure of it.
fn change_at(p: vec2<i32>, found: vec4<f32>) -> vec3<f32> {
    let roughness = textureLoad(surface_normal, p, 0).w;
    let reflected = textureLoad(surface_reflected, p, 0).rgb;
    let weight = textureLoad(surface_weight, p, 0).rgb;
    let amount = reflect_info.a.x * (1.0 - smoothstep(ROUGHEST * 0.5, ROUGHEST, roughness));
    return (found.rgb * weight - reflected * found.a) * amount;
}

@fragment
fn fs_resolve(in: FullOut) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.clip.xy);
    let here = textureLoad(scene_color, at, 0);
    let surface = textureLoad(surface_normal, at, 0);
    let edge = outline(at, here.rgb, surface.xyz, in.uv);
    var out = here.rgb;
    if (reflects(at)) {
        var found = textureLoad(traced, at, 0);
        let roughness = surface.w;
        if (roughness >= SMOOTH) {
            // Rough surfaces: what the rays found here and around, on the same surface (facing the
            // same way, at about the same distance), so their few rays a pixel add up to a smooth
            // blur.
            let n = normalize(surface.xyz);
            let eye = globals.camera_pos.xyz;
            let size = vec2<i32>(textureDimensions(traced));
            let depth = distance(world_at(in.uv, textureLoad(scene_depth, at, 0).x), eye);
            let stride = i32(ceil(roughness / ROUGHEST * 2.0));
            var sum = vec4<f32>(0.0);
            var total = 0.0;
            for (var y = -1; y <= 1; y = y + 1) {
                for (var x = -1; x <= 1; x = x + 1) {
                    let p = clamp(at + vec2<i32>(x, y) * stride, vec2<i32>(0), size - vec2<i32>(1));
                    let other = textureLoad(surface_normal, p, 0);
                    let uv = (vec2<f32>(p) + vec2<f32>(0.5)) / vec2<f32>(size);
                    let apart = abs(distance(world_at(uv, textureLoad(scene_depth, p, 0).x), eye) - depth) / max(depth, 1e-3);
                    let w = pow(max(dot(normalize(other.xyz + vec3<f32>(1e-6)), n), 0.0), 8.0) * (1.0 - smoothstep(0.01, 0.05, apart)) * select(0.0, 1.0, other.w < ROUGHEST);
                    sum = sum + textureLoad(traced, p, 0) * w;
                    total = total + w;
                }
            }
            if (total > 0.0) {
                found = sum / total;
            }
        } else if (reflection_edge(at, found)) {
            let depth = textureLoad(scene_depth, at, 0).x;
            found = across_pixel(at, world_at(in.uv, depth), normalize(surface.xyz), textureLoad(surface_reflected, at, 0).a - 1.0);
        }
        out = out + change_at(at, found) * edge.share;
    }
    // At an outline, the rest of the pixel is the neighbouring shape's, whose reflection changes too.
    if (edge.share < 1.0 && any(edge.other != at) && reflects(edge.other)) {
        out = out + change_at(edge.other, textureLoad(traced, edge.other, 0)) * (1.0 - edge.share);
    }
    return vec4<f32>(max(out, vec3<f32>(0.0)), here.a);
}

// A pixel at a shape's outline: how much of it the shape the surface buffers hold there covers
// (`share`), and a neighbour on the shape beside it (`other`, the pixel itself where there is none).
struct Outline {
    share: f32,
    other: vec2<i32>,
};

// The picture is drawn with several samples a pixel and the surface buffers with one, so at a
// shape's outline the pixel's colour (`here`) is part shape, part what lies beside it, and each
// part's reflection changes only by its share. The share is taken from the colours of a neighbour
// on the same surface and one on another: of all such pairs, the one whose colours the pixel's
// lies nearest between (so where the colour beside the shape changes too, at a corner, the
// neighbour it is actually blended with), and of those nearly as near, the pair furthest apart
// (so a neighbour that is itself part one and part the other is passed over); the share is how
// far the pixel's colour lies from the other's toward the same one's.
fn outline(at: vec2<i32>, here: vec3<f32>, facing_here: vec3<f32>, uv: vec2<f32>) -> Outline {
    var result = Outline(1.0, at);
    let own = textureLoad(scene_depth, at, 0).x;
    if (own >= 1.0 || dot(facing_here, facing_here) < 1e-6) {
        return result;
    }
    let n = normalize(facing_here);
    let size = vec2<i32>(textureDimensions(scene_depth));
    let eye = globals.camera_pos.xyz;
    let depth = distance(world_at(uv, own), eye);
    let around = array<vec2<i32>, 8>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
        vec2<i32>(1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(-1, 1),
    );
    var colors: array<vec3<f32>, 8>;
    var alike: array<bool, 8>;
    var inside: array<bool, 8>;
    var any_other = false;
    var any_same = false;
    for (var k = 0; k < 8; k = k + 1) {
        let p = at + around[k];
        inside[k] = all(p >= vec2<i32>(0)) && all(p < size);
        if (!inside[k]) {
            continue;
        }
        let shown = textureLoad(scene_depth, p, 0).x;
        let facing = textureLoad(surface_normal, p, 0).xyz;
        let puv = (vec2<f32>(p) + vec2<f32>(0.5)) / vec2<f32>(size);
        let apart = abs(distance(world_at(puv, shown), eye) - depth) / max(depth, 1e-3);
        alike[k] = shown < 1.0 && dot(normalize(facing + vec3<f32>(1e-6)), n) > 0.9 && apart < 0.03;
        colors[k] = textureLoad(scene_color, p, 0).rgb;
        any_same = any_same || alike[k];
        any_other = any_other || !alike[k];
    }
    if (!any_other) {
        return result;
    }
    if (!any_same) {
        result.share = 0.5;
        for (var k = 0; k < 8; k = k + 1) {
            if (inside[k] && !alike[k]) {
                result.other = at + around[k];
                break;
            }
        }
        return result;
    }
    var best = 1e30;
    var best_length = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        if (!inside[i] || !alike[i]) {
            continue;
        }
        for (var j = 0; j < 8; j = j + 1) {
            if (!inside[j] || alike[j]) {
                continue;
            }
            let span = colors[i] - colors[j];
            let length2 = dot(span, span);
            let t = select(1.0, clamp(dot(here - colors[j], span) / length2, 0.0, 1.0), length2 > 1e-6);
            let off = here - (colors[j] + span * t);
            // How far off the pair the pixel's colour lies, for how far apart the pair is.
            let score = dot(off, off) / max(length2, 1e-6);
            if (score < best - 1e-3 || (score < best + 1e-3 && length2 > best_length)) {
                best = min(best, score);
                best_length = length2;
                result.share = t;
                result.other = at + around[j];
            }
        }
    }
    return result;
}

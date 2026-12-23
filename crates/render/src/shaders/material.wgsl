// What material graphs are compiled against, in every shader that draws with them (meshes,
// sprites): what a pixel is made of, what the shader gives the graph, and the pattern helpers
// its nodes call. Each shader puts this at its `@material` mark.

// What a pixel is made of. A material graph replaces `surface`; the default reads the mesh component.
struct Surface {
    base: vec3<f32>,
    metallic: f32,
    roughness: f32,
    emissive: vec3<f32>,
    alpha: f32,
    // World-space shading normal, facing the camera's side.
    normal: vec3<f32>,
    // How much light from all around reaches the point: 1 all of it.
    occlusion: f32,
};

struct SurfaceIn {
    position: vec3<f32>,
    normal: vec3<f32>,
    // Towards the camera.
    view: vec3<f32>,
    color: vec4<f32>,
    params: vec4<f32>,
    time: f32,
    uv: vec2<f32>,
    // The second set of texture coordinates (the first again when the model has none).
    uv2: vec2<f32>,
    // A model's own material: rgb light given off, a how much of the occlusion image applies.
    glow: vec4<f32>,
    // Which slots read the second texture coordinates (bits of x), and more (see InstanceIn).
    look: vec4<f32>,
    // The main light (the first: suns come first): towards it, its colour and strength, and how
    // much of it reaches the point past shadows (1 lit). Filled only when the surface uses lights.
    light_dir: vec3<f32>,
    light_color: vec3<f32>,
    light_shadow: f32,
    // The other lights' diffuse light on the point, summed.
    other_light: vec3<f32>,
    // Every light's diffuse light on the point, the main one's too, each past its shadow, summed.
    all_light: vec3<f32>,
    // What the material's Each Light Output gives for every light reaching the point, summed
    // (`bl_each_light`; none without one).
    each_light: vec3<f32>,
    // The light from all around that a matte surface here facing `normal` gets (over pi), as the
    // engine's own lighting has it: the sky's or the surroundings' image's, a Baked Light Area's,
    // or a light map's. Filled only when the surface uses lights.
    ambient: vec3<f32>,
    // Where the pixel is on the screen, 0 to 1 from the top left.
    screen: vec2<f32>,
    // Where the pixel is in the object's own space (from its origin, before its rotation and scale).
    local: vec3<f32>,
    // The object's origin (from the view's origin, as `position`), its rotation in degrees about X,
    // Y and Z, and its scale.
    object: vec3<f32>,
    rotation: vec3<f32>,
    scale: vec3<f32>,
};

// One light reaching the point, as a material's Each Light Output reads it (its This Light node):
// the shader calls the material's `bl_each_light` with each light in turn and adds up the colours.
struct LightIn {
    // How much the surface faces the light: the cosine between its normal and the direction
    // towards the light, -1 to 1.
    n_dot_l: f32,
    // Its strength from distance and cone, 0 to 1 (1 for a sun).
    falloff: f32,
    // How much of it the shadows let through: 1 lit, 0 in shadow.
    shadow: f32,
    // Its colour times its strength.
    color: vec3<f32>,
    // From the point towards the light.
    direction: vec3<f32>,
    // 1 for the main light, 0 for the others.
    main: f32,
};

// What a material's Lit Surface node gives: the surface lit the engine's own way (without the
// light it gives off), the light it sends back evenly (matte) and the light it mirrors, and the
// light reaching it, as a white matte surface there would show it. The shader that draws a
// surface works it out (`bl_lit_surface`): meshes in the 3D lights; sprites, which take 2D lights
// only, are given their colour unlit.
struct LitSurface {
    color: vec3<f32>,
    diffuse: vec3<f32>,
    specular: vec3<f32>,
    light: vec3<f32>,
};

// The texture coordinates texture slot `slot` of a material reads a model's own map at (an image
// property that takes it from the model, its coordinates left as they are): two bits a slot of
// `look.x` (see bayleaf_render's `Look::model_uvs`) say which set the map reads (the second when
// the high bit is set) and whether the model's texture transform moves it (the low bit). The
// transform's offset and scale are then in `glow` (xy, zw) and its turn in `look.y`. Without a
// model map, its own coordinates: the first set as it is.
fn bl_model_uv(s: SurfaceIn, slot: u32) -> vec2<f32> {
    let state = (u32(s.look.x) >> (slot * 2u)) & 3u;
    let uv = select(s.uv, s.uv2, state >= 2u);
    if ((state & 1u) == 0u) {
        return uv;
    }
    let c = cos(s.look.y);
    let n = sin(s.look.y);
    return mat2x2<f32>(c, n, -n, c) * (uv * s.glow.zw) + s.glow.xy;
}

// Bends normal n by a tangent-space normal map value. The tangent frame comes from how position
// and texture coordinates change across the screen, so models and sprites need no stored tangents
// (the cotangent frame of Schüler 2013, "Normal Mapping Without Precomputed Tangents"). Texture v
// runs down the image, so the map's green (up) is the frame's minus v direction.
fn bl_normal_map(n: vec3<f32>, p: vec3<f32>, uv: vec2<f32>, mapped: vec3<f32>) -> vec3<f32> {
    let frame = bl_tangent_frame(n, p, uv);
    let size = max(dot(frame[0], frame[0]), dot(frame[1], frame[1]));
    if (size < 1e-20) {
        return n;
    }
    let scale = inverseSqrt(size);
    // Screen y runs down in wgpu, which turns this frame over: both directions change sign.
    return normalize(-frame[0] * scale * mapped.x + frame[1] * scale * mapped.y + n * mapped.z);
}

// How texture u and v run along the surface facing n, not yet of any length (see bl_normal_map).
fn bl_tangent_frame(n: vec3<f32>, p: vec3<f32>, uv: vec2<f32>) -> mat2x3<f32> {
    let dp1 = dpdx(p);
    let dp2 = dpdy(p);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    return mat2x3<f32>(dp2perp * duv1.x + dp1perp * duv2.x, dp2perp * duv1.y + dp1perp * duv2.y);
}

// The tangent-space normal `mapped`, read at `uv`, as one read at the first set of texture
// coordinates that bends the surface the same way: so normal maps read at different sets can be
// blended. Flat where the first set does not spread over the surface.
fn bl_normal_to_first(s: SurfaceIn, uv: vec2<f32>, mapped: vec3<f32>) -> vec3<f32> {
    let bent = bl_normal_map(s.normal, s.position, uv, mapped);
    let frame = bl_tangent_frame(s.normal, s.position, s.uv);
    let size = max(dot(frame[0], frame[0]), dot(frame[1], frame[1]));
    if (size < 1e-20) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    let scale = inverseSqrt(size);
    let t = -frame[0] * scale;
    let b = frame[1] * scale;
    // Both lie in the surface, so bent = t x + b y + n z solves in it.
    let area = dot(cross(t, b), s.normal);
    if (abs(area) < 1e-6) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return vec3<f32>(dot(cross(bent, b), s.normal) / area, dot(cross(t, bent), s.normal) / area, dot(bent, s.normal));
}

// Pattern helpers for material graphs: a hash of whole-number lattice points, and value noise made
// by blending the hashes of the eight surrounding lattice points with a smoothstep fade.
//
// The hash works on the points' integers, so every cell that shares a lattice point gets exactly
// the same value for it. A hash of the sine of a float does not: the shader compiler may round
// the two cells' sums differently, and the sine's large multiplier turns that last bit into a
// different value, which shows as seams along the cells' edges.
fn bl_scramble(v: u32) -> u32 {
    var h = v;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return h ^ (h >> 16u);
}

// 0 to 1 for the lattice point holding `p` (its floor), one of several streams by `seed`.
fn bl_hash_seeded(p: vec3<f32>, seed: u32) -> f32 {
    let c = bitcast<vec3<u32>>(vec3<i32>(floor(p)));
    let h = bl_scramble(c.x ^ bl_scramble(c.y ^ bl_scramble(c.z ^ bl_scramble(seed))));
    return f32(h >> 8u) / 16777216.0;
}

fn bl_hash(p: vec3<f32>) -> f32 {
    return bl_hash_seeded(p, 0u);
}

fn bl_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(bl_hash(i), bl_hash(i + vec3<f32>(1.0, 0.0, 0.0)), u.x), mix(bl_hash(i + vec3<f32>(0.0, 1.0, 0.0)), bl_hash(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(bl_hash(i + vec3<f32>(0.0, 0.0, 1.0)), bl_hash(i + vec3<f32>(1.0, 0.0, 1.0)), u.x), mix(bl_hash(i + vec3<f32>(0.0, 1.0, 1.0)), bl_hash(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

fn bl_hash3(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(bl_hash_seeded(p, 1u), bl_hash_seeded(p, 2u), bl_hash_seeded(p, 3u));
}

// Noise in layers (octaves), each `lacunarity` times finer and `roughness` times fainter, added
// and brought back to 0 to 1. style 0 smooth, 1 ridged (sharp crests), 2 billowy.
fn bl_fractal(p: vec3<f32>, detail: f32, roughness: f32, lacunarity: f32, style: i32) -> f32 {
    let layers = i32(clamp(round(detail), 1.0, 8.0));
    var q = p;
    var strength = 1.0;
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        if (i >= layers) {
            break;
        }
        var v = bl_noise(q);
        if (style == 1) {
            v = 1.0 - abs(v * 2.0 - 1.0);
            v = v * v;
        } else if (style == 2) {
            v = abs(v * 2.0 - 1.0);
        }
        sum = sum + v * strength;
        total = total + strength;
        strength = strength * clamp(roughness, 0.0, 1.0);
        // Each layer shifted too, so their grids do not line up.
        q = q * max(lacunarity, 1.0) + vec3<f32>(1.7, 9.2, 3.1);
    }
    return sum / max(total, 1e-6);
}

// Cells round one point in each unit cube, placed at random by `randomness` (0: the cube's centre).
// x: the distance to the nearest point, y: to the second nearest, z: a random value of the
// nearest point's cell.
fn bl_voronoi(p: vec3<f32>, randomness: f32) -> vec3<f32> {
    let cell = floor(p);
    let at = p - cell;
    let spread = clamp(randomness, 0.0, 1.0);
    var nearest = 8.0;
    var second = 8.0;
    var value = 0.0;
    for (var z = -1; z <= 1; z = z + 1) {
        for (var y = -1; y <= 1; y = y + 1) {
            for (var x = -1; x <= 1; x = x + 1) {
                let offset = vec3<f32>(f32(x), f32(y), f32(z));
                let point = offset + mix(vec3<f32>(0.5), bl_hash3(cell + offset), spread);
                let d = distance(at, point);
                if (d < nearest) {
                    second = nearest;
                    nearest = d;
                    value = bl_hash_seeded(cell + offset, 4u);
                } else if (d < second) {
                    second = d;
                }
            }
        }
    }
    return vec3<f32>(nearest, second, value);
}

// Soft stripes 0 to 1: bands along x (rings 0) or rings round the centre (rings 1), bent by
// noise as far as `distortion`.
fn bl_waves(p: vec3<f32>, distortion: f32, rings: i32) -> f32 {
    var along = p.x;
    if (rings == 1) {
        along = length(p);
    }
    along = along + distortion * (bl_fractal(p, 3.0, 0.5, 2.0, 0) * 2.0 - 1.0);
    return sin(along * 6.2831853) * 0.5 + 0.5;
}

// 0 to 1 across `p`: linear along x (0), quadratic (1); spherical (2) and radial (3) round the
// middle of texture coordinates, x and y 0.5.
fn bl_gradient(p: vec3<f32>, style: i32) -> f32 {
    let centred = p - vec3<f32>(0.5, 0.5, 0.0);
    if (style == 1) {
        let t = clamp(p.x, 0.0, 1.0);
        return t * t;
    }
    if (style == 2) {
        return clamp(1.0 - length(centred) * 2.0, 0.0, 1.0);
    }
    if (style == 3) {
        return atan2(centred.y, centred.x) / 6.2831853 + 0.5;
    }
    return clamp(p.x, 0.0, 1.0);
}

fn bl_checker(p: vec3<f32>) -> f32 {
    // A small offset keeps faces that lie exactly on a cell border from flickering.
    let c = floor(p + vec3<f32>(1e-3));
    return f32(i32(c.x + c.y + c.z) & 1);
}

// How far a Value to Color has gone from the stop at `a` (0) to the next one at `b` (1) at value
// `v`: Linear (0) evenly, Constant (1) all at once on reaching `b`, Smooth (2) easing in and out.
// Equal stops make a hard edge.
fn bl_ramp_step(v: f32, a: f32, b: f32, mode: i32) -> f32 {
    if (mode == 1) {
        return step(b, v);
    }
    let t = clamp((v - a) / max(b - a, 1e-6), 0.0, 1.0);
    if (mode == 2) {
        return t * t * (3.0 - 2.0 * t);
    }
    return t;
}

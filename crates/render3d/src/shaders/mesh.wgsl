// Lit shapes and unlit sprites.
// Lighting: Lambert diffuse plus Cook-Torrance specular with the GGX distribution, Smith geometry
// term (Schlick-GGX, k = (r + 1)^2 / 8) and Schlick's Fresnel approximation, as described in
// Walter et al. 2007, "Microfacet Models for Refraction through Rough Surfaces", and
// Karis 2013, "Real Shading in Unreal Engine 4" course notes.

const PI: f32 = 3.14159265;
// The colour of every surface in the lighting-only view.
const LIGHTING_GREY: f32 = 0.7;

// The shadow map and `shadow_tap`, which reads it (shadow_tap.wgsl, or shadow_tap_gl.wgsl on OpenGL).
// @shadow_tap

// Images: a sprite's image in t0, or a material's Image nodes by slot. Unused slots hold a white pixel.
@group(2) @binding(0) var t0: texture_2d<f32>;
@group(2) @binding(1) var t1: texture_2d<f32>;
@group(2) @binding(2) var t2: texture_2d<f32>;
@group(2) @binding(3) var t3: texture_2d<f32>;
@group(2) @binding(4) var material_sampler: sampler;
// A model's emission image (material graphs have four slots).
@group(2) @binding(5) var t4: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // xy: the texture coordinates, zw: the second set (the first again when there is none).
    @location(11) uv: vec4<f32>,
    @location(13) joints: vec4<u32>,
    @location(14) weights: vec4<f32>,
    // Times the item's colour.
    @location(8) color: vec4<f32>,
};

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    // rgb: light given off, a: how much of the occlusion image applies.
    @location(6) glow: vec4<f32>,
    // x: the slots that read the second texture coordinates (bits; bit 5: the second set is the
    // one moved), plus 256 times a Flat Mirror's place plus 1, plus 1024 times its place plus 1
    // among the Object Reflections, y: the texture coordinates' turn, z: alpha (-1 ignored, 0 blended, else the
    // cutoff), w: 1 when only the front shows, plus 2 when mirrored.
    @location(7) look: vec4<f32>,
    @location(9) color: vec4<f32>,
    // x: metallic, y: roughness, z: selected (outlined in its own pass), w: unlit
    @location(10) params: vec4<f32>,
    // The part of the images shown: offset xy, size zw (a flipbook's frame).
    @location(12) uv_rect: vec4<f32>,
    // x: the first of its skin's matrices, y: 1 when skinned, or minus how much the wind sways it
    // (see bl_sway); z, w: the distance from the eye where it starts to fade and where it is gone
    // (w 0: it never fades).
    @location(15) skin: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) uv2: vec2<f32>,
    @location(6) @interpolate(flat) glow: vec4<f32>,
    @location(7) @interpolate(flat) look: vec4<f32>,
    // Where it starts to fade and where it is gone (y 0: it never fades; y below 0: a level of
    // detail fading in or out, x of the way).
    @location(8) @interpolate(flat) fade: vec2<f32>,
    // For material graphs: where the point is in the object's own space, and the object's origin,
    // rotation and scale (see SurfaceIn).
    @location(9) local: vec3<f32>,
    @location(10) @interpolate(flat) object: vec3<f32>,
    @location(11) @interpolate(flat) rotation: vec3<f32>,
    @location(12) @interpolate(flat) scale: vec3<f32>,
};

// What material graphs read of the object (see SurfaceIn).
fn bl_fill_object(out: ptr<function, VertexOut>, model: mat4x4<f32>, local: vec3<f32>) {
    (*out).local = local;
    (*out).object = model[3].xyz;
    (*out).rotation = bl_object_rotation(model);
    (*out).scale = bl_object_scale(model);
}

// For normals: the inverse transpose of the model's 3x3 part, as its cofactor matrix (the same
// up to a positive scale, which the normals' normalising takes away), and the 3x3 part itself
// when it flattens a direction away.
fn bl_normal_matrix(model: mat4x4<f32>) -> mat3x3<f32> {
    let a = model[0].xyz;
    let b = model[1].xyz;
    let c = model[2].xyz;
    let det = dot(a, cross(b, c));
    if (abs(det) < 1e-12) {
        return mat3x3<f32>(a, b, c);
    }
    return mat3x3<f32>(cross(b, c), cross(c, a), cross(a, b)) * sign(det);
}

// Texture coordinates moved: scaled by the rect's size, turned, then offset (a flipbook's frame,
// or a model's texture transform).
fn bl_moved_uv(uv: vec2<f32>, i: InstanceIn) -> vec2<f32> {
    let c = cos(i.look.y);
    let s = sin(i.look.y);
    return mat2x2<f32>(c, s, -s, c) * (uv * i.uv_rect.zw) + i.uv_rect.xy;
}

// Both sets of texture coordinates, the one the item's transform applies to moved.
// A material whose image properties take the model's maps (MODEL_UV) leaves both as they are:
// it moves the maps' coordinates itself (bl_model_uv), and its other images read them unmoved.
fn bl_fill_uvs(out: ptr<function, VertexOut>, v: VertexIn, i: InstanceIn) {
    if (MODEL_UV) {
        (*out).uv = v.uv.xy;
        (*out).uv2 = v.uv.zw;
    } else if (((u32(i.look.x) >> 5u) & 1u) == 1u) {
        (*out).uv = v.uv.xy;
        (*out).uv2 = bl_moved_uv(v.uv.zw, i);
    } else {
        (*out).uv = bl_moved_uv(v.uv.xy, i);
        (*out).uv2 = v.uv.zw;
    }
    (*out).glow = i.glow;
    (*out).look = i.look;
    (*out).fade = i.skin.zw;
}

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let normal_matrix = bl_normal_matrix(model);
    let skin = bl_skin(v.joints, v.weights, i.skin);
    let placed = model * skin * vec4<f32>(v.position, 1.0);
    // Scattered grass and trees sway in the wind.
    let world = vec4<f32>(placed.xyz + bl_sway(model, placed.xyz, i.skin, globals.camera_pos.w), 1.0);
    var out: VertexOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal_matrix * (mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * v.normal);
    out.color = i.color * v.color;
    out.params = i.params;
    bl_fill_uvs(&out, v, i);
    bl_fill_object(&out, model, (skin * vec4<f32>(v.position, 1.0)).xyz);
    return out;
}

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn geometry_schlick_ggx(n_dot_x: f32, k: f32) -> f32 {
    return n_dot_x / (n_dot_x * (1.0 - k) + k);
}

// How much of shadow-casting light `slot` reaches a point: 1 lit, 0 in shadow. Nine taps of the
// shadow map (percentage-closer filtering) soften the edge.
fn shadow_factor(slot: u32, world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let info = globals.shadow_lights[slot];
    let mode = globals.shadow_modes[slot].y;
    let first = i32(info.w);
    var face = 0;
    var bias = info.y;
    var offset_along_normal = info.z;
    if (mode > 1.5) {
        // Sun cascades: the slice of view depth the point lies in; past the last one, no shadow.
        // Each cascade's texel size, and so its bias, comes from its matrix.
        let depth = (globals.view_proj * vec4<f32>(world_pos, 1.0)).w;
        let splits = globals.shadow_splits[slot];
        let count = i32(globals.shadow_modes[slot].x);
        face = select(0, 1, depth >= splits.x) + select(0, 1, depth >= splits.y) + select(0, 1, depth >= splits.z) + select(0, 1, depth >= splits.w);
        if (face >= count) {
            return 1.0;
        }
        let m = globals.shadow_faces[first + face];
        let texel = 2.0 / max(length(m[0].xyz), 1e-6) / f32(textureDimensions(shadow_map).x);
        // How much depth one world unit along the light makes: the length of the matrix's depth row.
        bias = texel * length(vec3<f32>(m[0].z, m[1].z, m[2].z)) * 1.5;
        offset_along_normal = texel * 1.5;
    }
    // Pushing the point out along the normal keeps surfaces from shadowing themselves.
    let pushed = world_pos + n * offset_along_normal;
    // Around a point light, the face the point lies in: the main direction from the light.
    if (mode > 0.5 && mode < 1.5) {
        let d = pushed - globals.lights[u32(info.x)].position.xyz;
        let a = abs(d);
        if (a.x >= a.y && a.x >= a.z) {
            face = select(1, 0, d.x > 0.0);
        } else if (a.y >= a.z) {
            face = select(3, 2, d.y > 0.0);
        } else {
            face = select(5, 4, d.z > 0.0);
        }
    }
    let layer = first + face;
    let p = globals.shadow_faces[layer] * vec4<f32>(pushed, 1.0);
    // Behind a spot light: outside its shadow map.
    if (p.w <= 0.0) {
        return 1.0;
    }
    let ndc = p.xyz / p.w;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0) {
        return 1.0;
    }
    var lit = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * globals.shadow_count.y;
            lit = lit + shadow_tap(uv + offset, layer, ndc.z - bias);
        }
    }
    return lit / 9.0;
}

// Fog in the horizon colour: the further away, the more it hides (exponential with distance).
fn fogged(color: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return mix(color, globals.fog.rgb, fog_hidden(world_pos));
}

// How much of a point the scene's fog hides: 0 none, 1 all.
fn fog_hidden(world_pos: vec3<f32>) -> f32 {
    if (globals.fog.w <= 0.0) {
        return 0.0;
    }
    return 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, world_pos));
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

// @material

// How one light reaches a point: the direction towards it, and its strength there from distance,
// cone and shadow (0 to 1, times the light's radiance); and apart, from distance and cone alone
// (`reach`) and from shadow alone (`shadow`), for a material's Each Light Output.
struct LightReach {
    dir: vec3<f32>,
    falloff: f32,
    reach: f32,
    shadow: f32,
};

fn light_reach(index: u32, world_pos: vec3<f32>, geometric: vec3<f32>) -> LightReach {
    return reach_of(globals.lights[index], i32(index), world_pos, geometric);
}

// How `light` reaches a point; `index` is its place in `globals.lights` (its shadow), or -1 for a
// light of the clusters, which casts none.
fn reach_of(light: Light, index: i32, world_pos: vec3<f32>, geometric: vec3<f32>) -> LightReach {
    var l = normalize(-light.direction.xyz);
    var falloff = 1.0;
    if (light.direction.w > 0.5) {
        // Point and spot lights: inverse-square falloff, windowed to reach 0 at the range
        // (the window from Karis 2013).
        let to_light = light.position.xyz - world_pos;
        let d = length(to_light);
        l = to_light / max(d, 1e-4);
        let ratio = d / max(light.position.w, 1e-4);
        let window = clamp(1.0 - ratio * ratio * ratio * ratio, 0.0, 1.0);
        falloff = window * window / (d * d + 1.0);
        if (light.direction.w > 1.5) {
            let along = dot(-l, normalize(light.direction.xyz));
            falloff = falloff * smoothstep(light.radiance.w, max(light.extra.x, light.radiance.w + 1e-4), along);
        }
    }
    var shadow = 1.0;
    for (var slot = 0u; slot < u32(globals.shadow_count.x); slot = slot + 1u) {
        if (index >= 0 && f32(index) == globals.shadow_lights[slot].x) {
            shadow = shadow * shadow_factor(slot, world_pos, geometric);
        }
    }
    return LightReach(l, falloff * shadow, falloff, shadow);
}

// The light from all around a point: what a matte surface there facing `n` gets (over pi), and how
// much a Baked Light Area counts there (0 outside every one), whose light rough surfaces also
// reflect. The even light of the sky, brighter from above (or an image of the surroundings'); a
// Baked Light Area's in place of it inside one; a still shape's own light map in place of both.
// The unlit view (`unlit`) has an even white light of 1 instead.
struct Around {
    ambient: vec3<f32>,
    baked: f32,
};

fn light_around(world_pos: vec3<f32>, n: vec3<f32>, sides: u32, uv2: vec2<f32>, unlit: bool) -> Around {
    if (unlit) {
        return Around(vec3<f32>(1.0), 0.0);
    }
    var ambient = mix(globals.ambient_ground.rgb, globals.ambient.rgb, n.y * 0.5 + 0.5);
    if (globals.sky_view.x > 0.5) {
        ambient = bl_sky_light(n);
    }
    let baked = bl_baked(world_pos, n);
    if (baked.w > 0.0) {
        ambient = mix(ambient, baked.rgb, baked.w);
    }
    let mapped = bl_light_map(sides, uv2);
    if (mapped.w > 0.0) {
        ambient = mapped.rgb;
    }
    return Around(ambient, baked.w);
}

// A surface lit the engine's own way (physically based: matte light, mirrored light rougher or
// sharper by roughness, metal colouring its reflections): the light from all around and each
// light's, worked out for a point at `world_pos` facing `n` (shadows test `geometric`), seen from
// `v`. `lights` is how many lights take part (the first ones, then `cluster`'s). What shade() draws,
// and what a material's Lit Surface node gives.
struct Standard {
    // All of it but the light given off.
    color: vec3<f32>,
    // What it sends back evenly (matte), from around and from the lights.
    diffuse: vec3<f32>,
    // What it mirrors: the surroundings and the lights' highlights.
    specular: vec3<f32>,
    // The light reaching it, from around (past occlusion) and from the lights (each as much as the
    // surface faces it, past its shadow): what a white matte surface there would show.
    light: vec3<f32>,
    // For ambient occlusion and screen reflections, as Shaded has them.
    darkened: vec3<f32>,
    weight: vec3<f32>,
    screen_weight: vec3<f32>,
    env: vec3<f32>,
    met: f32,
};

fn bl_standard(world_pos: vec3<f32>, n: vec3<f32>, geometric: vec3<f32>, v: vec3<f32>, base: vec3<f32>, metallic: f32, roughness: f32, occlusion_in: f32, sides: u32, uv2: vec2<f32>, look: u32, cluster: u32, lights: u32, unlit_view: bool, lighting_only: bool, spread: RaySpread) -> Standard {
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let n_dot_v = max(dot(n, v), 1e-4);
    let r = roughness + 1.0;
    let k = r * r / 8.0;

    // The light from all around, for the diffuse part.
    let around_light = light_around(world_pos, n, sides, uv2, unlit_view);
    let ambient = around_light.ambient;
    // Reflections: what lies in the mirror direction. A smooth surface sees the sky as drawn; a
    // rough one sees it blurred, which the hemisphere light stands in for. Rough surfaces also
    // brighten less at grazing angles (Fresnel with the roughness taken into account).
    let mirror = reflect(-v, n);
    let blurred = select(mix(globals.ambient_ground.rgb, globals.ambient.rgb, mirror.y * 0.5 + 0.5), vec3<f32>(1.0), unlit_view);
    var sharp = blurred;
    if (globals.sky_horizon.w > 0.5) {
        sharp = bl_sky(mirror);
    }
    var env = mix(sharp, blurred, roughness);
    // An image of the surroundings lights the point from all around, and rougher surfaces reflect
    // its more blurred copies.
    if (globals.sky_view.x > 0.5) {
        env = bl_sky_image(mirror, roughness * globals.sky_view.w);
    }
    // Inside a Baked Light Area, the light baked from all around (the sky past what hides it, and
    // light bounced off shapes) in place of the even light; rough surfaces reflect it too.
    if (around_light.baked > 0.0) {
        env = mix(env, bl_baked(world_pos, mirror).rgb, around_light.baked * roughness);
    }
    // A shiny object with pictures of its own (Object Reflections): what they show along the ray,
    // at its true place. Else inside a Reflection Volume, what it drew around it: the shapes
    // nearby, not only the sky.
    let own = bl_object_reflected(look, world_pos, mirror, roughness, env, spread);
    var met = SKY_DISTANCE;
    if (own.w > 0.0) {
        env = own.rgb;
        met = own.w - 1.0;
    } else {
        let volumes = bl_reflected(world_pos, mirror, roughness);
        if (volumes.w > 0.0) {
            env = volumes.rgb + env * (1.0 - volumes.w);
        }
    }
    // A Flat Mirror's shape: what its mirrored camera saw, in place of all that. Screen reflections
    // leave it alone (its weight for them is none).
    let mirrored = select(vec4<f32>(0.0), bl_mirrored((look >> 8u) & 3u, world_pos, n, roughness), !lighting_only);
    env = mix(env, mirrored.rgb, mirrored.w);
    let grazing = max(vec3<f32>(1.0 - roughness), f0) - f0;
    let ambient_f = f0 + grazing * pow(clamp(1.0 - n_dot_v, 0.0, 1.0), 5.0);
    // Occlusion darkens only the light from all around.
    let occlusion = clamp(occlusion_in, 0.0, 1.0);
    let diffuse_around = ambient * (vec3<f32>(1.0) - ambient_f) * (1.0 - metallic) * base * occlusion;
    let reflected_around = env * ambient_f * occlusion;
    var color = diffuse_around + reflected_around;
    // Apart, for Lit Surface: what it sends back evenly, what it mirrors, and the light reaching it.
    var diffuse_sum = diffuse_around;
    var specular_sum = reflected_around;
    var reaching = ambient * occlusion;
    // What ambient occlusion may darken: the diffuse light from around, and the reflection only as
    // much as the surface is rough, so a mirror's reflection stays sharp and clean.
    let darkened = diffuse_around + reflected_around * (roughness * roughness);
    let weight = select(ambient_f * occlusion, vec3<f32>(0.0), lighting_only);
    // What screen reflections may replace: none of a Flat Mirror's.
    let screen_weight = weight * (1.0 - mirrored.w);
    let count = min(u32(globals.ambient.w), MAX_LIGHTS);
    for (var index = 0u; index < lights; index = index + 1u) {
        // The first lights light every point; then those of the point's cluster.
        var light: Light;
        var reach: LightReach;
        if (index < count) {
            light = globals.lights[index];
            reach = light_reach(index, world_pos, geometric);
        } else {
            light = bl_cluster_light(cluster, index - count);
            reach = reach_of(light, -1, world_pos, geometric);
        }
        let l = reach.dir;
        let falloff = reach.falloff;
        let h = normalize(v + l);
        let n_dot_l = max(dot(n, l), 0.0);
        let n_dot_h = max(dot(n, h), 0.0);
        let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
        let g = geometry_schlick_ggx(n_dot_v, k) * geometry_schlick_ggx(n_dot_l, k);
        let specular = distribution_ggx(n_dot_h, roughness) * g * f / (4.0 * n_dot_v * n_dot_l + 1e-4);
        let diffuse = (vec3<f32>(1.0) - f) * (1.0 - metallic) * base / PI;
        color = color + (diffuse + specular) * light.radiance.rgb * n_dot_l * falloff;
        diffuse_sum = diffuse_sum + diffuse * light.radiance.rgb * n_dot_l * falloff;
        specular_sum = specular_sum + specular * light.radiance.rgb * n_dot_l * falloff;
        reaching = reaching + light.radiance.rgb * n_dot_l * falloff / PI;
    }
    return Standard(color, diffuse_sum, specular_sum, reaching, darkened, weight, screen_weight, env, met);
}

// A material's Lit Surface node: the surface lit as the engine lights it, facing the surface's
// normal (Custom Lighting Output's Normal bends it), in the lights of the point and its cluster.
fn bl_lit_surface(s: SurfaceIn, base: vec3<f32>, metallic: f32, roughness: f32, occlusion: f32) -> LitSurface {
    let mode = globals.view_mode.x;
    let unlit_view = mode > 0.5 && mode < 1.5;
    let cluster = bl_cluster(s.position, s.screen);
    let count = min(u32(globals.ambient.w), MAX_LIGHTS);
    let lights = select(count + bl_cluster_count(cluster), 0u, unlit_view);
    let n = normalize(s.normal);
    // A material may ask for this anywhere, also inside a branch: outlines in reflections stay hard.
    let none = vec3<f32>(0.0);
    let lit = bl_standard(s.position, n, n, s.view, max(base, vec3<f32>(0.0)), clamp(metallic, 0.0, 1.0), clamp(roughness, 0.045, 1.0), occlusion, u32(s.look.w + 0.5), s.uv2, u32(s.look.x), cluster, lights, unlit_view, false, RaySpread(none, none, none, none));
    return LitSurface(lit.color, lit.diffuse, lit.specular, lit.light);
}

// @surface

// A pixel of a shape: its colour, and for screen reflections (see bayleaf_render's ssr.wgsl) what
// of it is reflection: the reflection it shows (rgb, times `weight`), how much of what lies in the
// mirror direction it shows (rgb), its normal and roughness. `weight` is 0 where nothing is
// reflected (unlit, the plain-value views, a material's own lighting). For ambient occlusion
// (bayleaf_render's openness.wgsl), `around` is the share of the colour that it darkens: the
// diffuse light from all around, and the reflection from around as much as the surface is rough.
// `met` is how far along the mirror direction its own pictures (Object Reflections) found
// something, SKY_DISTANCE where they found nothing or it has none: screen reflections trust what
// they find further on less, as something the picture does not show stands in the way.
struct Shaded {
    color: vec4<f32>,
    reflected: vec3<f32>,
    weight: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    around: f32,
    met: f32,
};

fn plain(color: vec4<f32>) -> Shaded {
    return Shaded(color, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0), 1.0, 0.0, SKY_DISTANCE);
}

// The share of `color` that `part` of it is, by brightness, from 0 to 1.
fn share_of(part: vec3<f32>, color: vec3<f32>) -> f32 {
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    return clamp(dot(max(part, vec3<f32>(0.0)), luma) / max(dot(max(color, vec3<f32>(0.0)), luma), 1e-5), 0.0, 1.0);
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade(in, front, true).color;
}

// What screen reflections read of the shapes they reflect on, drawn in a pass of their own.
struct SurfaceOut {
    // xyz: the normal, w: roughness
    @location(0) normal: vec4<f32>,
    // rgb: the reflection the colour holds, a: 1 where a shape is, plus how far along the mirror
    // direction its own pictures found something (Shaded's `met`)
    @location(1) reflected: vec4<f32>,
    // rgb: how much of what lies in the mirror direction it shows, a: the share of the colour
    // that ambient occlusion darkens
    @location(2) weight: vec4<f32>,
};

@fragment
fn fs_surface(in: VertexOut, @builtin(front_facing) front: bool) -> SurfaceOut {
    let s = shade(in, front, false);
    return SurfaceOut(vec4<f32>(s.normal, s.roughness), vec4<f32>(s.reflected, 1.0 + s.met), vec4<f32>(clamp(s.weight, vec3<f32>(0.0), vec3<f32>(1.0)), s.around));
}

// A pixel of a shape; `lit` false leaves the lights out of its colour (all screen reflections need).
fn shade(in: VertexOut, front: bool, lit: bool) -> Shaded {
    var n = normalize(in.normal);
    let sides = u32(in.look.w + 0.5);
    // A mirrored item's front faces wind the other way round.
    let facing = front != ((sides & 2u) != 0u);
    if (!facing) {
        n = -n;
    }
    let v = normalize(globals.camera_pos.xyz - in.world_pos);
    let count = min(u32(globals.ambient.w), MAX_LIGHTS);
    // The lights a stylised material reads, worked out only when it reads them.
    var light_dir = vec3<f32>(0.0, 1.0, 0.0);
    var light_color = vec3<f32>(0.0);
    var light_shadow = 1.0;
    var other_light = vec3<f32>(0.0);
    var all_light = vec3<f32>(0.0);
    var each_light = vec3<f32>(0.0);
    let clip = globals.view_proj * vec4<f32>(in.world_pos, 1.0);
    let screen = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    // The lights past the first that reach this point's cluster.
    let cluster = bl_cluster(in.world_pos, screen);
    let extra = bl_cluster_count(cluster);
    // What the material reads of the pixel; its Each Light Output's function reads it too, before
    // the lights are filled in.
    var input = SurfaceIn(in.world_pos, n, v, in.color, in.params, globals.camera_pos.w, in.uv, in.uv2, in.glow, in.look, light_dir, light_color, light_shadow, other_light, all_light, each_light, vec3<f32>(0.0), screen, in.local, in.object, in.rotation, in.scale);
    // A material's own lighting with a Normal (Custom Lighting Output's): the surface faces the
    // way it bends it before anything reads the normal, so its light nodes and its Normal node,
    // and the light it shades with, follow the bumps. Shadows still test the shape's own normal.
    if (BENT_NORMAL) {
        input.normal = bl_surface_normal(input);
    }
    if (USES_LIGHTS) {
        // The first lights light every point; then those of the point's cluster. Only the first
        // cast shadows.
        for (var index = 0u; index < count + extra; index = index + 1u) {
            var light: Light;
            var reach: LightReach;
            if (index < count) {
                light = globals.lights[index];
                reach = light_reach(index, in.world_pos, n);
            } else {
                light = bl_cluster_light(cluster, index - count);
                reach = reach_of(light, -1, in.world_pos, n);
            }
            let n_dot_l = dot(input.normal, reach.dir);
            let given = light.radiance.rgb * max(n_dot_l, 0.0) * reach.falloff;
            all_light = all_light + given;
            let main = index == 0u && count > 0u;
            if (main) {
                light_dir = reach.dir;
                light_color = light.radiance.rgb;
                light_shadow = reach.falloff;
            } else {
                other_light = other_light + given;
            }
            if (EACH_LIGHT) {
                each_light = each_light + bl_each_light(input, LightIn(n_dot_l, reach.reach, reach.shadow, light.radiance.rgb, reach.dir, select(0.0, 1.0, main)));
            }
        }
        input.light_dir = light_dir;
        input.light_color = light_color;
        input.light_shadow = light_shadow;
        input.other_light = other_light;
        input.all_light = all_light;
        input.each_light = each_light;
        // The light from all around, as the engine's own lighting takes it (Ambient Light).
        let unlit = globals.view_mode.x > 0.5 && globals.view_mode.x < 1.5;
        input.ambient = light_around(in.world_pos, input.normal, sides, in.uv2, unlit).ambient;
    }
    // The surface is worked out before any branch that returns, so its images can pick their
    // smaller copies from how fast the texture coordinates change across the screen.
    let s = surface(input);
    // For ambient occlusion, a material's own lighting that reads Ambient Light is worked out again
    // without it, in the pass screen effects read: occlusion darkens what that takes away, as the
    // engine's own lighting has it darken its light from all around.
    var without_ambient = vec3<f32>(0.0);
    if (CUSTOM_LIGHTING && READS_AMBIENT && !lit) {
        var dark = input;
        dark.ambient = vec3<f32>(0.0);
        without_ambient = max(surface(dark).emissive, vec3<f32>(0.0));
    }
    // How the ray this pixel mirrors changes to the next pixels', for the edges of what it shows.
    let spread = bl_ray_spread(in.world_pos, reflect(-v, normalize(s.normal)));
    // A one-sided model's back faces are left out (after the surface, whose images need every
    // pixel of a quad).
    if ((sides & 1u) != 0u && !facing) {
        discard;
    }
    // Far things fade out by leaving out more of their pixels the further they are (dithered), so
    // they stay opaque and need no sorting.
    if (in.fade.y > 0.0) {
        let gone = smoothstep(in.fade.x, in.fade.y, distance(globals.camera_pos.xyz, in.world_pos));
        if (gone >= 1.0 || bl_hash(vec3<f32>(floor(in.clip.xy), 7.0)) < gone) {
            discard;
        }
    } else if (in.fade.y < 0.0) {
        // A level of detail fading in (y -2) keeps the pixels the fuller level fading out (y -1)
        // leaves out, x of the way through the switch.
        let coming = in.fade.y < -1.5;
        if ((bl_hash(vec3<f32>(floor(in.clip.xy), 7.0)) < in.fade.x) != coming) {
            discard;
        }
    }
    // A model's alpha mode: ignored (-1), or a cutoff below which the pixel is left out.
    var alpha = clamp(s.alpha, 0.0, 1.0);
    if (in.look.z < 0.0) {
        alpha = 1.0;
    } else if (in.look.z > 0.0) {
        if (alpha < in.look.z) {
            discard;
        }
        alpha = 1.0;
    }
    // The editor's drawing modes (globals.view_mode.x): 1 unlit, 4 normals, 5 lighting only.
    let mode = globals.view_mode.x;
    let lighting_only = mode > 4.5;
    // Unlit: the material worked out in full (metal, smoothness, reflections of the sky, glow),
    // but under an even white light of 1 from all around, in place of the scene's lights, their
    // shadows, baked light and fog.
    let unlit_view = mode > 0.5 && mode < 1.5;
    if (mode > 3.5 && !lighting_only) {
        // Which way the surface faces, as a colour, stored so the picture shows it as it is.
        return plain(vec4<f32>(pow(normalize(s.normal) * 0.5 + vec3<f32>(0.5), vec3<f32>(2.2)), alpha));
    }
    if (CUSTOM_LIGHTING && !lighting_only) {
        // The material's own lighting: its colour as it is, fogged (not in the unlit view).
        let own = max(s.emissive, vec3<f32>(0.0));
        if (mode > 0.5) {
            return plain(vec4<f32>(own, alpha));
        }
        var shaded = plain(vec4<f32>(fogged(own, in.world_pos), alpha));
        if (READS_AMBIENT) {
            // Fog hides as much of the Ambient Light's share as of the rest.
            let given = max(own - without_ambient, vec3<f32>(0.0)) * (1.0 - fog_hidden(in.world_pos));
            shaded.around = share_of(given, shaded.color.rgb);
        }
        return shaded;
    }
    if (in.params.w > 0.5 && !lighting_only) {
        // Sprites and unlit models: their colour times their image, without light.
        if (unlit_view) {
            return plain(vec4<f32>(max(s.base, vec3<f32>(0.0)), alpha));
        }
        return plain(vec4<f32>(fogged(s.base, in.world_pos), alpha));
    }

    // Shadows test the geometric normal; light uses the shading normal.
    let geometric = n;
    n = normalize(s.normal);
    // Lighting only: every surface the same plain light grey, neither metal nor glowing.
    let base = select(max(s.base, vec3<f32>(0.0)), vec3<f32>(LIGHTING_GREY), lighting_only);
    let metallic = select(clamp(s.metallic, 0.0, 1.0), 0.0, lighting_only);
    let roughness = clamp(s.roughness, 0.045, 1.0);
    let lights = select(count + extra, 0u, unlit_view || !lit);
    let lit_by = bl_standard(in.world_pos, n, geometric, v, base, metallic, roughness, s.occlusion, sides, in.uv2, u32(in.look.x), cluster, lights, unlit_view, lighting_only, spread);
    var color = lit_by.color;
    let darkened = lit_by.darkened;
    let weight = lit_by.weight;
    let screen_weight = lit_by.screen_weight;
    let env = lit_by.env;
    let met = lit_by.met;

    if (lighting_only) {
        return Shaded(vec4<f32>(color, alpha), vec3<f32>(0.0), weight, n, roughness, share_of(darkened, color), met);
    }
    if (unlit_view) {
        let shown = color + max(s.emissive, vec3<f32>(0.0));
        return Shaded(vec4<f32>(shown, alpha), env * screen_weight, screen_weight, n, roughness, share_of(darkened, shown), met);
    }
    // Fog hides as much of the darkened part as of the rest.
    color = fogged(color + max(s.emissive, vec3<f32>(0.0)), in.world_pos);
    let darkened_seen = darkened * (1.0 - fog_hidden(in.world_pos));
    return Shaded(vec4<f32>(color, alpha), env * screen_weight, screen_weight, n, roughness, share_of(darkened_seen, color), met);
}

// Outlines (a material's outline option): the back faces, grown along their normals by the
// outline's width, in its colour; the shape drawn over them leaves a rim around it.
@vertex
fn vs_outline(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let normal_matrix = bl_normal_matrix(model);
    let skin = bl_skin(v.joints, v.weights, i.skin);
    var world = model * skin * vec4<f32>(v.position, 1.0);
    let normal = normalize(normal_matrix * (mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * v.normal));
    world = vec4<f32>(world.xyz + normal * OUTLINE.w, 1.0);
    var out: VertexOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal;
    out.color = i.color * v.color;
    out.params = i.params;
    bl_fill_uvs(&out, v, i);
    bl_fill_object(&out, model, (skin * vec4<f32>(v.position, 1.0)).xyz);
    return out;
}

@fragment
fn fs_outline(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(fogged(OUTLINE.rgb, in.world_pos), 1.0);
}

// A banded outline's mask (Outline Around: Visible Part or Whole Shape): the outline's colour, as
// fog leaves it, and its width on screen as a share of the picture's half height (the world width
// seen across at this point's distance), which outline_band.wgsl turns into pixels.
@fragment
fn fs_outline_mask(in: VertexOut) -> @location(0) vec4<f32> {
    // The view's up, in the world (clip space's y back through the view and projection).
    let up = normalize((globals.inv_view_proj * vec4<f32>(0.0, 1.0, 0.0, 0.0)).xyz);
    let here = globals.view_proj * vec4<f32>(in.world_pos, 1.0);
    let above = globals.view_proj * vec4<f32>(in.world_pos + up * OUTLINE.w, 1.0);
    let width = abs(above.y / max(above.w, 1e-6) - here.y / max(here.w, 1e-6));
    // A covered pixel always reads as covered, however thin its band.
    return vec4<f32>(fogged(OUTLINE.rgb, in.world_pos), max(width, 1e-5));
}

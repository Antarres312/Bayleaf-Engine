// 2D drawing: sprites, their colour times their image, fogged like the scene. Once the scene has a
// Light 2D, sprites in the world (fs_lit) take the light 2D lights give them; overlays (fs_main)
// never do. A sprite's normal map turns each pixel toward or away from point and spot lights.

@group(2) @binding(0) var image: texture_2d<f32>;
// Which way each pixel faces, read as plain numbers: x right, y up the image, z out of it. A sprite
// without one gets a flat normal.
@group(2) @binding(2) var normal_map: texture_2d<f32>;
@group(2) @binding(4) var image_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    // xy: the texture coordinates (zw, a model's second set, is not read here).
    @location(11) uv: vec4<f32>,
};

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(9) color: vec4<f32>,
    // The part of the image shown: offset x and y, then width and height.
    @location(12) uv_rect: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    // The part of the image shown, as its two corners.
    @location(3) @interpolate(flat) frame: vec4<f32>,
    // xy: the way the image's right points on the XY plane; zw: the way its top points.
    @location(4) @interpolate(flat) axes: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn, i: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(i.model_0, i.model_1, i.model_2, i.model_3);
    let world = model * vec4<f32>(v.position, 1.0);
    var out: VertexOut;
    out.clip = globals.view_proj * world;
    out.world_pos = world.xyz;
    out.color = i.color;
    out.uv = v.uv.xy * i.uv_rect.zw + i.uv_rect.xy;
    let far = i.uv_rect.xy + i.uv_rect.zw;
    out.frame = vec4<f32>(min(i.uv_rect.xy, far), max(i.uv_rect.xy, far));
    // A mirrored sprite (a negative scale) turns its normals with it.
    let right = select(vec2<f32>(1.0, 0.0), normalize(i.model_0.xy), length(i.model_0.xy) > 1e-6);
    let up = select(vec2<f32>(0.0, 1.0), normalize(i.model_1.xy), length(i.model_1.xy) > 1e-6);
    out.axes = vec4<f32>(right, up);
    return out;
}

// The light 2D lights give a sprite at `p` (measured from the frame's origin), by its place on the
// XY plane: the global light, and each point or spot light it is within. `n` is the way the pixel
// faces (z out of the plane): each point or spot light stands a quarter of its radius out of the
// plane, and lights a pixel by how much it faces it, measured against a flat one, so a flat pixel
// takes exactly the light it would without a normal map, and one turned toward it up to twice that.
fn light_2d(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var total = globals.ambient2d.rgb;
    let count = min(u32(globals.lights2d_count.x), MAX_LIGHTS_2D);
    for (var i = 0u; i < count; i = i + 1u) {
        let light = globals.lights2d[i];
        let offset = p.xy - light.place.xy;
        let distance = length(offset);
        let radius = light.place.z;
        if (distance >= radius) {
            continue;
        }
        // Full inside the part that does not fade, then down to nothing at the edge.
        let fade = max(light.place.w, 1e-4);
        var amount = 1.0 - smoothstep(1.0 - fade, 1.0, distance / radius);
        // A spot: full inside its cone's middle, fading to nothing at its edge.
        if (light.aim.z > -1.0) {
            let along = select(1.0, dot(offset / max(distance, 1e-6), light.aim.xy), distance > 1e-5);
            amount = amount * smoothstep(light.aim.z, max(light.aim.w, light.aim.z + 1e-4), along);
        }
        // A quarter of the radius high, so `toward.z` is at least 1/sqrt(17) within the radius.
        let toward = normalize(vec3<f32>(-offset, radius * 0.25));
        let facing = clamp(dot(n, toward) / toward.z, 0.0, 2.0);
        total = total + light.radiance.rgb * amount * facing;
    }
    return total;
}

// `in.uv` kept no nearer the frame's edge than half a pixel of an image `size` pixels across, so a
// smooth read there never takes in the image's other side (the sampler repeats) or the next frame
// of a sheet.
fn inside_frame(in: VertexOut, size: vec2<u32>) -> vec2<f32> {
    let half_pixel = 0.5 / vec2<f32>(size);
    let inner = (in.frame.zw - in.frame.xy) * 0.5;
    let margin = min(half_pixel, inner);
    return clamp(in.uv, in.frame.xy + margin, in.frame.zw - margin);
}

fn shade(in: VertexOut, lit: bool) -> vec4<f32> {
    let texel = textureSample(image, image_sampler, inside_frame(in, textureDimensions(image, 0)));
    // By its own size: a sprite without an image has a one-pixel white one.
    let bump = textureSample(normal_map, image_sampler, inside_frame(in, textureDimensions(normal_map, 0))).xyz * 2.0 - 1.0;
    var color = in.color.rgb * texel.rgb;
    if (lit && globals.ambient2d.w > 0.5) {
        // A flat normal map's 128 is a hair over half: read near-flat as flat.
        let tilt = select(bump.xy, vec2<f32>(0.0), abs(bump.xy) < vec2<f32>(0.01));
        let n = normalize(vec3<f32>(in.axes.xy * tilt.x + in.axes.zw * tilt.y, max(bump.z, 1e-3)));
        color = color * light_2d(in.world_pos, n);
    }
    if (globals.fog.w > 0.0) {
        let hidden = 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, in.world_pos));
        color = mix(color, globals.fog.rgb, hidden);
    }
    return vec4<f32>(color, in.color.a * texel.a);
}

// Overlays: their own colours.
@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    return shade(in, false);
}

// Sprites in the world: lit by 2D lights where the scene has them.
@fragment
fn fs_lit(in: VertexOut) -> @location(0) vec4<f32> {
    return shade(in, true);
}

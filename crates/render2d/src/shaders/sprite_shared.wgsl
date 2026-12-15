// What both sprite shaders share: the vertex shader, the light 2D lights give, and where in the
// image a pixel reads (through a cut in nine). The shader that adds this declares `image`.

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
    // A sprite cut in nine: its image's borders in pixels, left, right, top and bottom.
    @location(6) slices: vec4<f32>,
    // x: the image's pixels in a scene unit in those borders (0: not cut), y: 1 when the edges and
    // middle repeat instead of stretching.
    @location(7) slicing: vec4<f32>,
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
    // Across the sprite, 0 to 1 from its top left.
    @location(5) across: vec2<f32>,
    @location(6) @interpolate(flat) slices: vec4<f32>,
    // x, y: as the instance's; z, w: the sprite's width and height in the world.
    @location(7) @interpolate(flat) slicing: vec4<f32>,
    @location(8) @interpolate(flat) rect: vec4<f32>,
    // For material graphs: where the point is in the sprite's own space, and its origin, rotation
    // and scale (see SurfaceIn in material.wgsl).
    @location(9) local: vec3<f32>,
    @location(10) @interpolate(flat) object: vec3<f32>,
    @location(11) @interpolate(flat) rotation: vec3<f32>,
    @location(12) @interpolate(flat) scale: vec3<f32>,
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
    out.across = v.uv.xy;
    out.slices = i.slices;
    out.slicing = vec4<f32>(i.slicing.xy, length(i.model_0.xyz), length(i.model_1.xyz));
    out.rect = i.uv_rect;
    out.local = v.position;
    out.object = model[3].xyz;
    out.rotation = bl_object_rotation(model);
    out.scale = bl_object_scale(model);
    return out;
}

// Whether the way from `source` to `to` crosses the edge from `a` to `b`.
fn crosses(source: vec2<f32>, to: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> bool {
    let way = to - source;
    let edge = b - a;
    let d = way.x * edge.y - way.y * edge.x;
    if (abs(d) < 1e-9) {
        return false;
    }
    let start = a - source;
    let t = (start.x * edge.y - start.y * edge.x) / d;
    let u = (start.x * way.y - start.y * way.x) / d;
    return t > 0.0 && t < 1.0 && u >= 0.0 && u <= 1.0;
}

// How much light shadow edge `i` stops, 0 to 1.
fn edge_opacity(i: u32) -> f32 {
    let four = globals.shadow_opacity2d[i / 4u];
    return four[i % 4u];
}

// How much of a light at `source` reaches `to`: each edge of a Shadow Caster 2D's outline that
// faces away from the light and stands between them lets through what its opacity leaves (none
// for an opaque one). Edges facing the light let it in, so a caster's own sprite stays lit and
// what lies behind it is shadowed.
fn reaches(source: vec2<f32>, to: vec2<f32>) -> f32 {
    let count = min(u32(globals.lights2d_count.y), MAX_SHADOW_EDGES_2D);
    var through = 1.0;
    for (var i = 0u; i < count; i = i + 1u) {
        let e = globals.shadow_edges2d[i];
        let edge = e.zw - e.xy;
        // Outward, for an outline that goes counter-clockwise.
        let outward = vec2<f32>(edge.y, -edge.x);
        if (dot(outward, e.xy - source) > 0.0 && crosses(source, to, e.xy, e.zw)) {
            through = through * (1.0 - edge_opacity(i));
            if (through <= 0.0) {
                return 0.0;
            }
        }
    }
    return through;
}

// How much of a light at `source` with radius `radius` reaches `to`: from its middle for hard
// shadows (mode 1); for soft ones (mode 2 and up), the share that reaches from points across the
// light, so a shadow's edge blurs wider away from its caster: four across a tenth of its radius,
// or eight across its own width when it has one (twice the mode past 2).
fn unshadowed(mode: f32, source: vec2<f32>, to: vec2<f32>, radius: f32) -> f32 {
    if (mode < 0.5 || globals.lights2d_count.y < 0.5) {
        return 1.0;
    }
    if (mode < 1.5) {
        return reaches(source, to);
    }
    let sized = mode > 2.0;
    let half = select(radius * 0.05, mode - 2.0, sized);
    let points = select(4, 8, sized);
    let way = to - source;
    let across = vec2<f32>(-way.y, way.x) / max(length(way), 1e-6) * half;
    let last = f32(points - 1);
    var total = 0.0;
    for (var k = 0; k < points; k = k + 1) {
        total = total + reaches(source + across * (f32(k) * 2.0 - last) / last, to);
    }
    return total / f32(points);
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
        if (amount * facing <= 0.0) {
            continue;
        }
        amount = amount * unshadowed(light.radiance.w, light.place.xy, p.xy, radius);
        total = total + light.radiance.rgb * amount * facing;
    }
    return total;
}

// `uv` kept no nearer the frame's edge than half a pixel of an image `size` pixels across, so a
// smooth read there never takes in the image's other side (the sampler repeats) or the next frame
// of a sheet.
fn inside_frame(in: VertexOut, uv: vec2<f32>, size: vec2<u32>) -> vec2<f32> {
    let half_pixel = 0.5 / vec2<f32>(size);
    let inner = (in.frame.zw - in.frame.xy) * 0.5;
    let margin = min(half_pixel, inner);
    return clamp(uv, in.frame.xy + margin, in.frame.zw - margin);
}

// Where along one side of the shown part of the image (0 to 1) a sprite cut in nine reads at `t`
// (0 to 1) along its side `length` world units long. The image's side is `pixels` long, with
// borders `first` and `last` pixels wide that keep their size, at `per_unit` pixels a unit (both
// shrink alike when they would not fit); between them the image's middle stretches, or repeats
// at its own size.
fn slice_side(t: f32, length: f32, pixels: f32, first: f32, last: f32, per_unit: f32, tile: bool) -> f32 {
    let fit = min(1.0, length / max((first + last) / per_unit, 1e-6));
    let a = first / per_unit * fit;
    let b = last / per_unit * fit;
    let at = t * length;
    let ua = first / pixels;
    let ub = last / pixels;
    if (at < a) {
        return at / max(a, 1e-6) * ua;
    }
    if (at > length - b) {
        return 1.0 - (length - at) / max(b, 1e-6) * ub;
    }
    var middle = (at - a) / max(length - a - b, 1e-6);
    if (tile) {
        middle = fract((at - a) / max((pixels - first - last) / per_unit, 1e-6));
    }
    return ua + middle * (1.0 - ua - ub);
}

// Where in the image a sprite reads: through its cut in nine when it has one.
fn image_uv(in: VertexOut) -> vec2<f32> {
    if (in.slicing.x <= 0.0) {
        return in.uv;
    }
    let pixels = abs(in.rect.zw) * vec2<f32>(textureDimensions(image, 0));
    let tile = in.slicing.y > 0.5;
    let u = slice_side(in.across.x, in.slicing.z, pixels.x, in.slices.x, in.slices.y, in.slicing.x, tile);
    let v = slice_side(in.across.y, in.slicing.w, pixels.y, in.slices.z, in.slices.w, in.slicing.x, tile);
    return in.rect.xy + vec2<f32>(u, v) * in.rect.zw;
}

// 2D drawing: sprites, their colour times their image, fogged like the scene. Once the scene has a
// Light 2D, sprites in the world (fs_lit) take the light 2D lights give them; overlays (fs_main)
// never do. A sprite's normal map turns each pixel toward or away from point and spot lights. A
// sprite cut in nine keeps its corners' size and stretches or repeats its edges and middle.

@group(2) @binding(0) var image: texture_2d<f32>;
// Which way each pixel faces, read as plain numbers: x right, y up the image, z out of it. A sprite
// without one gets a flat normal.
@group(2) @binding(2) var normal_map: texture_2d<f32>;
@group(2) @binding(4) var image_sampler: sampler;

fn shade(in: VertexOut, lit: bool) -> vec4<f32> {
    // Mip levels by how fast the plain coordinates change, so a repeating middle shows no seams.
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let uv = image_uv(in);
    let texel = textureSampleGrad(image, image_sampler, inside_frame(in, uv, textureDimensions(image, 0)), dx, dy);
    // By its own size: a sprite without an image has a one-pixel white one.
    let bump = textureSampleGrad(normal_map, image_sampler, inside_frame(in, uv, textureDimensions(normal_map, 0)), dx, dy).xyz * 2.0 - 1.0;
    var color = in.color.rgb * texel.rgb;
    // A flat normal map's 128 is a hair over half: read near-flat as flat.
    let tilt = select(bump.xy, vec2<f32>(0.0), abs(bump.xy) < vec2<f32>(0.01));
    let n = normalize(vec3<f32>(in.axes.xy * tilt.x + in.axes.zw * tilt.y, max(bump.z, 1e-3)));
    // The editor's drawing modes (globals.view_mode.x): 1 unlit, 4 normals, 5 lighting only.
    let mode = globals.view_mode.x;
    if (mode > 0.5 && mode < 1.5) {
        return vec4<f32>(color, in.color.a * texel.a);
    }
    if (mode > 3.5 && mode < 4.5) {
        return vec4<f32>(pow(n * 0.5 + vec3<f32>(0.5), vec3<f32>(2.2)), in.color.a * texel.a);
    }
    if (mode > 4.5) {
        // The light alone, on plain light grey: what 2D lights give, or all of it without them.
        color = vec3<f32>(0.7);
    }
    if (lit && globals.ambient2d.w > 0.5) {
        color = color * light_2d(in.world_pos, n);
    }
    if (globals.fog.w > 0.0 && mode < 4.5) {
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

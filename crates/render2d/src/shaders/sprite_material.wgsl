// A sprite with a material graph: the graph's `surface` works out each pixel from what the sprite
// gives it (its colour times its image as the object's colour, its place, its texture coordinates
// across it), and the 2D path lights it as it lights other sprites: a sprite in the world takes the
// light of the scene's 2D lights once it has a Light 2D, turned toward or away from them by the
// material's Normal (a normal map), as a sprite's own normal map turns it; an overlay keeps its own colours. Emission
// adds light that no 2D light gives; Custom Lighting Output shows its colour as it is. The graph's
// images are in slots 0 to 3; the sprite's own image in slot 4.

@group(2) @binding(0) var t0: texture_2d<f32>;
@group(2) @binding(1) var t1: texture_2d<f32>;
@group(2) @binding(2) var t2: texture_2d<f32>;
@group(2) @binding(3) var t3: texture_2d<f32>;
@group(2) @binding(4) var material_sampler: sampler;
@group(2) @binding(5) var image: texture_2d<f32>;

// @material

// A Lit Surface node: sprites do not take the 3D lights (a material that reads them is left off
// sprites), so its colour as it is, under a light of 1.
fn bl_lit_surface(s: SurfaceIn, base: vec3<f32>, metallic: f32, roughness: f32, occlusion: f32) -> LitSurface {
    let color = max(base, vec3<f32>(0.0));
    return LitSurface(color, color, vec3<f32>(0.0), vec3<f32>(1.0));
}

// @surface

fn material_shade(in: VertexOut, lit: bool) -> vec4<f32> {
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let texel = textureSampleGrad(image, material_sampler, inside_frame(in, image_uv(in), textureDimensions(image, 0)), dx, dy);
    let view = normalize(globals.camera_pos.xyz - in.world_pos);
    // A sprite is flat: it faces the camera's side of the XY plane.
    let normal = vec3<f32>(0.0, 0.0, select(-1.0, 1.0, view.z >= 0.0));
    let clip = globals.view_proj * vec4<f32>(in.world_pos, 1.0);
    let screen = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    let none = vec3<f32>(0.0);
    var input = SurfaceIn(in.world_pos, normal, view, in.color * texel, vec4<f32>(0.0, 1.0, 0.0, 1.0), globals.camera_pos.w, in.across, in.across, vec4<f32>(0.0), vec4<f32>(0.0), normal, none, 1.0, none, none, none, none, screen, in.local, in.object, in.rotation, in.scale);
    // Custom Lighting Output's Normal turns the sprite before the graph reads its normal.
    if (BENT_NORMAL) {
        input.normal = bl_surface_normal(input);
    }
    let s = surface(input);
    var color = max(s.base, vec3<f32>(0.0));
    // The way the material turns the pixel (its Normal), with z out of the sprite's side the
    // lights stand on: a flat one takes the light a plain sprite takes.
    let turned = s.normal * vec3<f32>(1.0, 1.0, normal.z);
    let facing = normalize(vec3<f32>(turned.xy, max(turned.z, 1e-3)));
    // The editor's drawing modes (globals.view_mode.x): 1 unlit, 4 normals, 5 lighting only.
    let mode = globals.view_mode.x;
    if (mode > 0.5 && mode < 1.5) {
        // Unlit: the material's colour and glow, without the 2D lights.
        return vec4<f32>(select(color + max(s.emissive, vec3<f32>(0.0)), max(s.emissive, vec3<f32>(0.0)), CUSTOM_LIGHTING), clamp(s.alpha, 0.0, 1.0));
    }
    if (mode > 3.5 && mode < 4.5) {
        return vec4<f32>(pow(facing * 0.5 + vec3<f32>(0.5), vec3<f32>(2.2)), clamp(s.alpha, 0.0, 1.0));
    }
    if (mode > 4.5) {
        var light = vec3<f32>(0.7);
        if (lit && globals.ambient2d.w > 0.5) {
            light = light * light_2d(in.world_pos, facing);
        }
        return vec4<f32>(light, clamp(s.alpha, 0.0, 1.0));
    }
    if (CUSTOM_LIGHTING) {
        color = max(s.emissive, vec3<f32>(0.0));
    } else {
        if (lit && globals.ambient2d.w > 0.5) {
            color = color * light_2d(in.world_pos, facing);
        }
        color = color + max(s.emissive, vec3<f32>(0.0));
    }
    if (globals.fog.w > 0.0) {
        let hidden = 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, in.world_pos));
        color = mix(color, globals.fog.rgb, hidden);
    }
    return vec4<f32>(color, clamp(s.alpha, 0.0, 1.0));
}

// Overlays: their own colours.
@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    return material_shade(in, false);
}

// Sprites in the world: lit by 2D lights where the scene has them.
@fragment
fn fs_lit(in: VertexOut) -> @location(0) vec4<f32> {
    return material_shade(in, true);
}

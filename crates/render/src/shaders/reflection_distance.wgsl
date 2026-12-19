// An object's reflection face (Object Reflections, see reflections.rs): the scene's colour as drawn,
// and in alpha how far from where the face was drawn the nearest surface each pixel shows lies, from
// the depth the face drew (the sky, where nothing was drawn, as far as SKY), with how much of the
// pixel it covers. The face's camera sees a quarter turn each way, so a pixel's ray is (x, y, 1)
// long for each unit of depth along it.

// The colour the face drew, resolved, and its depth: read as plain numbers (GLSL, on OpenGL and
// WebGL, cannot load texels from a depth texture); multisampled or not as the face was drawn.
@group(0) @binding(0) var face_color: texture_2d<f32>;
@group(0) @binding(1) var face_depth: texture_multisampled_2d<f32>;

// How near and far the faces' cameras see, the sky's distance and the samples a pixel (put in by
// reflections.rs).
const NEAR: f32 = @near;
const FAR: f32 = @far;
const SKY: f32 = @sky;
const SAMPLES: u32 = @samples;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How far along the face's own axis a depth lies (a perspective's depth back to distance); the sky,
// where nothing was drawn, at FAR.
fn along(depth: f32) -> f32 {
    return NEAR * FAR / (FAR - min(depth, 1.0) * (FAR - NEAR));
}

// A distance with how much of its pixel that surface covers (0 to 1), as an object's pictures keep
// them in alpha: the distance as a half float whose lowest three bits are the share, in sevenths.
fn pack_far(far: f32, cover: f32) -> f32 {
    let bits = pack2x16float(vec2<f32>(far, 0.0)) & 0xfff8u;
    return unpack2x16float(bits | u32(round(clamp(cover, 0.0, 1.0) * 7.0))).x;
}

// The pixel's nearest surface and how many of its samples it covers: of its samples' depths the
// nearest, and those about as far. The
// colour the pixel resolved to blends the surfaces by those shares, and an outline crossing the
// pixel lies where the shares say rather than on the pixel's edge.
@fragment
fn fs_store(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let color = textureLoad(face_color, p, 0);
    var nearest = FAR;
    for (var i = 0u; i < SAMPLES; i = i + 1u) {
        nearest = min(nearest, along(textureLoad(face_depth, p, i32(i)).x));
    }
    // Samples of one surface seen aslant lie further apart the coarser the face; as far apart as
    // neighbouring texels of one surface may be (bl_object_apart in common.wgsl) is still one.
    let apart = 1.1 + 20.0 / f32(textureDimensions(face_color).x);
    var count = 0u;
    for (var i = 0u; i < SAMPLES; i = i + 1u) {
        count = count + u32(along(textureLoad(face_depth, p, i32(i)).x) <= nearest * apart);
    }
    let cover = f32(count) / f32(SAMPLES);
    if (nearest >= FAR * 0.999) {
        return vec4<f32>(color.rgb, pack_far(SKY, 1.0));
    }
    // Along the pixel's ray: (x, y, 1) long for each unit along the axis.
    let ndc = at.xy / vec2<f32>(textureDimensions(face_color)) * 2.0 - vec2<f32>(1.0);
    return vec4<f32>(color.rgb, pack_far(min(nearest * sqrt(1.0 + dot(ndc, ndc)), SKY), cover));
}

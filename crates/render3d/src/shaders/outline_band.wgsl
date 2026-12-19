// Material outlines drawn as a band (Outline Around: Visible Part or Whole Shape). The shapes are
// drawn into a mask first (fs_outline_mask in mesh.wgsl): each covered pixel holds the outline's
// colour and its width as a share of the picture's half height. Then two full-screen passes:
// fs_nearest finds, along each row, the nearest masked pixel (within MAX_WIDTH), and fs_band
// looks up and down those rows for the nearest masked pixel of all and paints the band where it
// is near enough, over the scene, leaving the masked pixels as they are.

// Widest band, in pixels.
const MAX_WIDTH: i32 = 24;
// Along a row with no masked pixel near.
const NONE: f32 = 1000.0;

// The mask: `texture_2d<f32>`, or `texture_multisampled_2d<f32>` when the scene is multisampled.
@group(0) @binding(0) var mask: MASK_TYPE;
@group(0) @binding(1) var nearest: texture_2d<f32>;

@vertex
fn vs_screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the screen.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

// The mask at `p`: the first of its samples a shape covers (alpha above 0), or nothing.
fn masked(p: vec2<i32>) -> vec4<f32> {
    // @mask_read
}

// How much of the pixel at `p` the mask covers, 0 to 1 (the share of its samples).
fn coverage(p: vec2<i32>) -> f32 {
    // @mask_coverage
}

fn inside(p: vec2<i32>, size: vec2<i32>) -> bool {
    return p.x >= 0 && p.y >= 0 && p.x < size.x && p.y < size.y;
}

@fragment
fn fs_nearest(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(mask));
    let here = vec2<i32>(at.xy);
    if (masked(here).a > 0.0) {
        return vec4<f32>(0.0);
    }
    for (var d = 1; d <= MAX_WIDTH; d = d + 1) {
        let left = here - vec2<i32>(d, 0);
        if (inside(left, size) && masked(left).a > 0.0) {
            return vec4<f32>(f32(-d), 0.0, 0.0, 0.0);
        }
        let right = here + vec2<i32>(d, 0);
        if (inside(right, size) && masked(right).a > 0.0) {
            return vec4<f32>(f32(d), 0.0, 0.0, 0.0);
        }
    }
    return vec4<f32>(NONE, 0.0, 0.0, 0.0);
}

@fragment
fn fs_band(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(mask));
    let here = vec2<i32>(at.xy);
    // A pixel the shape covers keeps its colour; one it covers in part (a multisampled edge) gets
    // the band over the rest, so no seam of what is behind shows between them.
    let covered = coverage(here);
    if (covered >= 1.0) {
        discard;
    }
    // Pixels per share of the half height.
    let scale = f32(size.y) * 0.5;
    var best = 0.0;
    var color = vec3<f32>(0.0);
    for (var dy = -MAX_WIDTH; dy <= MAX_WIDTH; dy = dy + 1) {
        let row = here + vec2<i32>(0, dy);
        if (!inside(row, size)) {
            continue;
        }
        let dx = textureLoad(nearest, row, 0).r;
        if (dx >= NONE) {
            continue;
        }
        let found = masked(row + vec2<i32>(i32(dx), 0));
        let width = min(found.a * scale, f32(MAX_WIDTH));
        // Full inside the width, fading over its last pixel.
        let alpha = clamp(width + 0.5 - length(vec2<f32>(dx, f32(dy))), 0.0, 1.0);
        if (alpha > best) {
            best = alpha;
            color = found.rgb;
        }
    }
    let alpha = best * (1.0 - covered);
    if (alpha <= 0.0) {
        discard;
    }
    return vec4<f32>(color, alpha);
}

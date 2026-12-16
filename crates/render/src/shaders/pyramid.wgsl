// Smaller copies of a picture, each half the size of the one before: of a depth, the nearest of
// the four (or, at an odd edge, six or nine) depths each texel covers, so a cell's value is never
// behind anything inside it; of a colour, their average. `source` is the level before, or the
// depth itself (`fs_depth`), read as plain numbers.

@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

fn load(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(source));
    return textureLoad(source, clamp(p, vec2<i32>(0), size - vec2<i32>(1)), 0);
}

// The pyramid's first level: the nearest depth anywhere on each pixel, not only at its middle.
// Between the middles of two pixels of a surface its depth goes from one's to the other's, so
// halfway to each neighbour is as near as the pixel's own surface comes; a surface leaning steeply
// away from the eye comes much nearer at one side of the pixel than in its middle. (At a shape's
// outline this takes the background pixel nearer than it is, which only makes rays look closer.)
@fragment
fn fs_depth(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let here = load(p).x;
    var nearest = here;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            nearest = min(nearest, 0.5 * (here + load(p + vec2<i32>(x, y)).x));
        }
    }
    return vec4<f32>(nearest, 0.0, 0.0, 0.0);
}

// The nearest depth of the texels of the level before that this one covers.
@fragment
fn fs_nearest(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(source));
    let base = vec2<i32>(at.xy) * 2;
    // The last texel of a level of an odd size covers one more row or column of the level before.
    let last = vec2<i32>(at.xy) == (size / 2 - vec2<i32>(1));
    let wide = select(1, 2, last.x && (size.x & 1) == 1);
    let tall = select(1, 2, last.y && (size.y & 1) == 1);
    var nearest = 1.0;
    for (var y = 0; y <= tall; y = y + 1) {
        for (var x = 0; x <= wide; x = x + 1) {
            nearest = min(nearest, load(base + vec2<i32>(x, y)).x);
        }
    }
    return vec4<f32>(nearest, 0.0, 0.0, 0.0);
}

// The average colour of the four texels of the level before.
@fragment
fn fs_down(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let base = vec2<i32>(at.xy) * 2;
    return (load(base) + load(base + vec2<i32>(1, 0)) + load(base + vec2<i32>(0, 1)) + load(base + vec2<i32>(1, 1))) * 0.25;
}

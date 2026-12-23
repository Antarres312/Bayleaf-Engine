// Shared by every scene shader: the per-frame values. The renderer puts this file in front of each
// shader, so the layout is written once.

const MAX_LIGHTS: u32 = 8u;
const MAX_LIGHTS_2D: u32 = 32u;
const MAX_SHADOW_EDGES_2D: u32 = 128u;
const MAX_SHADOW_OPACITY_2D: u32 = 32u;
const MAX_BAKED_AREAS: u32 = 4u;
const MAX_REFLECTION_VOLUMES: u32 = 8u;
const MAX_FLAT_MIRRORS: u32 = 2u;
const MAX_OBJECT_REFLECTIONS: u32 = 8u;
// The many lights' clusters: tiles across and down the screen, slices of depth, and texels a
// table holds, then its width and the texels of its start (one a cluster), as in clusters.rs.
const CLUSTER_TILES_X: u32 = 16u;
const CLUSTER_TILES_Y: u32 = 9u;
const CLUSTER_SLICES: u32 = 24u;
const CLUSTER_MAX_LIGHTS: u32 = 31u;
const CLUSTER_TABLE_WIDTH: u32 = 1024u;
const CLUSTER_HEADER: u32 = 4096u;

struct Light {
    // xyz: direction the light travels (directional and spot lights); w: 0 directional, 1 point, 2 spot
    direction: vec4<f32>,
    // xyz: position (point and spot lights); w: range
    position: vec4<f32>,
    // rgb: colour times intensity; w: cosine of the spot cone's edge
    radiance: vec4<f32>,
    // x: cosine where the spot cone's fade starts
    extra: vec4<f32>,
};

// A point or spot Light 2D.
struct Light2d {
    // xy: where it is; z: radius; w: the share of the radius it fades over
    place: vec4<f32>,
    // xy: a spot's direction; z, w: cosines of its outer edge and of where its fade starts (-1: point)
    aim: vec4<f32>,
    // rgb: colour times intensity; w: its shadows, 0 none, 1 hard, 2 soft
    radiance: vec4<f32>,
};

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: camera position, w: seconds (material Time node)
    camera_pos: vec4<f32>,
    // rgb: ambient light, w: number of lights
    ambient: vec4<f32>,
    // World to the shadow map of the light that casts shadows.
    light_view_proj: mat4x4<f32>,
    // x: lights casting shadows, y: one shadow-map texel in uv
    shadow_count: vec4<f32>,
    // rgb: ambient light from below
    ambient_ground: vec4<f32>,
    // Clip space back to the world, for the sky's view directions.
    inv_view_proj: mat4x4<f32>,
    // Sky colours (rgb) straight up, at the horizon and below it.
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_ground: vec4<f32>,
    // rgb: fog colour, w: fog density per world unit (0: no fog)
    fog: vec4<f32>,
    // Per light casting shadows: x: its index in `lights`, y: depth bias, z: how far to push points
    // out along their normal, w: its first layer.
    shadow_lights: array<vec4<f32>, 4>,
    // Per light casting shadows: x: its layers, y: 0 one face, 1 six around a point light (+X, -X,
    // +Y, -Y, +Z, -Z), 2 sun cascades by view depth.
    shadow_modes: array<vec4<f32>, 4>,
    // Per light casting shadows: the view depths where its later cascades start, then the last's end.
    shadow_splits: array<vec4<f32>, 4>,
    // World to each layer of the shadow map.
    shadow_faces: array<mat4x4<f32>, 24>,
    // The ground grid from the eye: x, z: the world's position modulo 10 under the eye, y: the ground's
    // height (world y = 0).
    grid: vec4<f32>,
    // x: where world z = 0 is along z, y: where world x = 0 is along x, both from the eye.
    grid_axes: vec4<f32>,
    // xyz: the world point the frame's coordinates start from (the eye's own place, mostly), so a
    // position plus it is where it is in the world.
    origin: vec4<f32>,
    lights: array<Light, MAX_LIGHTS>,
    // rgb: the light Global 2D lights give sprites; w: 1 when sprites are lit by 2D lights.
    ambient2d: vec4<f32>,
    // x: point and spot 2D lights in `lights2d`, y: edges in `shadow_edges2d`.
    lights2d_count: vec4<f32>,
    lights2d: array<Light2d, MAX_LIGHTS_2D>,
    // x: lights past `lights` (in `cluster_lights`), y: the depth the slices start from, z: slices
    // per unit of the depth's logarithm.
    clusters: vec4<f32>,
    // A point's depth in view: this row's dot product with it (xyz) plus w.
    depth_row: vec4<f32>,
    // An image of the surroundings: x: 1 when there is one, y: radians it is turned around the up
    // axis, z: its strength, w: its smallest copy's level.
    sky_view: vec4<f32>,
    // The light it gives a surface facing each way, over pi: nine spherical harmonics (rgb).
    sky_harmonics: array<vec4<f32>, 9>,
    // Baked light, for each Baked Light Area the frame lights with: from the frame's space to its
    // box, 0 to 1 along each side.
    baked_box: array<mat4x4<f32>, MAX_BAKED_AREAS>,
    // For each: x: its first layer in the baked light's images; y, z, w: its points along each side.
    baked_view: array<vec4<f32>, MAX_BAKED_AREAS>,
    // x, y, z: the size of the baked light's images; w: how many areas there are.
    baked_images: vec4<f32>,
    // For each area: x, y: the share of the light maps' layer its light map fills; z: 1 when it
    // has one.
    baked_maps: array<vec4<f32>, MAX_BAKED_AREAS>,
    // The edges of Shadow Casters 2D: from xy to zw, counter-clockwise round each shape.
    shadow_edges2d: array<vec4<f32>, MAX_SHADOW_EDGES_2D>,
    // How much light each of those edges stops, 0 to 1, four to an entry in their order.
    shadow_opacity2d: array<vec4<f32>, MAX_SHADOW_OPACITY_2D>,
    // x: how the shapes are drawn: 0 lit, 1 unlit, 2 wireframe, 3 lit with wireframe, 4 normals,
    // 5 lighting only.
    view_mode: vec4<f32>,
    // Reflection Volumes, smallest first, for each: from the frame's space to its box, 0 to 1
    // along each side.
    reflection_box: array<mat4x4<f32>, MAX_REFLECTION_VOLUMES>,
    // For each: xyz: where it drew the scene from; w: its layer of `reflection_maps`.
    reflection_at: array<vec4<f32>, MAX_REFLECTION_VOLUMES>,
    // For each: xyz: its box's sides' lengths in the world; w: how far inside them it fades out.
    reflection_size: array<vec4<f32>, MAX_REFLECTION_VOLUMES>,
    // For each: x: how bright its reflection is.
    reflection_look: array<vec4<f32>, MAX_REFLECTION_VOLUMES>,
    // x: how many volumes there are; y: the maps' smallest copy's level.
    reflections: vec4<f32>,
    // Flat Mirrors, in the frame's order, for each: from the frame's space to the clip space of the
    // camera that drew its picture.
    mirror_view: array<mat4x4<f32>, MAX_FLAT_MIRRORS>,
    // For each: its plane, xyz the normal toward the camera, w its offset.
    mirror_plane: array<vec4<f32>, MAX_FLAT_MIRRORS>,
    // For each: x, y: the share of its layer its picture fills (0: not drawn this frame); z: how
    // bright its reflection is; w: how far the shapes' normals bend it.
    mirror_look: array<vec4<f32>, MAX_FLAT_MIRRORS>,
    // x: how many mirrors there are; y: their pictures' smallest copy's level.
    mirrors: vec4<f32>,
    // Object Reflections, for each: xyz: where its pictures were drawn from (the object's middle);
    // w: its layer of `reflection_maps`.
    object_reflection_at: array<vec4<f32>, MAX_OBJECT_REFLECTIONS>,
    // For each: x: how far the object's shapes reach from that middle.
    object_reflection_reach: array<vec4<f32>, MAX_OBJECT_REFLECTIONS>,
    // x: how many objects reflect pictures of their own.
    object_reflections: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

// Skinned models' matrices this frame, four texels (columns) a matrix, 256 to a row.
@group(0) @binding(1) var joints: texture_2d<f32>;

// Point and spot lights past `globals.lights`, four texels (a Light) a row.
@group(0) @binding(2) var cluster_lights: texture_2d<f32>;
// First a texel a cluster: where its lights start after CLUSTER_HEADER (shifted up by 8 bits) and
// how many of those lights reach it (the low 8 bits); then the clusters' lights, one after another.
@group(0) @binding(3) var cluster_table: texture_2d<u32>;

// The cluster holding `pos`, seen at `screen` (0 to 1 from the top left): its texel at the table's
// start, 0 (no lights) when there are no lights past the first.
fn bl_cluster(pos: vec3<f32>, screen: vec2<f32>) -> u32 {
    if (globals.clusters.x < 0.5) {
        return 0u;
    }
    let near = globals.clusters.y;
    let depth = dot(globals.depth_row.xyz, pos) + globals.depth_row.w;
    let z = min(u32(max(log(max(depth, near) / near) * globals.clusters.z, 0.0)), CLUSTER_SLICES - 1u);
    let x = min(u32(clamp(screen.x, 0.0, 1.0) * f32(CLUSTER_TILES_X)), CLUSTER_TILES_X - 1u);
    let y = min(u32(clamp(screen.y, 0.0, 1.0) * f32(CLUSTER_TILES_Y)), CLUSTER_TILES_Y - 1u);
    return bl_cluster_texel((z * CLUSTER_TILES_Y + y) * CLUSTER_TILES_X + x);
}

fn bl_cluster_texel(at: u32) -> u32 {
    return textureLoad(cluster_table, vec2<i32>(i32(at % CLUSTER_TABLE_WIDTH), i32(at / CLUSTER_TABLE_WIDTH)), 0).x;
}

// How many lights `cluster` (from bl_cluster) holds.
fn bl_cluster_count(cluster: u32) -> u32 {
    return min(cluster & 0xffu, CLUSTER_MAX_LIGHTS);
}

// The `i`th light `cluster` (from bl_cluster) holds.
fn bl_cluster_light(cluster: u32, i: u32) -> Light {
    let y = i32(bl_cluster_texel(CLUSTER_HEADER + (cluster >> 8u) + i));
    return Light(
        textureLoad(cluster_lights, vec2<i32>(0, y), 0),
        textureLoad(cluster_lights, vec2<i32>(1, y), 0),
        textureLoad(cluster_lights, vec2<i32>(2, y), 0),
        textureLoad(cluster_lights, vec2<i32>(3, y), 0),
    );
}

// The image of the surroundings, a panorama (its middle straight ahead, -Z, its top straight up),
// with smaller copies for rougher reflections; see sky_light.rs.
@group(0) @binding(4) var sky_texture: texture_2d<f32>;
@group(0) @binding(5) var sky_sampler: sampler;

// A world direction as the image sees it: turned back by the image's turn.
fn bl_sky_dir(dir: vec3<f32>) -> vec3<f32> {
    let c = cos(globals.sky_view.y);
    let s = sin(globals.sky_view.y);
    return vec3<f32>(dir.x * c + dir.z * s, dir.y, -dir.x * s + dir.z * c);
}

// The image's light in direction `dir` (unit length), from its copy `level` (0 the sharpest).
fn bl_sky_image(dir: vec3<f32>, level: f32) -> vec3<f32> {
    let d = bl_sky_dir(dir);
    let uv = vec2<f32>(atan2(d.x, -d.z) / 6.2831853 + 0.5, acos(clamp(d.y, -1.0, 1.0)) / 3.14159265);
    return textureSampleLevel(sky_texture, sky_sampler, uv, level).rgb * globals.sky_view.z;
}

// The light the surroundings give a matte surface facing `n` (unit length), over pi.
fn bl_sky_light(n: vec3<f32>) -> vec3<f32> {
    let d = bl_sky_dir(n);
    let h = globals.sky_harmonics;
    let sum = h[0].rgb * 0.282095
        + h[1].rgb * (0.488603 * d.y) + h[2].rgb * (0.488603 * d.z) + h[3].rgb * (0.488603 * d.x)
        + h[4].rgb * (1.092548 * d.x * d.y) + h[5].rgb * (1.092548 * d.y * d.z)
        + h[6].rgb * (0.315392 * (3.0 * d.z * d.z - 1.0)) + h[7].rgb * (1.092548 * d.x * d.z)
        + h[8].rgb * (0.546274 * (d.x * d.x - d.y * d.y));
    return max(sum, vec3<f32>(0.0));
}

// Baked light (see bayleaf_scene::baked): for red, green and blue, each point's four numbers of
// the light a matte surface there gives back facing each way, blended between points; the areas'
// grids one after another along the images' layers.
@group(0) @binding(6) var baked_red: texture_3d<f32>;
@group(0) @binding(7) var baked_green: texture_3d<f32>;
@group(0) @binding(8) var baked_blue: texture_3d<f32>;
@group(0) @binding(9) var baked_sampler: sampler;
// The areas' light maps (see bayleaf_render::light_map), a layer each: the light a matte surface
// gives back (rgb, over pi), as the grids'.
@group(0) @binding(10) var light_maps: texture_2d_array<f32>;

// The light map's light at `uv` (0 to 1 over the area's own map) for an item whose look's w
// (`sides`) names a layer above its two bits of sides; w 0 where it has none.
fn bl_light_map(sides: u32, uv: vec2<f32>) -> vec4<f32> {
    let layer = sides >> 2u;
    if (layer == 0u || layer > MAX_BAKED_AREAS) {
        return vec4<f32>(0.0);
    }
    let share = globals.baked_maps[layer - 1u];
    if (share.z < 0.5) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(textureSampleLevel(light_maps, baked_sampler, uv * share.xy, i32(layer - 1u), 0.0).rgb, 1.0);
}

// The baked light a matte surface at `pos` facing `n` gives back (rgb, over pi), and how much it
// counts (w): 1 inside a box, fading to 0 over half a cell past its sides. Where boxes meet or
// overlap, their light is blended by how much each counts there, so two boxes side by side light
// the seam between them with both, and no even light shows through.
fn bl_baked(pos: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let areas = u32(globals.baked_images.w);
    let b = vec4<f32>(0.282095, 0.488603 * n.y, 0.488603 * n.z, 0.488603 * n.x);
    var sum = vec3<f32>(0.0);
    var weights = 0.0;
    var most = 0.0;
    for (var i = 0u; i < areas; i = i + 1u) {
        let cell = (globals.baked_box[i] * vec4<f32>(pos, 1.0)).xyz;
        let counts = globals.baked_view[i].yzw;
        // Cells inside the box along each axis (less than 0 outside it).
        let edge = min(cell, vec3<f32>(1.0) - cell) * counts;
        let weight = clamp(min(edge.x, min(edge.y, edge.z)) * 2.0 + 1.0, 0.0, 1.0);
        if (weight <= 0.0) {
            continue;
        }
        // Within its own grid's points, so blending between texels never reaches another area's.
        let texel = clamp(cell * counts, vec3<f32>(0.5), counts - vec3<f32>(0.5));
        let at = (texel + vec3<f32>(0.0, 0.0, globals.baked_view[i].x)) / globals.baked_images.xyz;
        let r = dot(textureSampleLevel(baked_red, baked_sampler, at, 0.0), b);
        let g = dot(textureSampleLevel(baked_green, baked_sampler, at, 0.0), b);
        let bl = dot(textureSampleLevel(baked_blue, baked_sampler, at, 0.0), b);
        sum = sum + max(vec3<f32>(r, g, bl), vec3<f32>(0.0)) * weight;
        weights = weights + weight;
        most = max(most, weight);
    }
    if (weights <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum / weights, most);
}

// What each Reflection Volume saw around it, a layer each, as an octahedral map (see
// bl_octahedral): its smaller copies blurred more and more, for rougher surfaces.
@group(0) @binding(11) var reflection_maps: texture_2d_array<f32>;
@group(0) @binding(12) var reflection_sampler: sampler;

// What each Flat Mirror's camera saw, a layer each, in the layer's top left corner (its share in
// `globals.mirror_look`), with smaller, blurrier copies for rougher surfaces.
@group(0) @binding(13) var mirror_maps: texture_2d_array<f32>;

// What Flat Mirror `slot` (its place in the frame's mirrors plus 1; 0 for a shape that is none)
// shows at the point `pos` of its shape, whose normal there is `n`, as rough as `roughness`, and
// whether it shows it (w). The point is seen through the camera that drew the mirror's picture, so
// it reads the picture where the camera sees it; a normal leaning away from the mirror's (a normal
// map's ripples) moves the point along the mirror, as far as the mirror's distortion says.
fn bl_mirrored(slot: u32, pos: vec3<f32>, n: vec3<f32>, roughness: f32) -> vec4<f32> {
    if (slot == 0u || slot > min(u32(globals.mirrors.x), MAX_FLAT_MIRRORS)) {
        return vec4<f32>(0.0);
    }
    let i = slot - 1u;
    let look = globals.mirror_look[i];
    if (look.x <= 0.0) {
        return vec4<f32>(0.0);
    }
    let plane = globals.mirror_plane[i].xyz;
    let lean = (n - plane * dot(n, plane)) * look.w;
    let clip = globals.mirror_view[i] * vec4<f32>(pos + lean, 1.0);
    if (clip.w <= 1e-5) {
        return vec4<f32>(0.0);
    }
    let level = clamp(roughness * 1.5, 0.0, 1.0) * globals.mirrors.y;
    let half_texel = exp2(level) * 0.5 / vec2<f32>(textureDimensions(mirror_maps));
    let uv = clamp((clip.xy / clip.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5)) * look.xy, half_texel, look.xy - half_texel);
    let seen = textureSampleLevel(mirror_maps, reflection_sampler, uv, i32(i), level).rgb;
    return vec4<f32>(seen * look.z, 1.0);
}

// Where direction `d` (unit length) lies on an octahedral map, 0 to 1 each way: the upper half of
// the directions folded into the diamond in the middle, the lower half into the corners (as in
// Engelhardt and Dachsbacher 2008, "Octahedron Environment Maps", here with +Y as the pole).
fn bl_octahedral(d: vec3<f32>) -> vec2<f32> {
    let a = d / max(abs(d.x) + abs(d.y) + abs(d.z), 1e-6);
    var p = a.xz;
    if (a.y < 0.0) {
        p = (vec2<f32>(1.0) - abs(a.zx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), a.xz >= vec2<f32>(0.0));
    }
    return p * 0.5 + vec2<f32>(0.5);
}

// What the Reflection Volumes show a point `pos` looking along `dir` (unit length), as rough as
// `roughness`, and how much they cover it (w, 0 outside every box). Each looks where the ray from
// the point meets its box's walls (box projection, as in Bjorke 2004, "Image-Based Lighting", GPU
// Gems ch. 19), so a reflection lands where the thing it shows stands; it fades out over its
// blend distance inside the box's sides. The smaller volume of two that overlap is in front.
// Scene Reflections, the last, drew no sky: where their pictures hold none of the shapes (their
// alpha), the sky shows through in the ray's own direction, as far off as it is.
fn bl_reflected(pos: vec3<f32>, dir: vec3<f32>, roughness: f32) -> vec4<f32> {
    let count = min(u32(globals.reflections.x), MAX_REFLECTION_VOLUMES);
    var sum = vec3<f32>(0.0);
    var left = 1.0;
    for (var i = 0u; i < count; i = i + 1u) {
        let local = (globals.reflection_box[i] * vec4<f32>(pos, 1.0)).xyz;
        let size = globals.reflection_size[i];
        // How far inside the nearest side the point is, in world units (less than 0 outside).
        let edge = min(local, vec3<f32>(1.0) - local) * size.xyz;
        let inside = min(edge.x, min(edge.y, edge.z));
        if (inside <= 0.0) {
            continue;
        }
        var weight = 1.0;
        if (size.w > 0.0) {
            weight = smoothstep(0.0, 1.0, inside / size.w);
        }
        let d = (globals.reflection_box[i] * vec4<f32>(dir, 0.0)).xyz;
        let safe = select(d, vec3<f32>(1e-6), abs(d) < vec3<f32>(1e-6));
        let leave = max((vec3<f32>(1.0) - local) / safe, -local / safe);
        let t = max(min(leave.x, min(leave.y, leave.z)), 0.0);
        let look = pos + dir * t - globals.reflection_at[i].xyz;
        let uv = bl_octahedral(look / max(length(look), 1e-6));
        let seen = textureSampleLevel(reflection_maps, reflection_sampler, uv, i32(globals.reflection_at[i].w), roughness * globals.reflections.y);
        sum = sum + seen.rgb * globals.reflection_look[i].x * weight * left;
        left = left * (1.0 - weight * clamp(seen.a, 0.0, 1.0));
        if (left <= 0.001) {
            break;
        }
    }
    return vec4<f32>(sum, 1.0 - left);
}

// Object Reflections (see reflections.rs): each object's own pictures, drawn from its middle, hold
// in alpha how far from there what each texel shows lies; the sky is SKY_DISTANCE away.
const SKY_DISTANCE: f32 = 60000.0;
// Points the reflected ray is tried at, evenly apart in how far round from the object's middle
// they are seen, then halvings of the step where it went behind what the pictures show.
const OBJECT_STEPS: u32 = 20u;
const OBJECT_HALVINGS: u32 = 7u;
// How many pixels wide the outline of what a ray met fades.
const OBJECT_OUTLINE_FADE: f32 = 2.0;

// What an object's pictures show in one direction: the colour, and how far from their middle it
// lies.
struct ObjectSeen {
    color: vec3<f32>,
    far: f32,
};

// Texel `at` of object picture `layer`, `size` texels a side; one past an edge of the octahedral
// map is the texel the fold puts beside it (mirrored along that edge).
fn bl_object_texel(layer: i32, at: vec2<i32>, size: i32) -> vec4<f32> {
    var t = at;
    if (t.x < 0 || t.x >= size) {
        t = vec2<i32>(clamp(t.x, 0, size - 1), size - 1 - t.y);
    }
    if (t.y < 0 || t.y >= size) {
        t = vec2<i32>(size - 1 - t.x, clamp(t.y, 0, size - 1));
    }
    return textureLoad(reflection_maps, clamp(t, vec2<i32>(0), vec2<i32>(size - 1)), layer, 0);
}

// Distances this many times apart (or more) belong to different surfaces: one in front of the
// other's outline as seen from the pictures' middle. Neighbouring texels of one surface seen
// aslant differ by more the coarser the map, so the bound grows as the map gets smaller.
fn bl_object_apart(size: f32) -> f32 {
    return 1.1 + 40.0 / size;
}

// The distance kept in alpha `a` of an object's pictures, and how much of its texel that surface
// covers (0 to 1): the distance as a half float whose lowest three bits are the share, in sevenths
// (`pack_far` in reflection_distance.wgsl and reflections.wgsl keeps them so).
fn bl_object_unpack_far(a: f32) -> vec2<f32> {
    let bits = pack2x16float(vec2<f32>(a, 0.0));
    return vec2<f32>(unpack2x16float(bits & 0xfff8u).x, f32(bits & 7u) / 7.0);
}

// Which of four neighbouring texels own a point between them, with distances `far`, shares of
// their own pixels `cover` (see bl_object_unpack_far) and blend weights `w`: the nearest surface
// where it covers at least half of the point (its texels by their shares, the others by what their
// own surface leaves of them), so its outline runs between texels where their shares put it; else
// the nearest of the rest, or what lies past that. xyzw: each texel's weight in what the point
// shows (not adding up to 1); returned with how much of the point that surface covers.
struct ObjectOwned {
    weights: vec4<f32>,
    cover: f32,
};

fn bl_object_own(far: vec4<f32>, cover: vec4<f32>, w: vec4<f32>, apart: f32) -> ObjectOwned {
    let one = vec4<f32>(1.0);
    let none = vec4<f32>(0.0);
    let near = min(min(far.x, far.y), min(far.z, far.w));
    let in_near = select(none, one, far <= vec4<f32>(near * apart));
    let covered = dot(mix(one - cover, cover, in_near), w);
    var owner = in_near;
    var out: ObjectOwned;
    out.cover = covered;
    let rest = one - in_near;
    // Past the nearest surface: the nearest of the rest (when there is any), or what is left.
    if (covered < 0.5 && dot(rest, w + vec4<f32>(1e-4)) > 0.0) {
        let huge = vec4<f32>(3.0e38);
        let others = select(far, huge, rest < vec4<f32>(0.5));
        let next = min(min(others.x, others.y), min(others.z, others.w));
        let in_next = rest * select(none, one, far <= vec4<f32>(next * apart));
        owner = select(rest - in_next, in_next, dot(in_next, w) >= 0.5 * dot(rest, w));
        out.cover = 1.0 - covered;
    }
    // A hair for each owning texel, so a point right on another texel still reads its owners.
    out.weights = (w + vec4<f32>(1e-4)) * owner;
    return out;
}

// What object picture `layer` shows in direction `d` (unit length), blended from the four texels
// around it, but only from those of the surface that owns the point (bl_object_own): blending
// distances across an outline would make a skin between near and far that a ray could meet, and
// colours in front of the wrong distance.
fn bl_object_seen(layer: i32, d: vec3<f32>) -> ObjectSeen {
    let size = i32(textureDimensions(reflection_maps, 0).x);
    let at = bl_octahedral(d) * f32(size) - vec2<f32>(0.5);
    let first = vec2<i32>(floor(at));
    let f = at - floor(at);
    let t00 = bl_object_texel(layer, first, size);
    let t10 = bl_object_texel(layer, first + vec2<i32>(1, 0), size);
    let t01 = bl_object_texel(layer, first + vec2<i32>(0, 1), size);
    let t11 = bl_object_texel(layer, first + vec2<i32>(1, 1), size);
    let k00 = bl_object_unpack_far(t00.a);
    let k10 = bl_object_unpack_far(t10.a);
    let k01 = bl_object_unpack_far(t01.a);
    let k11 = bl_object_unpack_far(t11.a);
    let far = vec4<f32>(k00.x, k10.x, k01.x, k11.x);
    let w = vec4<f32>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    let weights = bl_object_own(far, vec4<f32>(k00.y, k10.y, k01.y, k11.y), w, bl_object_apart(f32(size))).weights;
    let total = dot(weights, vec4<f32>(1.0));
    var seen: ObjectSeen;
    seen.color = (t00.rgb * weights.x + t10.rgb * weights.y + t01.rgb * weights.z + t11.rgb * weights.w) / total;
    seen.far = dot(far, weights) / total;
    return seen;
}

// The point of the ray from `start` (measured from the pictures' middle) along `dir`, at `s` from 0
// (the start) to 1 (infinitely far): a step in `s` is about as far round as seen from the middle
// wherever it is, with `reach` the object's size.
fn bl_object_point(start: vec3<f32>, dir: vec3<f32>, reach: f32, s: f32) -> vec3<f32> {
    return start + dir * (reach * s / max(1.0 - s, 1e-4));
}

// How far past what the pictures show in its direction the ray's point at `s` lies (below 0: in
// front of it). Where they show the sky, never past it.
fn bl_object_gap(layer: i32, start: vec3<f32>, dir: vec3<f32>, reach: f32, s: f32) -> f32 {
    if (s >= 1.0) {
        let shown = bl_object_seen(layer, dir).far;
        return select(1.0, -1.0, shown >= SKY_DISTANCE * 0.5);
    }
    let p = bl_object_point(start, dir, reach, s);
    let far = length(p);
    let shown = bl_object_seen(layer, p / max(far, 1e-6)).far;
    if (shown >= SKY_DISTANCE * 0.5) {
        return -1.0;
    }
    return far - shown;
}

// What a ray from `start` along `dir` that went behind an outline and met nothing past it shows,
// `seen` being the surface the pictures show just in front of that outline (in the direction of
// `at`, a point of the ray `step` back from where it went behind). The middle cannot see where the
// ray meets that surface behind the outline, so it is guessed: the surface taken as flat through
// what the pictures show there and at two points beside it (one further back along the ray, one
// across it), the ray met with that plane, and the colour there carried on from the three as it
// changes across them. Where the three are not one surface, or the ray does not meet the plane
// ahead, `seen`'s own colour.
fn bl_object_hidden(layer: i32, start: vec3<f32>, dir: vec3<f32>, at: vec3<f32>, step: f32, seen: ObjectSeen) -> vec3<f32> {
    let d0 = at / max(length(at), 1e-6);
    let back = at - dir * step;
    let d1 = back / max(length(back), 1e-6);
    let side = normalize(cross(d0, dir) + vec3<f32>(1e-6, 0.0, 0.0));
    let aside = at + side * (3.54 * 3.0 / f32(textureDimensions(reflection_maps, 0).x)) * length(at);
    let d2 = aside / max(length(aside), 1e-6);
    let s1 = bl_object_seen(layer, d1);
    let s2 = bl_object_seen(layer, d2);
    let apart = bl_object_apart(f32(textureDimensions(reflection_maps, 0).x));
    // Beside points of another surface (a nearer one in front, or one much further off) or of the
    // sky are not on that surface.
    let others = vec2<f32>(s1.far, s2.far);
    if (any(others * apart < vec2<f32>(seen.far)) || any(others > vec2<f32>(seen.far * apart * apart * apart))) {
        return seen.color;
    }
    let x0 = d0 * seen.far;
    let e1 = d1 * s1.far - x0;
    let e2 = d2 * s2.far - x0;
    let normal = cross(e1, e2);
    let facing = dot(dir, normal);
    if (abs(facing) < 1e-6 * max(dot(normal, normal), 1e-12)) {
        return seen.color;
    }
    let t = dot(x0 - start, normal) / facing;
    if (t <= 0.0) {
        return seen.color;
    }
    // Where the ray meets the plane, in steps of e1 and e2 from x0 (as far as eight of them).
    let r = start + dir * t - x0;
    let a = dot(e1, e1);
    let b = dot(e1, e2);
    let c = dot(e2, e2);
    let det = a * c - b * b;
    if (det <= 1e-12 * a * c) {
        return seen.color;
    }
    let u = clamp((c * dot(r, e1) - b * dot(r, e2)) / det, -8.0, 8.0);
    let v = clamp((a * dot(r, e2) - b * dot(r, e1)) / det, -8.0, 8.0);
    return max(seen.color + (s1.color - seen.color) * u + (s2.color - seen.color) * v, vec3<f32>(0.0));
}

// How a reflected ray changes from a pixel to the next, across and down the screen: its start and
// its direction. Taken before any branch, as browsers refuse to ask for it inside one; all 0 where
// that is not known, and then outlines do not fade.
struct RaySpread {
    start_dx: vec3<f32>,
    start_dy: vec3<f32>,
    dir_dx: vec3<f32>,
    dir_dy: vec3<f32>,
};

fn bl_ray_spread(pos: vec3<f32>, dir: vec3<f32>) -> RaySpread {
    return RaySpread(dpdx(pos), dpdy(pos), dpdx(dir), dpdy(dir));
}

// What an object's own pictures show a point `pos` of its surface looking along `dir` (unit
// length), as rough as `roughness`, for an item whose look's x (`look`) carries its place plus 1
// among the frame's Object Reflections above bit 10; w 0 for an item that has none, else 1 plus how
// far along the ray it met what it shows (SKY_DISTANCE where it met nothing). The ray is
// walked from the point through the pictures' distances until it goes from in front of what they
// show to behind it, then the step is halved down to where it meets it, and the pictures are read
// in the direction of that point from their middle, so what stands beside the object shows at its
// own place and size. A ray that only passes behind something's outline (where the distances jump,
// so the halvings do not close the gap) goes on. One that meets nothing, having passed behind an
// outline with a surface past it, goes on to what the middle cannot see: it shows a guess of that
// surface (the floor behind a cube) where the ray would meet it (bl_object_hidden). One that meets nothing
// otherwise reads the pictures along its own direction where they show something far off, and
// shows `beyond` (the sky's reflection) where they show something near or the sky.
fn bl_object_reflected(look: u32, pos: vec3<f32>, dir: vec3<f32>, roughness: f32, beyond: vec3<f32>, spread: RaySpread) -> vec4<f32> {
    let slot = (look >> 10u) & 15u;
    if (slot == 0u || slot > min(u32(globals.object_reflections.x), MAX_OBJECT_REFLECTIONS)) {
        return vec4<f32>(0.0);
    }
    let at = globals.object_reflection_at[slot - 1u];
    let layer = i32(at.w);
    let reach = max(globals.object_reflection_reach[slot - 1u].x, 0.01);
    let start = pos - at.xyz;
    let shown = bl_object_trace(layer, start, dir, reach, roughness, beyond);
    // A pixel's ray meets a shape or passes its outline, a yes or no; so where it met one within
    // OBJECT_OUTLINE_FADE pixels of its outline, the shape fades into what the pictures show just
    // past it (near enough to what the next pixel's ray meets there, for so thin a line).
    let off = bl_object_outline(layer, start, dir, shown.w - 1.0, spread);
    if (off.z >= 1.0) {
        return shown;
    }
    let ray = shown.w - 1.0;
    let past = start + dir * ray + (spread.start_dx + spread.dir_dx * ray) * off.x + (spread.start_dy + spread.dir_dy * ray) * off.y;
    let seen = bl_object_seen(layer, past / max(length(past), 1e-6));
    let behind = select(seen.color, beyond, seen.far >= SKY_DISTANCE * 0.5);
    return vec4<f32>(mix(behind, shown.rgb, off.z), shown.w);
}

// Whether the outline of what a ray met `met` along it lies within OBJECT_OUTLINE_FADE pixels, as
// the pictures show it: xy the step in pixels (across or down) past it, z how far off it is, as a
// share of that step (1 when it is further, or the ray met nothing).
fn bl_object_outline(layer: i32, start: vec3<f32>, dir: vec3<f32>, met: f32, spread: RaySpread) -> vec3<f32> {
    var nearest = vec3<f32>(0.0, 0.0, 1.0);
    if (met <= 0.0 || met >= SKY_DISTANCE) {
        return nearest;
    }
    let p = start + dir * met;
    let px = spread.start_dx + spread.dir_dx * met;
    let py = spread.start_dy + spread.dir_dy * met;
    let size = i32(textureDimensions(reflection_maps, 0).x);
    let apart = bl_object_apart(f32(size));
    let at = bl_octahedral(p / max(length(p), 1e-6)) * f32(size);
    for (var k = 0u; k < 4u; k = k + 1u) {
        let sign = 1.0 - 2.0 * f32(k & 1u);
        let step = select(vec2<f32>(0.0, sign), vec2<f32>(sign, 0.0), k < 2u);
        let toward = (px * step.x + py * step.y) * OBJECT_OUTLINE_FADE;
        // Most points are nowhere near an outline: one texel, a little further out, tells.
        let q = p + toward;
        let far = max(length(q), 1e-6);
        let out = bl_octahedral(q / far) * f32(size);
        let texel = bl_object_texel(layer, vec2<i32>(floor(out + 0.75 * (out - at) / max(length(out - at), 1e-4))), size);
        if (bl_object_unpack_far(texel.a).x <= far * apart || !bl_object_past(layer, q, apart)) {
            continue;
        }
        var lo = 0.0;
        var hi = 1.0;
        for (var h = 0u; h < 4u; h = h + 1u) {
            let mid = (lo + hi) * 0.5;
            if (bl_object_past(layer, p + toward * mid, apart)) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let off = (lo + hi) * 0.5;
        if (off < nearest.z) {
            nearest = vec3<f32>(step * OBJECT_OUTLINE_FADE, off);
        }
    }
    return nearest;
}

// Whether the pictures show something much further off than the point `p` (from their middle) in
// its direction: it lies past the outline of the surface beside it.
fn bl_object_past(layer: i32, p: vec3<f32>, apart: f32) -> bool {
    let far = length(p);
    return bl_object_seen(layer, p / max(far, 1e-6)).far > far * apart;
}

// What `bl_object_reflected` shows along one ray from `start` (measured from the pictures' middle),
// of the pictures in `layer` of an object of size `reach`.
fn bl_object_trace(layer: i32, start: vec3<f32>, dir: vec3<f32>, reach: f32, roughness: f32, beyond: vec3<f32>) -> vec4<f32> {
    var seen_dir = dir;
    var met = SKY_DISTANCE;
    var before = bl_object_gap(layer, start, dir, reach, 0.0);
    var s_before = 0.0;
    // Where the ray first passed behind an outline with a surface past it (not the sky): a
    // direction just in front of that surface.
    var hidden_dir = dir;
    var hidden_at = vec3<f32>(0.0);
    var hidden_step = 0.0;
    var hidden = false;
    var passed = false;
    // A point already at or past what the pictures show from the middle (where the object touches
    // the floor, or something stands into it) sees that at once.
    let first = OBJECT_STEPS * u32(before >= 0.0) + 1u;
    if (before >= 0.0) {
        seen_dir = start / max(length(start), 1e-6);
        met = 0.0;
    }
    for (var k = first; k <= OBJECT_STEPS; k = k + 1u) {
        let s = f32(k) / f32(OBJECT_STEPS);
        let gap = bl_object_gap(layer, start, dir, reach, s);
        if (before < 0.0 && gap >= 0.0) {
            var lo = s_before;
            var hi = s;
            var gap_lo = before;
            var gap_hi = gap;
            for (var h = 0u; h < OBJECT_HALVINGS; h = h + 1u) {
                let mid = (lo + hi) * 0.5;
                let g = bl_object_gap(layer, start, dir, reach, mid);
                if (g >= 0.0) {
                    hi = mid;
                    gap_hi = g;
                } else {
                    lo = mid;
                    gap_lo = g;
                }
            }
            // Met where the gap closes as the step is halved, as it does where the ray goes
            // through a surface; where the distances jump (the ray went behind an outline seen
            // from the middle) it stays as wide however small the step, and the ray goes on.
            let closed = abs(gap_hi - gap_lo) <= abs(gap - before) * (16.0 / f32(1u << OBJECT_HALVINGS)) + 0.001 * reach;
            if (closed) {
                let p = bl_object_point(start, dir, reach, min(hi, 0.9999));
                seen_dir = p / max(length(p), 1e-6);
                met = distance(p, start);
                break;
            }
            if (!passed) {
                passed = true;
                let p = bl_object_point(start, dir, reach, min(lo, 0.9999));
                let far = max(length(p), 1e-6);
                if (bl_object_seen(layer, p / far).far < SKY_DISTANCE * 0.5) {
                    // A few texels back along the ray from where it went behind, clear of the
                    // outline's own blended texels.
                    let across = max(length(cross(dir, p / far)), 0.05);
                    let texel = 3.54 / f32(textureDimensions(reflection_maps, 0).x);
                    hidden_step = 3.0 * texel * far / across;
                    hidden_at = p - dir * hidden_step;
                    hidden_dir = hidden_at / max(length(hidden_at), 1e-6);
                    hidden = true;
                }
            }
        }
        before = gap;
        s_before = s;
    }
    if (met >= SKY_DISTANCE && hidden) {
        seen_dir = hidden_dir;
    }
    var sharp = bl_object_seen(layer, seen_dir);
    if (met >= SKY_DISTANCE && hidden) {
        sharp.color = bl_object_hidden(layer, start, dir, hidden_at, hidden_step, sharp);
    }
    // Rough surfaces read the blurred levels; the sharpest reads the texels as above.
    let lod = roughness * globals.reflections.y;
    let blurred = textureSampleLevel(reflection_maps, reflection_sampler, bl_octahedral(seen_dir), layer, lod).rgb;
    let color = mix(sharp.color, blurred, clamp(lod, 0.0, 1.0));
    if (met >= SKY_DISTANCE && !hidden) {
        // Met nothing: what the pictures show along the ray's direction is right only where it
        // lies far off (the further, the less the step from the middle to the point moves it);
        // what stands near in that direction the ray passes by, and `beyond` shows. Where they
        // show the sky, a smooth surface shows `beyond` too (the sky's reflection along the ray
        // itself, without the pictures' texels, whose outlines blend in the colour of what stood
        // there), a rough one the pictures' blurred sky, as drawn.
        let sky = sharp.far >= SKY_DISTANCE * 0.5;
        let ahead = select(beyond, mix(beyond, blurred, clamp(lod, 0.0, 1.0)), sky);
        let far = smoothstep(2.0 * reach, 8.0 * reach, sharp.far) * f32(!sky);
        return vec4<f32>(mix(ahead, color, far), 1.0 + met);
    }
    return vec4<f32>(color, 1.0 + met);
}

fn bl_joint(index: u32) -> mat4x4<f32> {
    let x = i32((index % 256u) * 4u);
    let y = i32(index / 256u);
    return mat4x4<f32>(
        textureLoad(joints, vec2<i32>(x, y), 0),
        textureLoad(joints, vec2<i32>(x + 1, y), 0),
        textureLoad(joints, vec2<i32>(x + 2, y), 0),
        textureLoad(joints, vec2<i32>(x + 3, y), 0),
    );
}

// How far the wind moves a point `world` (already placed) of an item placed by `model`, whose
// instance's skin.y is minus its sway: along X and Z, more the higher the point stands above the
// item's origin (along the item's up axis), back and forth at a pace set by where the item stands,
// so neighbours do not move together. Nothing at time 0, so still pictures show it at rest.
fn bl_sway(model: mat4x4<f32>, world: vec3<f32>, skin: vec4<f32>, time: f32) -> vec3<f32> {
    if (skin.y >= 0.0) {
        return vec3<f32>(0.0);
    }
    let up = model[1].xyz;
    let reach = max(dot(world - model[3].xyz, normalize(up)), 0.0);
    let phase = dot(model[3].xyz, vec3<f32>(0.37, 0.0, 0.71));
    let wave = vec2<f32>(
        sin(time * 1.9 + phase) + 0.35 * sin(time * 4.7 + phase * 1.3) - sin(phase) - 0.35 * sin(phase * 1.3),
        sin(time * 1.4 + phase * 0.8) - sin(phase * 0.8)
    );
    return vec3<f32>(wave.x, 0.0, wave.y * 0.6) * (-skin.y) * reach * 0.5;
}

// Where a vertex's skin puts it in its model: its four joints' matrices by its weights, from the
// item's first matrix `skin.x`; the identity for an item that is not skinned (`skin.y` 0).
fn bl_skin(joint: vec4<u32>, weight: vec4<f32>, skin: vec4<f32>) -> mat4x4<f32> {
    if (skin.y < 0.5) {
        return mat4x4<f32>(vec4<f32>(1.0, 0.0, 0.0, 0.0), vec4<f32>(0.0, 1.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 1.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0));
    }
    let first = u32(skin.x);
    return bl_joint(first + joint.x) * weight.x + bl_joint(first + joint.y) * weight.y
        + bl_joint(first + joint.z) * weight.z + bl_joint(first + joint.w) * weight.w;
}

// The sky's colour in direction `dir` (unit length): from the horizon up to the top, or down to the
// ground. Drawn behind the scene and seen in reflections.
fn bl_sky(dir: vec3<f32>) -> vec3<f32> {
    if (globals.sky_view.x > 0.5) {
        return bl_sky_image(dir, 0.0);
    }
    if (dir.y >= 0.0) {
        return mix(globals.sky_horizon.rgb, globals.sky_zenith.rgb, pow(dir.y, 0.6));
    }
    return mix(globals.sky_horizon.rgb, globals.sky_ground.rgb, pow(-dir.y, 0.4));
}

// How much a model matrix scales along the object's own axes.
fn bl_object_scale(model: mat4x4<f32>) -> vec3<f32> {
    return vec3<f32>(length(model[0].xyz), length(model[1].xyz), length(model[2].xyz));
}

// How a model matrix turns, in degrees about X, Y and Z, turned in that order as a Transform keeps
// its rotation (the matrix is Rx * Ry * Rz times the scale).
fn bl_object_rotation(model: mat4x4<f32>) -> vec3<f32> {
    let s = max(bl_object_scale(model), vec3<f32>(1e-12));
    let x = model[0].xyz / s.x;
    let y = model[1].xyz / s.y;
    let z = model[2].xyz / s.z;
    // Row 0 of the third column is sin(Y).
    let sin_y = clamp(z.x, -1.0, 1.0);
    let turn_y = asin(sin_y);
    var turn_x = atan2(-z.y, z.z);
    var turn_z = atan2(-y.x, x.x);
    if (abs(sin_y) > 0.99999) {
        // Y a quarter turn: X and Z turn about the same axis, so Z takes none of it.
        turn_x = atan2(y.z, y.y);
        turn_z = 0.0;
    }
    return degrees(vec3<f32>(turn_x, turn_y, turn_z));
}

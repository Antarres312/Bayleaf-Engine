//! An example plugin (`docs/plugins.md`) for what a terrain needs of the plugin API: a Ground Patch
//! is a square of ground shaped by a height map, a binary project file the plugin reads and writes
//! (16-bit heights, little-endian). Its geometry is a mesh the views draw and a height field physics
//! collides with. The Raise Ground tool raises it where the pointer meets its surface, writing the
//! map; Make Ground Patch, Plant Markers and Clear Markers make and take away objects (each one undo
//! step); a Patch Marker is a small pyramid with a mesh and a triangle collider. Sculpt Ground
//! raises every patch a stroke reaches and keeps their maps in memory until the scene is saved,
//! as a terrain's brush does over the tiles beside each other. Ground Posts stand on a patch's
//! ground, many on one object, and collide as upright cylinders, as a terrain's scattered trunks do.
//!
//! A patch is meant to stand unturned and unscaled at the top of the scene: the brush works out
//! where it is from the patch's position alone.

use bayleaf_plugin_api::geometry::{Collider, Mesh, Upright};
use bayleaf_plugin_api::ui::{Draw, Phase, ToolEvent};
use bayleaf_plugin_api::{Component, Ctx, Geometry, NewObject, Object, Plugin, Transform, Value, json};
use serde::{Deserialize, Serialize};

/// The folder raised patches' height maps are written in.
const MAPS: &str = "ground";

/// A square of ground `size` metres across, `samples` heights a side from its map, the highest
/// `height` metres up, drawn with `material` (a `.bmaterial` of the project), or `color` without.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Patch {
    pub size: f64,
    pub height: f64,
    pub samples: u32,
    pub map: String,
    pub material: String,
    pub color: [f32; 4],
}

impl Default for Patch {
    fn default() -> Self {
        Self { size: 8.0, height: 2.0, samples: 17, map: String::new(), material: String::new(), color: [0.35, 0.55, 0.3, 1.0] }
    }
}

impl Component for Patch {
    const NAME: &'static str = "patch";
}

/// A pyramid `size` across and tall, planted on the patch `patch`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Marker {
    pub patch: String,
    pub size: f64,
}

impl Default for Marker {
    fn default() -> Self {
        Self { patch: String::new(), size: 0.5 }
    }
}

impl Component for Marker {
    const NAME: &'static str = "marker";
}

/// Square posts standing on a patch's ground: each on its foot in `feet` (x, y and z in the
/// object's own space), `radius` from its middle to its side and `height` tall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Posts {
    pub feet: Vec<[f32; 3]>,
    pub radius: f64,
    pub height: f64,
}

impl Default for Posts {
    fn default() -> Self {
        Self { feet: Vec::new(), radius: 0.2, height: 2.0 }
    }
}

impl Component for Posts {
    const NAME: &'static str = "posts";
}

/// Most posts one object has.
const MAX_POSTS: usize = 50_000;

/// The patch's heights, each 0 to 65535: read from its map, or flat without one.
fn heights(ctx: &mut Ctx<'_>, patch: &Patch) -> Result<Vec<u16>, String> {
    let count = patch.samples as usize * patch.samples as usize;
    if patch.map.is_empty() {
        return Ok(vec![0; count]);
    }
    let bytes = ctx.read_file(&patch.map)?;
    if bytes.len() != count * 2 {
        return Err(format!("{} holds {} bytes; a patch of {} samples a side takes {}", patch.map, bytes.len(), patch.samples, count * 2));
    }
    Ok(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
}

/// The bytes of a height map.
fn bytes(heights: &[u16]) -> Vec<u8> {
    heights.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// The height (0 to 1) of the patch at `x`, `z` in its own space, between its samples.
fn height_at(patch: &Patch, heights: &[u16], x: f64, z: f64) -> f64 {
    let n = patch.samples as usize;
    let last = (n - 1) as f64;
    let (u, v) = (((x / patch.size + 0.5) * last).clamp(0.0, last), ((z / patch.size + 0.5) * last).clamp(0.0, last));
    let (i, j) = ((u.floor() as usize).min(n - 2), (v.floor() as usize).min(n - 2));
    let (fu, fv) = (u - i as f64, v - j as f64);
    let at = |i: usize, j: usize| f64::from(heights.get(j * n + i).copied().unwrap_or(0)) / 65535.0;
    let near = at(i, j) * (1.0 - fu) + at(i + 1, j) * fu;
    let far = at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu;
    near * (1.0 - fv) + far * fv
}

/// A patch's mesh (a grid of its samples) and height field.
fn patch_geometry(ctx: &mut Ctx<'_>, object: Object) -> Result<Geometry, String> {
    let patch = ctx.get::<Patch>(object).cloned().ok_or("the object has no Ground Patch")?;
    let heights = heights(ctx, &patch)?;
    let n = patch.samples;
    let last = (n - 1) as f32;
    let (size, tall) = (patch.size as f32, patch.height as f32);
    let mut mesh = Mesh { material: patch.material.clone(), color: patch.color, roughness: 0.9, ..Mesh::default() };
    for j in 0..n {
        for i in 0..n {
            let h = f32::from(heights[(j * n + i) as usize]) / 65535.0;
            let (u, v) = (i as f32 / last, j as f32 / last);
            mesh.positions.push([(u - 0.5) * size, h * tall, (v - 0.5) * size]);
            mesh.uvs.push([u, v]);
        }
    }
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = j * n + i;
            let (b, c) = (a + 1, a + n);
            // Counter-clockwise seen from above.
            mesh.indices.extend_from_slice(&[a, c, b, b, c, c + 1]);
        }
    }
    let collider =
        Collider::Heights { heights: heights.iter().map(|h| f32::from(*h) / 65535.0).collect(), samples: n, size: [size, tall, size], holes: Vec::new() };
    Ok(Geometry { mesh: Some(mesh), collider: Some(collider) })
}

/// A marker's pyramid: a mesh and the same triangles to collide with.
fn marker_geometry(ctx: &mut Ctx<'_>, object: Object) -> Result<Geometry, String> {
    let marker = ctx.get::<Marker>(object).cloned().ok_or("the object has no Patch Marker")?;
    let s = (marker.size * 0.5) as f32;
    let positions = vec![[-s, 0.0, -s], [s, 0.0, -s], [s, 0.0, s], [-s, 0.0, s], [0.0, 2.0 * s, 0.0]];
    let indices = vec![1, 0, 4, 2, 1, 4, 3, 2, 4, 0, 3, 4, 0, 1, 2, 0, 2, 3];
    let mesh = Mesh { positions: positions.clone(), indices: indices.clone(), color: [0.9, 0.3, 0.2, 1.0], ..Mesh::default() };
    Ok(Geometry { mesh: Some(mesh), collider: Some(Collider::Triangles { positions, indices }) })
}

/// The posts' boxes, and an upright cylinder for each to collide with.
fn posts_geometry(ctx: &mut Ctx<'_>, object: Object) -> Result<Geometry, String> {
    let posts = ctx.get::<Posts>(object).cloned().ok_or("the object has no Ground Posts")?;
    let feet = &posts.feet;
    if feet.is_empty() {
        return Ok(Geometry::default());
    }
    let (r, h) = (posts.radius as f32, posts.height as f32);
    let mut mesh = Mesh { color: [0.45, 0.3, 0.2, 1.0], roughness: 0.8, ..Mesh::default() };
    for foot in feet {
        let base = mesh.positions.len() as u32;
        // Its corners, turning the same way round, each at its foot and at its top.
        for (dx, dz) in [(-r, -r), (r, -r), (r, r), (-r, r)] {
            mesh.positions.push([foot[0] + dx, foot[1], foot[2] + dz]);
            mesh.positions.push([foot[0] + dx, foot[1] + h, foot[2] + dz]);
        }
        for k in 0..4 {
            let (low, high, next_low, next_high) = (base + 2 * k, base + 2 * k + 1, base + 2 * ((k + 1) % 4), base + 2 * ((k + 1) % 4) + 1);
            mesh.indices.extend_from_slice(&[low, high, next_low, next_low, high, next_high]);
        }
        mesh.indices.extend_from_slice(&[base + 1, base + 7, base + 5, base + 1, base + 5, base + 3]);
    }
    let collider = Collider::Uprights(feet.iter().map(|foot| Upright { foot: *foot, radius: r, height: h }).collect());
    Ok(Geometry { mesh: Some(mesh), collider: Some(collider) })
}

fn object(params: &Value, key: &str) -> Result<Object, String> {
    params[key].as_str().and_then(|h| Object::parse_hex(h).ok()).ok_or_else(|| format!("give {key}: an object"))
}

/// `{name?, size?, height?, samples?, map?, at?: [x, y, z]}`: makes a Ground Patch, flat or shaped
/// by an existing height map.
fn make(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let mut patch = Patch::default();
    if let Some(size) = params["size"].as_f64() {
        patch.size = size.clamp(0.5, 1000.0);
    }
    if let Some(height) = params["height"].as_f64() {
        patch.height = height.clamp(0.01, 1000.0);
    }
    if let Some(samples) = params["samples"].as_u64() {
        patch.samples = samples.clamp(2, 257) as u32;
    }
    if let Some(map) = params["map"].as_str() {
        patch.map = map.to_owned();
        heights(ctx, &patch)?;
    }
    let mut at = Transform::default();
    if let Some(position) = params["at"].as_array() {
        for (axis, value) in position.iter().take(3).enumerate() {
            at.position[axis] = value.as_f64().filter(|v| v.is_finite()).ok_or("at takes three numbers")?;
        }
    }
    let name = params["name"].as_str().unwrap_or("Ground Patch");
    let id = ctx.spawn(NewObject::named(name).at(at).with(patch))?;
    Ok(json!({ "id": id }))
}

/// The patch a tool's event is over, with where it meets it in the patch's own space.
fn under(ctx: &mut Ctx<'_>, event: &ToolEvent) -> Option<(Object, Patch, [f64; 3])> {
    let surface = event.surface?;
    let object = surface.object?;
    let patch = ctx.get::<Patch>(object).cloned()?;
    let at = ctx.transform(object)?.position;
    Some((object, patch, [surface.point[0] - at[0], surface.point[1] - at[1], surface.point[2] - at[2]]))
}

/// The Raise Ground tool: a press or a drag over a patch raises its samples within the radius,
/// most in the middle, and writes its height map (`ground/<id>.heights` the first time); hovering
/// draws the brush where the pointer meets the scene, facing the way the surface does there.
fn raise(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let event = ToolEvent::of(params)?;
    let radius = event.options.get("radius").and_then(Value::as_f64).unwrap_or(2.0).max(0.1);
    let amount = event.options.get("amount").and_then(Value::as_f64).unwrap_or(0.1).clamp(-1.0, 1.0);
    let Some(surface) = event.surface else { return Ok(json!({ "raised": 0, "draw": [] })) };
    let mut raised = 0;
    if matches!(event.phase, Phase::Press | Phase::Drag)
        && let Some((object, mut patch, local)) = under(ctx, &event)
    {
        let mut heights = heights(ctx, &patch)?;
        raised = brush(&patch, &mut heights, [local[0], local[2]], radius, amount);
        name_map(ctx, object, &mut patch);
        ctx.write_file(&patch.map, &bytes(&heights))?;
        ctx.rebuild(object);
    }
    let color = if under(ctx, &event).is_some() { [0.95, 0.8, 0.3, 1.0] } else { [0.6, 0.6, 0.6, 1.0] };
    let draw = Draw::new().wire_circle(surface.point, surface.normal, radius, color).arrow(
        surface.point,
        [surface.point[0] + surface.normal[0], surface.point[1] + surface.normal[1], surface.point[2] + surface.normal[2]],
        color,
    );
    Ok(json!({ "raised": raised, "draw": draw.done() }))
}

/// Raises the samples of `patch` within `radius` of `at` (in its own space) by `amount` of its
/// height, most in the middle; answers how many it reached.
fn brush(patch: &Patch, heights: &mut [u16], at: [f64; 2], radius: f64, amount: f64) -> usize {
    let n = patch.samples as usize;
    let last = (n - 1) as f64;
    let mut raised = 0;
    for j in 0..n {
        for i in 0..n {
            let (x, z) = ((i as f64 / last - 0.5) * patch.size, (j as f64 / last - 0.5) * patch.size);
            let distance = ((x - at[0]).powi(2) + (z - at[1]).powi(2)).sqrt();
            if distance < radius {
                let h = &mut heights[j * n + i];
                let change = amount * (1.0 - distance / radius) * 65535.0;
                *h = (f64::from(*h) + change).round().clamp(0.0, 65535.0) as u16;
                raised += 1;
            }
        }
    }
    raised
}

/// Gives a patch without a height map its own (`ground/<id>.heights`).
fn name_map(ctx: &mut Ctx<'_>, object: Object, patch: &mut Patch) {
    if patch.map.is_empty() {
        patch.map = format!("{MAPS}/{}.heights", object.to_hex());
        if let Some(own) = ctx.get_mut::<Patch>(object) {
            own.map.clone_from(&patch.map);
        }
    }
}

/// Most points one Sculpt Ground call takes.
const MAX_POINTS: usize = 4096;

/// `{points: [[x, z]], radius?, amount?}`: raises every Ground Patch the brush reaches at each
/// point in turn (world coordinates), keeping the height maps it changes in memory until the scene
/// is saved; one undo step, which a stroke's later calls join.
fn sculpt(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let radius = params.get("radius").map_or(Some(2.0), Value::as_f64).filter(|r| r.is_finite()).ok_or("radius is a number")?.clamp(0.1, 100.0);
    let amount = params.get("amount").map_or(Some(0.1), Value::as_f64).filter(|a| a.is_finite()).ok_or("amount is a number")?.clamp(-1.0, 1.0);
    let points = points(params)?;
    let mut reached = Vec::new();
    for object in ctx.objects::<Patch>() {
        let Some(mut patch) = ctx.get::<Patch>(object).cloned() else { continue };
        let at = ctx.transform(object).map_or([0.0; 3], |t| t.position);
        let reach = patch.size / 2.0 + radius;
        let near: Vec<[f64; 2]> = points.iter().map(|p| [p[0] - at[0], p[1] - at[2]]).filter(|p| p[0].abs() < reach && p[1].abs() < reach).collect();
        if near.is_empty() {
            continue;
        }
        let mut heights = heights(ctx, &patch)?;
        let raised: usize = near.iter().map(|p| brush(&patch, &mut heights, *p, radius, amount)).sum();
        if raised == 0 {
            continue;
        }
        name_map(ctx, object, &mut patch);
        ctx.keep_file(&patch.map, &bytes(&heights))?;
        ctx.rebuild(object);
        reached.push(object.to_hex());
    }
    Ok(json!({ "patches": reached }))
}

/// The `points` a command is given: `[[x, z]]`, at most [`MAX_POINTS`].
fn points(params: &Value) -> Result<Vec<[f64; 2]>, String> {
    let given = params["points"].as_array().ok_or("give points: [[x, z]]")?;
    if given.len() > MAX_POINTS {
        return Err(format!("give at most {MAX_POINTS} points"));
    }
    let point =
        |p: &Value| p.as_array().filter(|p| p.len() == 2).and_then(|p| Some([p[0].as_f64()?, p[1].as_f64()?])).filter(|p| p.iter().all(|n| n.is_finite()));
    given.iter().map(point).collect::<Option<_>>().ok_or_else(|| "each point is [x, z], two numbers".to_owned())
}

/// `{id, points: [[x, z]], radius?, height?}`: plants Ground Posts on the patch, one at each point
/// (in its own space) standing on its ground; answers how many it has.
fn post(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let id = object(params, "id")?;
    let patch = ctx.get::<Patch>(id).cloned().ok_or("the object has no Ground Patch")?;
    let points = points(params)?;
    let heights = heights(ctx, &patch)?;
    let mut posts = ctx.get::<Posts>(id).cloned().unwrap_or_default();
    let number = |key: &str, low: f64, high: f64| -> Result<Option<f64>, String> {
        params.get(key).map(|v| v.as_f64().filter(|n| n.is_finite()).map(|n| n.clamp(low, high)).ok_or(format!("{key} is a number"))).transpose()
    };
    if let Some(radius) = number("radius", 0.01, 10.0)? {
        posts.radius = radius;
    }
    if let Some(height) = number("height", 0.01, 100.0)? {
        posts.height = height;
    }
    if posts.feet.len() + points.len() > MAX_POSTS {
        return Err(format!("a patch has at most {MAX_POSTS} posts"));
    }
    for [x, z] in points {
        let y = height_at(&patch, &heights, x, z) * patch.height;
        posts.feet.push([x as f32, y as f32, z as f32]);
    }
    let count = posts.feet.len();
    match ctx.get_mut::<Posts>(id) {
        Some(own) => *own = posts,
        None => {
            ctx.add(id, posts);
        }
    }
    Ok(json!({ "posts": count }))
}

/// `{id, at: [x, z]}`: the patch's height, in metres above it, at `x`, `z` in its own space.
fn sample(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let id = object(params, "id")?;
    let patch = ctx.get::<Patch>(id).cloned().ok_or("the object has no Ground Patch")?;
    let at = params["at"].as_array().filter(|a| a.len() == 2).and_then(|a| Some([a[0].as_f64()?, a[1].as_f64()?])).ok_or("give at: [x, z]")?;
    let heights = heights(ctx, &patch)?;
    Ok(json!({ "height": height_at(&patch, &heights, at[0], at[1]) * patch.height }))
}

/// `{id, count}`: plants `count` Patch Markers on the patch, on its ground along its diagonal, as
/// its children.
fn plant(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let id = object(params, "id")?;
    let count = params["count"].as_u64().filter(|c| (1..=100).contains(c)).ok_or("give count: 1 to 100 markers")?;
    let patch = ctx.get::<Patch>(id).cloned().ok_or("the object has no Ground Patch")?;
    let heights = heights(ctx, &patch)?;
    let mut made = Vec::new();
    for k in 1..=count {
        let along = (k as f64 / (count + 1) as f64 - 0.5) * patch.size;
        let y = height_at(&patch, &heights, along, along) * patch.height;
        let at = Transform { position: [along, y, along], ..Transform::default() };
        let marker = Marker { patch: id.to_hex(), size: 0.5 };
        made.push(ctx.spawn(NewObject::named(format!("Marker {k}")).under(id).at(at).with(marker))?);
    }
    Ok(json!({ "made": made }))
}

/// `{id}`: takes away every Patch Marker planted on the patch.
fn clear(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let id = object(params, "id")?.to_hex();
    let mut cleared = 0;
    for marker in ctx.objects::<Marker>() {
        if ctx.get::<Marker>(marker).is_some_and(|m| m.patch == id) {
            ctx.despawn(marker);
            cleared += 1;
        }
    }
    Ok(json!({ "cleared": cleared }))
}

pub fn plugin() -> Plugin {
    Plugin::new("example.ground")
        .component::<Patch>()
        .component::<Marker>()
        .component::<Posts>()
        .geometry::<Patch>(patch_geometry)
        .geometry::<Marker>(marker_geometry)
        .geometry::<Posts>(posts_geometry)
        .command(
            "make",
            "Make Ground Patch",
            "{name?, size?, height?, samples?, map?, at?: [x, y, z]}; returns {id}: a Ground Patch, flat or shaped by an existing height map",
            true,
            make,
        )
        .command(
            "raise",
            "Raise Ground",
            "a Scene view tool's event (bayleaf_plugin_api::ui::ToolEvent) with a surface: raises the Ground Patch the pointer meets and writes its height map",
            true,
            raise,
        )
        .command(
            "sculpt",
            "Sculpt Ground",
            "{points: [[x, z]], radius?, amount?}; returns {patches}: raises every Ground Patch the brush reaches at each point (world coordinates), keeping their height maps until the scene is saved",
            true,
            sculpt,
        )
        .command("sample", "Sample Ground Patch", "{id, at: [x, z]}; returns {height}: metres above the patch at x, z in its own space", false, sample)
        .command("plant", "Plant Markers", "{id, count}; returns {made}: Patch Markers on the patch's ground, as its children", true, plant)
        .command("clear", "Clear Markers", "{id}; returns {cleared}: takes away the patch's Patch Markers", true, clear)
        .command(
            "post",
            "Plant Posts",
            "{id, points: [[x, z]], radius?, height?}; returns {posts}: Ground Posts on the patch's ground at x, z in its own space, colliding as upright cylinders",
            true,
            post,
        )
}

bayleaf_plugin_api::export!(plugin);

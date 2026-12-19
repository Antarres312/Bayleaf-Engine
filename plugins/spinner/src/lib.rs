//! An example plugin (`docs/plugins.md`): the Spin component turns its object about an axis while
//! the game plays, and counts how far it turned. Its commands set the speed of objects, read speeds
//! from a project file and write them to one (when the person grants reading and writing the
//! project's files), fetch them from the network (when the person grants it and lists the host),
//! and count the spinners. It adds graph nodes to materials, visual scripts,
//! animation states and behaviour trees, and imports `.spins` files (lines of an object's id and a
//! speed) as the JSON map Load Spin Speeds reads.
//!
//! Its editor parts (`"ui"` in `plugin.json`): a card for Spin with its turns and a Reverse button,
//! a Spinners panel listing the scene's spinners with a button that sets every speed, and a Give
//! Spin tool that gives the objects the pointer clicks or drags over a Spin.

use bayleaf_plugin_api::net::Request;
use bayleaf_plugin_api::ui::{Draw, Phase, ToolEvent};
use bayleaf_plugin_api::{Compile, Component, Ctx, Import, Object, Plugin, Value, json};
use serde::{Deserialize, Serialize};

/// Turns its object `speed` degrees a second about `axis`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Spin {
    pub speed: f64,
    pub axis: String,
    pub turned: f64,
}

impl Default for Spin {
    fn default() -> Self {
        Self { speed: 90.0, axis: "y".to_owned(), turned: 0.0 }
    }
}

impl Component for Spin {
    const NAME: &'static str = "spin";
}

/// One change of speed in a Spin Plan: `after` seconds into play, `speed` about `axis`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    pub after: f64,
    pub speed: f64,
    pub axis: String,
}

impl Default for Step {
    fn default() -> Self {
        Self { after: 1.0, speed: 90.0, axis: "y".to_owned() }
    }
}

/// The speeds a Spin changes to over time (a list of records), the slowest and fastest it keeps to
/// (a pair), and the points its object passed (a long list of numbers, three each), for the field
/// types a terrain's layers, sizes and painted things need.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    pub steps: Vec<Step>,
    pub limits: [f64; 2],
    pub trail: Vec<[f64; 3]>,
}

impl Default for Plan {
    fn default() -> Self {
        Self { steps: Vec::new(), limits: [-720.0, 720.0], trail: Vec::new() }
    }
}

impl Component for Plan {
    const NAME: &'static str = "plan";
}

/// `{id}`: adds where the object stands to its plan's trail; returns {points}.
fn trace(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let object = id(params)?;
    let at = ctx.transform(object).ok_or("no such object")?.position;
    let plan = ctx.get_mut::<Plan>(object).ok_or("the object has no Spin Plan")?;
    plan.trail.push(at);
    Ok(json!({ "points": plan.trail.len() }))
}

/// `{id, at}`: the speed and axis the plan gives `at` seconds into play, kept within its limits.
fn planned(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let at = params["at"].as_f64().filter(|a| a.is_finite()).ok_or("give at: seconds into play")?;
    let plan = ctx.get::<Plan>(id(params)?).ok_or("the object has no Spin Plan")?;
    let step = plan.steps.iter().filter(|s| s.after <= at).max_by(|a, b| a.after.total_cmp(&b.after));
    let (speed, axis) = step.map_or((0.0, "y"), |s| (s.speed, s.axis.as_str()));
    Ok(json!({ "speed": speed.clamp(plan.limits[0], plan.limits[1]), "axis": axis, "points": plan.trail.len() }))
}

/// Each frame: every Spin turns its object, in place.
fn spin(ctx: &mut Ctx<'_>) {
    let dt = ctx.delta();
    ctx.each_moving::<Spin>(|_, spin, transform| {
        let step = spin.speed * dt;
        let axis = match spin.axis.as_str() {
            "x" => 0,
            "z" => 2,
            _ => 1,
        };
        transform.rotation[axis] = ((f64::from(transform.rotation[axis]) + step) % 360.0) as f32;
        spin.turned += step.abs();
    });
}

/// The objects a command's `ids` names.
fn ids(params: &Value) -> Result<Vec<Object>, String> {
    let list = params["ids"].as_array().ok_or("give ids: the objects, by id")?;
    list.iter().map(|id| id.as_str().and_then(|h| Object::parse_hex(h).ok()).ok_or_else(|| format!("{id} is not an object's id"))).collect()
}

fn speed_of(value: &Value) -> Result<f64, String> {
    value.as_f64().filter(|s| s.is_finite()).map(|s| s.clamp(-1440.0, 1440.0)).ok_or_else(|| format!("a speed is a number, not {value}"))
}

/// `{ids, speed}`: sets the speed of the Spins of these objects.
fn set_speed(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let speed = speed_of(&params["speed"])?;
    let mut changed = 0;
    for object in ids(params)? {
        let spin = ctx.get_mut::<Spin>(object).ok_or_else(|| format!("object {object} has no Spin"))?;
        spin.speed = speed;
        changed += 1;
    }
    Ok(json!({ "changed": changed }))
}

/// `{path}`: reads a JSON file of the project, a map of objects' ids to speeds, and sets them.
fn load_speeds(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let path = params["path"].as_str().ok_or("give path: a JSON file of the project")?;
    let bytes = ctx.read_file(path)?;
    let speeds: Value = bayleaf_plugin_api::serde_json::from_slice(&bytes).map_err(|e| format!("{path} is not JSON: {e}"))?;
    let speeds = speeds.as_object().ok_or_else(|| format!("{path} holds no map of ids to speeds"))?;
    let mut changed = 0;
    for (id, speed) in speeds {
        let object = Object::parse_hex(id).map_err(|_| format!("{id} is not an object's id"))?;
        let speed = speed_of(speed)?;
        if let Some(spin) = ctx.get_mut::<Spin>(object) {
            spin.speed = speed;
            changed += 1;
        }
    }
    ctx.log(format!("read {changed} speeds from {path}"));
    Ok(json!({ "changed": changed }))
}

/// `{path}`: writes the speeds of every Spin to a JSON file of the project, a map of objects' ids
/// to speeds, as Load Spin Speeds reads (needs writing the project's files).
fn save_speeds(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let path = params["path"].as_str().ok_or("give path: a JSON file of the project")?;
    let mut speeds = bayleaf_plugin_api::serde_json::Map::new();
    for object in ctx.objects::<Spin>() {
        if let Some(spin) = ctx.get::<Spin>(object) {
            speeds.insert(object.to_hex(), json!(spin.speed));
        }
    }
    let count = speeds.len();
    let text = bayleaf_plugin_api::serde_json::to_string_pretty(&Value::Object(speeds)).map_err(|e| e.to_string())?;
    ctx.write_file(path, text.as_bytes())?;
    Ok(json!({ "saved": count, "path": path }))
}

/// `{url}`: fetches a JSON map of objects' ids to speeds from the network (when the person grants
/// the plugin the network and lists the host) and sets them, as Load Spin Speeds does from a file.
fn fetch_speeds(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let url = params["url"].as_str().ok_or("give url: an http:// or https:// address")?;
    let answer = ctx.fetch(&Request::get(url).header("accept", "application/json"))?;
    if !answer.ok() {
        return Err(format!("{url} answered {}", answer.status));
    }
    let speeds: Value = bayleaf_plugin_api::serde_json::from_str(answer.text()?).map_err(|e| format!("{url} gave no JSON: {e}"))?;
    let speeds = speeds.as_object().ok_or_else(|| format!("{url} gave no map of ids to speeds"))?;
    let mut changed = 0;
    for (id, speed) in speeds {
        let object = Object::parse_hex(id).map_err(|_| format!("{id} is not an object's id"))?;
        let speed = speed_of(speed)?;
        if let Some(spin) = ctx.get_mut::<Spin>(object) {
            spin.speed = speed;
            changed += 1;
        }
    }
    Ok(json!({ "changed": changed }))
}

/// Imports a `.spins` file: each line an object's id and a speed (`#` starts a comment), written
/// beside it as `<name>.speeds.json`, each speed times the import's scale.
fn import_spins(ctx: &mut Ctx<'_>, import: &Import) -> Result<Value, String> {
    let bytes = ctx.read_file(&import.source)?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{} is not text", import.source))?;
    let scale = import.settings["scale"].as_f64().unwrap_or(1.0);
    let mut speeds = bayleaf_plugin_api::serde_json::Map::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(id), Some(speed), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(format!("{} line {}: give an object's id and a speed", import.source, n + 1));
        };
        let object = Object::parse_hex(id).map_err(|_| format!("{} line {}: {id} is not an object's id", import.source, n + 1))?;
        let speed: f64 = speed.parse().map_err(|_| format!("{} line {}: {speed} is not a number", import.source, n + 1))?;
        speeds.insert(object.to_hex(), json!(speed_of(&json!(speed * scale))?));
    }
    let out = import.beside(&format!("{}.speeds.json", import.stem()));
    let text = bayleaf_plugin_api::serde_json::to_string_pretty(&Value::Object(speeds.clone())).map_err(|e| e.to_string())?;
    ctx.write_file(&out, text.as_bytes())?;
    Ok(json!({ "speeds": speeds.len() }))
}

/// How many objects spin, and how far they turned in all.
fn count(ctx: &mut Ctx<'_>, _: &Value) -> Result<Value, String> {
    let objects = ctx.objects::<Spin>();
    let turned: f64 = objects.iter().filter_map(|o| ctx.get::<Spin>(*o).map(|s| s.turned)).sum();
    Ok(json!({ "spinners": objects.len(), "turned": turned }))
}

/// The object a command's `id` names.
fn id(params: &Value) -> Result<Object, String> {
    params["id"].as_str().and_then(|h| Object::parse_hex(h).ok()).ok_or_else(|| "give id: the object".to_owned())
}

/// `{id}`: what the Spin card shows besides its fields: how many turns it made.
fn describe(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let spin = ctx.get::<Spin>(id(params)?).ok_or("the object has no Spin")?;
    Ok(json!({ "turns": (spin.turned / 360.0 * 100.0).round() / 100.0 }))
}

/// `{id}`: turns the other way at the same speed.
fn reverse(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let spin = ctx.get_mut::<Spin>(id(params)?).ok_or("the object has no Spin")?;
    spin.speed = -spin.speed;
    Ok(json!({ "speed": spin.speed }))
}

/// What the Spinners panel shows: how many spin, how far in all, and each with its speed.
fn list(ctx: &mut Ctx<'_>, _: &Value) -> Result<Value, String> {
    let objects = ctx.objects::<Spin>();
    let mut items = Vec::new();
    let mut turned = 0.0;
    for object in &objects {
        if let Some(spin) = ctx.get::<Spin>(*object) {
            turned += spin.turned;
            items.push(json!({ "object": object.to_hex(), "text": format!("{} degrees a second about {}", spin.speed, spin.axis.to_uppercase()) }));
        }
    }
    Ok(json!({ "spinners": objects.len(), "turned": turned.round(), "objects": items }))
}

/// `{speed}`: gives every Spin this speed.
fn set_all(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let speed = speed_of(&params["speed"])?;
    let mut changed = 0;
    ctx.each::<Spin>(|_, spin| {
        spin.speed = speed;
        changed += 1;
    });
    Ok(json!({ "changed": changed }))
}

/// The Give Spin tool: a press or a drag over an object gives it a Spin at the tool's speed and
/// axis (or sets those of the Spin it has); hovering draws a circle on the object under the pointer.
fn give(ctx: &mut Ctx<'_>, params: &Value) -> Result<Value, String> {
    let event = ToolEvent::of(params)?;
    let Some(hit) = event.hit else { return Ok(json!({ "draw": [] })) };
    let speed = speed_of(event.options.get("speed").unwrap_or(&json!(90.0)))?;
    let axis = event.options.get("axis").and_then(Value::as_str).unwrap_or("y").to_owned();
    let mut given = false;
    if matches!(event.phase, Phase::Press | Phase::Drag)
        && let Some(object) = hit.object
    {
        given = match ctx.get_mut::<Spin>(object) {
            Some(spin) => {
                spin.speed = speed;
                spin.axis.clone_from(&axis);
                true
            }
            None => ctx.add(object, Spin { speed, axis, turned: 0.0 }),
        };
    }
    let color = if hit.object.is_some() { [1.0, 0.75, 0.2, 1.0] } else { [0.6, 0.6, 0.6, 1.0] };
    let draw = Draw::new().wire_circle(hit.point, [0.0, 1.0, 0.0], 0.6, color).point(hit.point, 6.0, color);
    Ok(json!({ "given": given, "draw": draw.done() }))
}

pub fn plugin() -> Plugin {
    Plugin::new("example.spinner")
        .component::<Spin>()
        .component::<Plan>()
        .command("trace", "Trace Spin Path", "{id}; returns {points}: adds where the object stands to its Spin Plan's trail", true, trace)
        .command("planned", "Planned Spin", "{id, at}; returns {speed, axis, points}: what the object's Spin Plan gives at seconds into play", false, planned)
        .system("spin", spin)
        .command("setSpeed", "Set Spin Speed", "{ids: [object id], speed: degrees a second}", true, set_speed)
        .command(
            "loadSpeeds",
            "Load Spin Speeds",
            "{path}: a JSON file of the project, a map of objects' ids to speeds (needs the project's files)",
            true,
            load_speeds,
        )
        .command(
            "saveSpeeds",
            "Save Spin Speeds",
            "{path}: writes every Spin's speed to a JSON file of the project, a map of objects' ids to speeds (needs writing the project's files)",
            false,
            save_speeds,
        )
        .command(
            "fetchSpeeds",
            "Fetch Spin Speeds",
            "{url}: fetches a JSON map of objects' ids to speeds from the network and sets them (needs the network, to a host the project lists)",
            true,
            fetch_speeds,
        )
        .command("count", "Count Spinners", "none; returns {spinners, turned}", false, count)
        .node("pulse", Compile::material().value("value", "mix({setting:low}, {setting:high}, 0.5 + 0.5 * sin({time} * {in:rate} * 6.2831853))"))
        .node("degrees", Compile::script().value("degrees", "(f32.mul {in:turns} (f32.const 360))"))
        .node("hush", Compile::script().action("(drop (call $sound_stop {in:target}))"))
        .node("spinClip", Compile::animation().motion(json!({ "clip": "{setting:clip}", "speed": "{setting:rate}", "looping": true })))
        .node("spunFor", Compile::animation().condition(json!({ "compare": ["seconds", "At Least", "{setting:seconds}"] })))
        .node("dizzy", Compile::behaviour().task(json!({ "wait": { "seconds": "{setting:seconds}", "random": "{in:extra}" } })))
        .node(
            "near",
            Compile::behaviour().data(json!({ "compare": [{ "distance": ["{in:object}", { "thisObject": "object" }] }, "Less", "{setting:within}"] })),
        )
        .importer("spins", import_spins)
        .command("describe", "Describe Spin", "{id}; returns {turns}: how many turns the object's Spin made", false, describe)
        .command("reverse", "Reverse Spin", "{id}: the object's Spin turns the other way", true, reverse)
        .command("list", "List Spinners", "none; returns {spinners, turned, objects: [{object, text}]}", false, list)
        .command("setAll", "Set Every Spin Speed", "{speed}: every Spin of the scene turns at this speed", true, set_all)
        .command(
            "give",
            "Give Spin",
            "a Scene view tool's event (bayleaf_plugin_api::ui::ToolEvent): gives the object under the pointer a Spin with the tool's speed and axis",
            true,
            give,
        )
}

bayleaf_plugin_api::export!(plugin);

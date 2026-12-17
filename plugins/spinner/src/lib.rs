//! An example plugin (`docs/plugins.md`): the Spin component turns its object about an axis while
//! the game plays, and counts how far it turned. Its commands set the speed of objects, read speeds
//! from a project file (when the person grants the project's files), and count the spinners.

use bayleaf_plugin_api::{Component, Ctx, Object, Plugin, Value, json};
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

/// How many objects spin, and how far they turned in all.
fn count(ctx: &mut Ctx<'_>, _: &Value) -> Result<Value, String> {
    let objects = ctx.objects::<Spin>();
    let turned: f64 = objects.iter().filter_map(|o| ctx.get::<Spin>(*o).map(|s| s.turned)).sum();
    Ok(json!({ "spinners": objects.len(), "turned": turned }))
}

pub fn plugin() -> Plugin {
    Plugin::new("example.spinner")
        .component::<Spin>()
        .system("spin", spin)
        .command("setSpeed", "Set Spin Speed", "{ids: [object id], speed: degrees a second}", true, set_speed)
        .command(
            "loadSpeeds",
            "Load Spin Speeds",
            "{path}: a JSON file of the project, a map of objects' ids to speeds (needs the project's files)",
            true,
            load_speeds,
        )
        .command("count", "Count Spinners", "none; returns {spinners, turned}", false, count)
}

bayleaf_plugin_api::export!(plugin);

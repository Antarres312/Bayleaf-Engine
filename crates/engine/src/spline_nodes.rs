//! The Splines module's visual script nodes, Point on Spline and Spline Length: the first node
//! kinds a module adds through the node framework (`docs/plugins.md`) rather than the visual
//! script catalog's own list. They are described here as data and compile by their own step;
//! `graph_cmds::register_kinds` registers them when the engine starts.

use bayleaf_graph::{KindSet, NodeDef, PinDef, PinDefault, PinType, Problem};
use bayleaf_script::visual::{Expr, KindCompiler, KindStep, OBJECT_NAME, TARGET};

static KINDS: [NodeDef; 2] = [
    NodeDef {
        kind: "splineAt",
        label: "Point on Spline",
        category: "Splines",
        description: "Where the Spline of the linked object (else the first one named in Object Name, else this object) is, Distance world units along it from its first point, as the step began: the point, the way the spline runs there and its up, in world space. A closed spline goes round again; an open one holds at its ends. Found is false when the object has no Spline (or the Splines module is off), and the rest is 0.",
        inputs: &[TARGET, PinDef::with("distance", "Distance", PinType::Float, PinDefault::Float(0.0))],
        outputs: &[
            PinDef::new("found", "Found", PinType::Bool),
            PinDef::new("point", "Point", PinType::Vec3),
            PinDef::new("direction", "Direction", PinType::Vec3),
            PinDef::new("up", "Up", PinType::Vec3),
        ],
        settings: &[OBJECT_NAME],
        search: &["curve", "path", "along", "sample"],
        ..NodeDef::BASE
    },
    NodeDef {
        kind: "splineLength",
        label: "Spline Length",
        category: "Splines",
        description: "How long the Spline of the linked object (else the first one named in Object Name, else this object) is, in world units, as the step began; 0 without one.",
        inputs: &[TARGET],
        outputs: &[PinDef::new("length", "Length", PinType::Float)],
        settings: &[OBJECT_NAME],
        search: &["curve", "path", "distance"],
        ..NodeDef::BASE
    },
];

static STEP: KindStep = KindStep { value: Some(value), action: None };

/// The Splines module's kinds, for visual scripts.
pub(crate) static SET: KindSet = KindSet { domain: "script", owner: "splines", kinds: &KINDS, compile: Some(&STEP) };

/// An output of either node: the target's Spline sampled through the module's `$spline_value`
/// (where in the sample each part lies), the found flag straight from the host.
fn value(c: &mut KindCompiler<'_, '_>, node: u32, pin: &str) -> Result<Expr, Problem> {
    let handle = c.target(node)?;
    let distance = if pin == "length" { "(f32.const 0)".to_owned() } else { c.number(node, "distance")? };
    let part = |offset: u32| format!("(call $spline_value {handle} {distance} (i32.const {offset}))");
    Ok(match pin {
        "found" => Expr::Bool(format!("(call $spline_found {handle} {distance})")),
        "point" => Expr::Vector([part(0), part(4), part(8)]),
        "direction" => Expr::Vector([part(12), part(16), part(20)]),
        "up" => Expr::Vector([part(24), part(28), part(32)]),
        "length" => Expr::Number(part(36)),
        other => return Err(Problem::on(node, format!("a spline node has no output {other}"))),
    })
}

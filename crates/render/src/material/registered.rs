//! Node kinds a module or plugin registers into materials through the node framework
//! (`bayleaf_graph::kinds`): their compile step, which it gives as a [`KindStep`] in its
//! [`bayleaf_graph::KindSet`]'s `compile`.
//!
//! A step works through a [`KindCompiler`], which reads the node's inputs and settings as WGSL, and
//! gives back what one of the node's outputs is ([`Expr`]): a WGSL expression of the surface's
//! values (`s.uv`, `s.normal`) and the helpers in `shaders/material.wgsl`.

use bayleaf_graph::Problem;
use serde_json::Value;

use super::{Code, Compiler, Ty, lit};

/// What one of a kind's outputs gives: the node, the output's name.
pub type ValueStep = fn(&mut KindCompiler<'_, '_>, u32, &str) -> Result<Expr, Problem>;

/// How a registered kind compiles in materials.
pub struct KindStep {
    /// What one of its outputs gives (the node, the output's name).
    pub value: ValueStep,
}

/// A value as a WGSL expression.
pub enum Expr {
    /// An `f32`.
    Number(String),
    /// A `vec3<f32>` (a vector or a colour).
    Vector(String),
}

/// What a registered kind's step can read of its node.
pub struct KindCompiler<'a, 'g> {
    c: &'a mut Compiler<'g>,
}

impl KindCompiler<'_, '_> {
    /// The kind of the node `node` (empty when there is none).
    pub fn kind(&self, node: u32) -> &str {
        self.c.graph.node(node).map_or("", |n| n.kind.as_str())
    }

    /// The input `pin` as an `f32`: what is linked into it, else the value set, else its default.
    pub fn number(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input_as(node, pin, Ty::F)
    }

    /// The input `pin` as a `vec3<f32>` (a number linked in fills all three).
    pub fn vector(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input_as(node, pin, Ty::V)
    }

    /// The value the node keeps for the setting `name`, if any.
    pub fn setting(&self, node: u32, name: &str) -> Option<&Value> {
        self.c.graph.value(node, name)
    }

    /// The number setting `name` (else `default`) as a WGSL literal, written into the shader.
    pub fn setting_number(&self, node: u32, name: &str, default: f32) -> String {
        lit(self.setting(node, name).and_then(bayleaf_graph::as_f32).filter(|v| v.is_finite()).unwrap_or(default))
    }

    /// The seconds since the game started, as an `f32`; the material then redraws each frame.
    pub fn time(&mut self) -> String {
        self.c.animated = true;
        "s.time".to_owned()
    }
}

/// The step of a registered kind, when `kind` is one.
fn step(kind: &str) -> Option<&'static KindStep> {
    super::catalog().added_by(kind).and_then(|set| set.step::<KindStep>())
}

/// An output of a registered kind's node; `None` when `kind` is not registered with a step.
pub(super) fn value(c: &mut Compiler<'_>, node: u32, kind: &str, pin: &str) -> Option<Result<Code, Problem>> {
    let value = step(kind)?.value;
    Some(value(&mut KindCompiler { c }, node, pin).map(|expr| match expr {
        Expr::Number(code) => (code, Ty::F),
        Expr::Vector(code) => (code, Ty::V),
    }))
}

#[cfg(test)]
mod tests {
    use bayleaf_graph::{Graph, KindSet, Link, NodeDef, PinDef, PinDefault, PinRef, PinType, Problem, SettingDef, SettingKind};

    use super::{Expr, KindCompiler, KindStep};
    use crate::material::{CATALOG, catalog, compile};

    static KINDS: [NodeDef; 1] = [NodeDef {
        kind: "testPulse",
        label: "Test Pulse",
        category: "Test",
        description: "A colour scaled by a sine of time.",
        inputs: &[PinDef::with("color", "Color", PinType::Color, PinDefault::Color([1.0, 0.5, 0.0]))],
        outputs: &[PinDef::new("pulsed", "Pulsed", PinType::Color), PinDef::new("wave", "Wave", PinType::Float)],
        settings: &[SettingDef::new("rate", "Rate", SettingKind::Float(2.0)).ranged(0.0, 10.0, "")],
        ..NodeDef::BASE
    }];

    fn pulse(c: &mut KindCompiler<'_, '_>, node: u32, pin: &str) -> Result<Expr, Problem> {
        let wave = format!("(0.5 + 0.5 * sin({} * {}))", c.time(), c.setting_number(node, "rate", 2.0));
        Ok(match pin {
            "wave" => Expr::Number(wave),
            _ => Expr::Vector(format!("({} * {wave})", c.vector(node, "color")?)),
        })
    }

    static STEP: KindStep = KindStep { value: pulse };

    /// A registered kind compiles into the surface through its step, alone and linked.
    #[test]
    fn a_registered_kind_compiles_into_the_surface_by_its_step() {
        bayleaf_graph::register(&CATALOG, KindSet { domain: "material", owner: "testpulse", kinds: &KINDS, compile: Some(&STEP) }).unwrap();
        let catalog = catalog();
        assert_eq!(bayleaf_graph::check_kinds(catalog), Vec::<String>::new());
        let mut graph = Graph::new(catalog);
        let output = graph.nodes.iter().find(|n| n.kind == "output").map(|n| n.id).unwrap();
        let node = graph.add_node(catalog, "testPulse", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, node, "rate", serde_json::json!(4.0)).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(node, "pulsed"), to: PinRef::new(output, "emissive") }).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(node, "wave"), to: PinRef::new(output, "roughness") }).unwrap();
        let compiled = compile(&graph).unwrap();
        assert!(compiled.animated, "reading the time makes the material redraw");
        assert!(compiled.surface.contains("sin(s.time * 4.0f)"), "{}", compiled.surface);
        assert!(compiled.surface.contains(&format!("let n{node}_pulsed")), "each output is worked out once: {}", compiled.surface);
        // A graph that would not hold it in the domain's own kinds reads with them registered.
        assert!(Graph::from_json(&graph.to_json(), catalog).is_ok());
    }
}

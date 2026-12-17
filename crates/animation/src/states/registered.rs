//! Node kinds a module or plugin registers into animation states through the node framework
//! (`bayleaf_graph::kinds`): their compile step, which it gives as a [`KindStep`] in its
//! [`bayleaf_graph::KindSet`]'s `compile`.
//!
//! A kind gives a motion (what a state plays) or a condition (when a transition goes), made of the
//! motions and conditions animation states have, from what is linked into its inputs and its
//! settings, read through a [`KindCompiler`].

use bayleaf_graph::Problem;
use serde_json::Value;

use super::{Amount, Compiler, Condition};
use crate::motion::{Motion, Number};

/// The motion a kind's node gives.
pub type MotionStep = fn(&mut KindCompiler<'_, '_>, u32) -> Result<Motion, Problem>;
/// The condition a kind's node gives.
pub type ConditionStep = fn(&mut KindCompiler<'_, '_>, u32) -> Result<Condition, Problem>;

/// How a registered kind compiles in animation states.
pub struct KindStep {
    /// For a kind with a motion output; `None` for one without.
    pub motion: Option<MotionStep>,
    /// For a kind with a true/false output; `None` for one without.
    pub condition: Option<ConditionStep>,
}

/// What a registered kind's step can read of its node.
pub struct KindCompiler<'a, 'g> {
    c: &'a mut Compiler<'g>,
    depth: usize,
}

impl KindCompiler<'_, '_> {
    /// The kind of the node `node` (empty when there is none).
    pub fn kind(&self, node: u32) -> &str {
        self.c.kind(node)
    }

    /// The motion linked into the input `pin`; at rest when nothing is.
    pub fn motion(&mut self, node: u32, pin: &str) -> Motion {
        self.c.motion_into(node, pin, self.depth)
    }

    /// Whether something is linked into the input `pin`.
    pub fn linked(&self, node: u32, pin: &str) -> bool {
        self.c.source(node, pin).is_some()
    }

    /// The number a motion reads at the input `pin`: a number parameter linked in, else the value
    /// set, else `default`.
    pub fn number(&mut self, node: u32, pin: &str, default: f32) -> Number {
        self.c.number_into(node, pin, default)
    }

    /// The number a condition reads at the input `pin`: a parameter or the state's time linked in,
    /// else the value set.
    pub fn amount(&mut self, node: u32, pin: &str) -> Amount {
        self.c.amount_into(node, pin)
    }

    /// The condition linked into the input `pin`, else its value set, else `default`.
    pub fn condition(&mut self, node: u32, pin: &str, default: bool) -> Condition {
        self.c.condition_into(node, pin, default, self.depth)
    }

    /// The value the node keeps for the setting `name`, if any.
    pub fn setting(&self, node: u32, name: &str) -> Option<&Value> {
        self.c.graph.value(node, name)
    }

    /// The text setting `name`, else `default`.
    pub fn text(&self, node: u32, name: &str, default: &str) -> String {
        self.c.text(node, name, default)
    }

    /// The number setting `name`, else `default`.
    pub fn float(&self, node: u32, name: &str, default: f32) -> f32 {
        self.c.float(node, name, default)
    }
}

/// The step of a registered kind, when `kind` is one.
fn step(kind: &str) -> Option<&'static KindStep> {
    super::catalog().added_by(kind).and_then(|set| set.step::<KindStep>())
}

/// The motion of a registered kind's node; `None` when `kind` gives none.
pub(super) fn motion(c: &mut Compiler<'_>, node: u32, kind: &str, depth: usize) -> Option<Result<Motion, Problem>> {
    let motion = step(kind)?.motion?;
    Some(motion(&mut KindCompiler { c, depth }, node))
}

/// The condition of a registered kind's node; `None` when `kind` gives none.
pub(super) fn condition(c: &mut Compiler<'_>, node: u32, kind: &str, depth: usize) -> Option<Result<Condition, Problem>> {
    let condition = step(kind)?.condition?;
    Some(condition(&mut KindCompiler { c, depth }, node))
}

#[cfg(test)]
mod tests {
    use bayleaf_graph::{Graph, KindSet, Link, NodeDef, PinDef, PinDefault, PinRef, PinType, Problem, SettingDef, SettingKind};
    use serde_json::json;

    use super::{KindCompiler, KindStep};
    use crate::motion::{Motion, Number};
    use crate::states::{Amount, CATALOG, Condition, Test, catalog, compile};

    static KINDS: [NodeDef; 2] = [
        NodeDef {
            kind: "testHalfSpeed",
            label: "Half Speed",
            category: "Test",
            description: "The clip named, played at half its speed, mixed with the motion linked in by Weight.",
            inputs: &[PinDef::new("with", "With", PinType::Motion), PinDef::with("weight", "Weight", PinType::Float, PinDefault::Float(0.5))],
            outputs: &[PinDef::new("motion", "Motion", PinType::Motion)],
            settings: &[SettingDef::new("clip", "Clip", SettingKind::Text("Walk"))],
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "testLongIn",
            label: "Long In",
            category: "Test",
            description: "True after the seconds set in the state.",
            inputs: &[],
            outputs: &[PinDef::new("result", "Result", PinType::Bool)],
            settings: &[SettingDef::new("seconds", "Seconds", SettingKind::Float(2.0))],
            ..NodeDef::BASE
        },
    ];

    fn half_speed(c: &mut KindCompiler<'_, '_>, node: u32) -> Result<Motion, Problem> {
        let clip = Motion::Clip { clip: c.text(node, "clip", "Walk"), speed: 0.5, looping: true };
        if !c.linked(node, "with") {
            return Ok(clip);
        }
        Ok(Motion::Mix { items: vec![(clip, 0.0), (c.motion(node, "with"), 1.0)], by: c.number(node, "weight", 0.5) })
    }

    fn long_in(c: &mut KindCompiler<'_, '_>, node: u32) -> Result<Condition, Problem> {
        Ok(Condition::Compare(Amount::Seconds, Test::AtLeast, Amount::Value(c.float(node, "seconds", 2.0))))
    }

    static STEP: KindStep = KindStep { motion: Some(half_speed), condition: Some(long_in) };

    /// A registered kind gives a state's motion and a transition's condition through its step.
    #[test]
    fn a_registered_kind_gives_motions_and_conditions_by_its_step() {
        bayleaf_graph::register(&CATALOG, KindSet { domain: "animation", owner: "testhalf", kinds: &KINDS, compile: Some(&STEP) }).unwrap();
        let catalog = catalog();
        assert_eq!(bayleaf_graph::check_kinds(catalog), Vec::<String>::new());
        let mut graph = Graph::empty(catalog);
        let mut node = |kind: &str, values: serde_json::Value| {
            let id = graph.add_node(catalog, kind, [0.0, 0.0]).unwrap();
            for (name, value) in values.as_object().unwrap() {
                graph.set_value(catalog, id, name, value.clone()).unwrap();
            }
            id
        };
        let (idle, run) = (node("state", json!({"name": "Idle"})), node("state", json!({"name": "Run"})));
        let (half, wave) = (node("testHalfSpeed", json!({"clip": "Jog", "weight": 0.25})), node("clip", json!({"clip": "Wave"})));
        let (go, long) = (node("transition", json!({"from": "Idle", "to": "Run"})), node("testLongIn", json!({"seconds": 3.0})));
        for (from, out, to, input) in [(wave, "motion", half, "with"), (half, "motion", idle, "motion"), (long, "result", go, "when")] {
            graph.connect(catalog, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
        }
        let _ = run;
        let machine = compile(&graph).unwrap();
        let jog = Motion::Clip { clip: "Jog".to_owned(), speed: 0.5, looping: true };
        let waving = Motion::Clip { clip: "Wave".to_owned(), speed: 1.0, looping: true };
        assert_eq!(machine.states[0].motion, Motion::Mix { items: vec![(jog, 0.0), (waving, 1.0)], by: Number::Value(0.25) });
        assert_eq!(machine.transitions[0].when, Condition::Compare(Amount::Seconds, Test::AtLeast, Amount::Value(3.0)));
    }
}

//! Node kinds a module or plugin registers into behaviour trees through the node framework
//! (`bayleaf_graph::kinds`): their compile step, which it gives as a [`KindStep`] in its
//! [`bayleaf_graph::KindSet`]'s `compile`.
//!
//! A kind is a task (a node of the tree, with a Parent input) or a data node its inputs read. Its
//! step gives what it is in the trees' own terms, a [`Kind`] or a [`Data`], from its inputs and
//! settings, read through a [`KindCompiler`].

use bayleaf_graph::Problem;
use serde_json::Value;

use super::{Compiler, Data, DataNode, Expr, Kind, text};

/// What a task kind's node does.
pub type TaskStep = fn(&mut KindCompiler<'_, '_>, u32) -> Result<Kind, Problem>;
/// What a data kind's node computes.
pub type DataStep = fn(&mut KindCompiler<'_, '_>, u32) -> Result<Data, Problem>;

/// How a registered kind compiles in behaviour trees.
pub struct KindStep {
    /// For a kind with a Parent input (a task, or a flow node over its children); `None` else.
    pub task: Option<TaskStep>,
    /// For a kind other nodes' inputs read; `None` else.
    pub data: Option<DataStep>,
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

    /// What the input `pin` reads: a data node linked in, else the value set, else its default
    /// ([`Expr::Unset`] for none).
    pub fn input(&mut self, node: u32, pin: &str) -> Expr {
        let graph = self.c.graph;
        match graph.node(node) {
            Some(n) => self.c.input(n, pin),
            None => Expr::Unset,
        }
    }

    /// The value the node keeps for the setting `name`, if any.
    pub fn setting(&self, node: u32, name: &str) -> Option<&Value> {
        self.c.graph.value(node, name)
    }

    /// The text setting `name`, else its default.
    pub fn text(&self, node: u32, name: &str) -> String {
        self.c.graph.node(node).map(|n| text(n, name)).unwrap_or_default()
    }

    /// The number setting `name`, else its default.
    pub fn number(&self, node: u32, name: &str) -> f32 {
        self.c.graph.node(node).map_or(0.0, |n| self.c.setting_number(n, name))
    }

    /// A value worked out for the node's own use: `data`, read at its output `pin`.
    pub fn computed(&mut self, node: u32, data: Data, pin: &'static str) -> Expr {
        let index = self.c.tree.data.len();
        self.c.tree.data.push(DataNode { id: node, data });
        Expr::Out { node: index, pin }
    }
}

/// The step of a registered kind, when `kind` is one.
fn step(kind: &str) -> Option<&'static KindStep> {
    crate::catalog::registered().added_by(kind).and_then(|set| set.step::<KindStep>())
}

/// What a registered task kind's node does; `None` when `kind` is not one.
pub(super) fn task(c: &mut Compiler<'_>, node: u32, kind: &str) -> Option<Result<Kind, Problem>> {
    let task = step(kind)?.task?;
    Some(task(&mut KindCompiler { c }, node))
}

/// What a registered data kind's node computes; `None` when `kind` is not one.
pub(super) fn data(c: &mut Compiler<'_>, node: u32, kind: &str) -> Option<Result<Data, Problem>> {
    let data = step(kind)?.data?;
    Some(data(&mut KindCompiler { c }, node))
}

#[cfg(test)]
mod tests {
    use bayleaf_graph::{Graph, KindSet, Link, NodeDef, PinDef, PinDefault, PinRef, PinType, Problem, SettingDef, SettingKind};
    use serde_json::json;

    use super::{KindCompiler, KindStep};
    use crate::{CATALOG, Data, Expr, Kind, Test, Val, compile};

    static KINDS: [NodeDef; 2] = [
        NodeDef {
            kind: "testNap",
            label: "Nap",
            category: "Test",
            description: "Waits the seconds set, plus up to Extra more.",
            inputs: &[PinDef::new("parent", "Parent", PinType::Behaviour), PinDef::with("extra", "Extra", PinType::Float, PinDefault::Float(0.0))],
            settings: &[SettingDef::new("seconds", "Seconds", SettingKind::Float(3.0))],
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "testNear",
            label: "Near",
            category: "Test",
            description: "Whether the object linked in is within the distance set.",
            inputs: &[PinDef::new("object", "Object", PinType::Object)],
            outputs: &[PinDef::new("result", "Result", PinType::Bool)],
            settings: &[SettingDef::new("within", "Within", SettingKind::Float(2.0))],
            ..NodeDef::BASE
        },
    ];

    fn nap(c: &mut KindCompiler<'_, '_>, node: u32) -> Result<Kind, Problem> {
        Ok(Kind::Wait { seconds: Expr::Const(Val::Number(f64::from(c.number(node, "seconds")))), random: c.input(node, "extra") })
    }

    fn near(c: &mut KindCompiler<'_, '_>, node: u32) -> Result<Data, Problem> {
        let object = c.input(node, "object");
        let here = c.computed(node, Data::ThisObject, "object");
        let distance = c.computed(node, Data::Distance(object, here), "distance");
        Ok(Data::Compare(distance, Test::Less, Expr::Const(Val::Number(f64::from(c.number(node, "within"))))))
    }

    static STEP: KindStep = KindStep { task: Some(nap), data: Some(near) };

    /// A registered kind is a task under a flow node, or a value a condition reads, by its step.
    #[test]
    fn a_registered_kind_is_a_task_or_a_value_by_its_step() {
        bayleaf_graph::register(&CATALOG, KindSet { domain: "behaviour", owner: "testnap", kinds: &KINDS, compile: Some(&STEP) }).unwrap();
        let catalog = crate::catalog::registered();
        assert_eq!(bayleaf_graph::check_kinds(catalog), Vec::<String>::new());
        let mut graph = Graph::empty(catalog);
        let root = graph.add_node(catalog, "root", [0.0, 0.0]).unwrap();
        let mut node = |kind: &str, values: serde_json::Value, at: f32| {
            let id = graph.add_node(catalog, kind, [0.0, at]).unwrap();
            for (name, value) in values.as_object().unwrap() {
                graph.set_value(catalog, id, name, value.clone()).unwrap();
            }
            id
        };
        let sequence = node("sequence", json!({}), 100.0);
        let condition = node("condition", json!({}), 200.0);
        let nap = node("testNap", json!({"seconds": 5.0, "extra": 1.0}), 300.0);
        let (near, find) = (node("testNear", json!({"within": 4.0}), 400.0), node("findObject", json!({"what": "Player"}), 500.0));
        for (from, out, to, input) in [
            (root, "child", sequence, "parent"),
            (sequence, "children", condition, "parent"),
            (condition, "child", nap, "parent"),
            (find, "object", near, "object"),
            (near, "result", condition, "when"),
        ] {
            graph.connect(catalog, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
        }
        let tree = compile(&graph).unwrap();
        let napping = tree.nodes.iter().find(|n| n.id == nap).unwrap();
        assert_eq!(napping.kind, Kind::Wait { seconds: Expr::Const(Val::Number(5.0)), random: Expr::Const(Val::Number(1.0)) }, "a task, placed in the tree");
        let reads = tree.data.iter().find(|d| d.id == near && matches!(d.data, Data::Compare(..))).unwrap();
        assert!(matches!(&reads.data, Data::Compare(Expr::Out { .. }, Test::Less, Expr::Const(Val::Number(n))) if *n == 4.0), "{:?}", reads.data);
    }
}

//! [`compile`] turns a behaviour graph into a [`Tree`]: its nodes in the order they run, each with
//! its children, and the data nodes their inputs read, as [`Expr`]essions.

use std::collections::{BTreeMap, HashMap};

use bayleaf_graph::{Graph, Node, PinDefault, PinType, Problem, VariableType};
use serde_json::Value;

use crate::catalog::{CATALOG, FIND, STOPS, TESTS, VALUE_TYPES, item_type};

/// Most tree values a tree declares.
pub const MAX_VALUES: usize = 256;
/// Most children a Weighted Choice weighs.
const MAX_WEIGHTS: usize = 64;
/// Most times a Repeat or Retry counts.
pub const MAX_TIMES: f32 = 1_000_000.0;
/// Farthest a sense reaches.
pub const MAX_RANGE: f32 = 10_000.0;

/// A value of the tree: what tree values hold and data pins carry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    Number(f64),
    Whole(i32),
    Bool(bool),
    Vector([f32; 3]),
    Object(Option<bayleaf_core::StableId>),
}

impl Val {
    /// What a tree value of `ty` starts at when nothing says.
    pub fn zero(ty: VariableType) -> Val {
        match ty {
            VariableType::WholeNumber => Val::Whole(0),
            VariableType::TrueFalse => Val::Bool(false),
            VariableType::Vector | VariableType::Color => Val::Vector([0.0; 3]),
            VariableType::Object => Val::Object(None),
            _ => Val::Number(0.0),
        }
    }

    /// A start value from a file, as `ty` (zero where it does not fit).
    pub fn from_json(ty: VariableType, value: &Value) -> Val {
        match ty {
            VariableType::WholeNumber => value.as_i64().and_then(|n| i32::try_from(n).ok()).map_or(Val::Whole(0), Val::Whole),
            VariableType::TrueFalse => Val::Bool(value.as_bool().unwrap_or(false)),
            VariableType::Vector | VariableType::Color => Val::Vector(bayleaf_graph::as_triple(value).unwrap_or([0.0; 3])),
            VariableType::Object => Val::Object(None),
            _ => Val::Number(value.as_f64().unwrap_or(0.0)),
        }
    }

    /// The value as a number: a whole number widens, true is 1; a vector or object is 0.
    pub fn number(self) -> f64 {
        match self {
            Val::Number(n) => n,
            Val::Whole(n) => f64::from(n),
            Val::Bool(b) => f64::from(u8::from(b)),
            Val::Vector(_) | Val::Object(_) => 0.0,
        }
    }

    pub fn truth(self) -> bool {
        match self {
            Val::Bool(b) => b,
            Val::Object(o) => o.is_some(),
            other => other.number() != 0.0,
        }
    }

    /// The value as a vector: a number fills all three parts.
    pub fn vector(self) -> [f32; 3] {
        match self {
            Val::Vector(v) => v,
            Val::Object(_) => [0.0; 3],
            other => [other.number() as f32; 3],
        }
    }

    pub fn object(self) -> Option<bayleaf_core::StableId> {
        match self {
            Val::Object(o) => o,
            _ => None,
        }
    }

    /// The value as `ty` holds it (a number rounds to a whole number, toward the nearest).
    pub fn as_type(self, ty: VariableType) -> Val {
        match ty {
            VariableType::WholeNumber => match self {
                Val::Whole(n) => Val::Whole(n),
                other => Val::Whole(other.number().round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32),
            },
            VariableType::TrueFalse => Val::Bool(self.truth()),
            VariableType::Vector | VariableType::Color => Val::Vector(self.vector()),
            VariableType::Object => Val::Object(self.object()),
            _ => Val::Number(self.number()),
        }
    }

    /// The value as JSON: a number, true or false, three numbers, or an object's id (`null` for none).
    pub fn to_json(self) -> Value {
        match self {
            Val::Number(n) => serde_json::json!(n),
            Val::Whole(n) => serde_json::json!(n),
            Val::Bool(b) => serde_json::json!(b),
            Val::Vector(v) => serde_json::json!(v),
            Val::Object(o) => o.map_or(Value::Null, |id| Value::from(id.to_string())),
        }
    }
}

/// What an input reads: a value typed on the node, a tree value, or an output of a data node.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Const(Val),
    /// The pin is not linked and has no value: the task's own choice (Move To's target, Spawn's place).
    Unset,
    /// Output `pin` of data node `node` (an index into [`Tree::data`]).
    Out {
        node: usize,
        pin: &'static str,
    },
}

/// How Sight and Find Object pick objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Find {
    Tag(String),
    Name(String),
    Component(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    Greater,
    Less,
    AtLeast,
    AtMost,
    Equal,
    NotEqual,
}

/// What Sight looks for and how far.
#[derive(Clone, Debug, PartialEq)]
pub struct SightSpec {
    pub find: Find,
    pub range: f32,
    /// The whole cone's angle, in degrees (0 to 360).
    pub angle: f32,
    pub eye: f32,
}

/// What Hearing listens for and how far.
#[derive(Clone, Debug, PartialEq)]
pub struct HearingSpec {
    pub range: f32,
    /// The event to hear; empty for every sound and event.
    pub listen: String,
}

/// A data node: computed when an input that reads it is needed.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    /// A tree value by name.
    Value(String),
    ThisObject,
    Find(Find),
    PositionOf(Expr),
    Distance(Expr, Expr),
    Compare(Expr, Test, Expr),
    And(Expr, Expr),
    Or(Expr, Expr),
    Not(Expr),
    Sight {
        spec: SightSpec,
        keep_object: Option<String>,
        keep_place: Option<String>,
    },
    Hearing {
        spec: HearingSpec,
        keep_object: Option<String>,
        keep_place: Option<String>,
    },
}

/// What a Condition stops when its When changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stops {
    pub this_branch: bool,
    pub lower: bool,
}

/// A node of the tree and what it does.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Sequence,
    Selector,
    /// `all`: succeeds when all succeed (else when one does).
    Parallel {
        all: bool,
    },
    Random,
    Weighted(Vec<f32>),
    Invert,
    /// 0 for ever.
    Repeat(u32),
    Retry(u32),
    Cooldown(Expr),
    TimeLimit(Expr),
    RunOnce,
    Condition {
        when: Expr,
        stops: Stops,
    },
    Wait {
        seconds: Expr,
        random: Expr,
    },
    MoveTo {
        target: Expr,
        position: Expr,
        speed: Expr,
        within: Expr,
    },
    LookAt {
        target: Expr,
        position: Expr,
        turn_speed: Expr,
    },
    PlayAnimation {
        state: bool,
        name: String,
        fade: f32,
        looping: bool,
    },
    PlaySound {
        sound: String,
        volume: Expr,
        heard: f32,
    },
    SetValue {
        name: String,
        value: Expr,
    },
    SendEvent {
        event: String,
        to: Expr,
        value: Expr,
        heard: f32,
    },
    Spawn {
        prefab: String,
        position: Expr,
        keep: Option<String>,
    },
    RunFunction {
        function: String,
        wait: bool,
    },
}

impl Kind {
    pub fn is_task(&self) -> bool {
        matches!(
            self,
            Kind::Wait { .. }
                | Kind::MoveTo { .. }
                | Kind::LookAt { .. }
                | Kind::PlayAnimation { .. }
                | Kind::PlaySound { .. }
                | Kind::SetValue { .. }
                | Kind::SendEvent { .. }
                | Kind::Spawn { .. }
                | Kind::RunFunction { .. }
        )
    }
}

/// One node of a compiled tree.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    /// The graph node it came from.
    pub id: u32,
    pub kind: Kind,
    /// Indexes into [`Tree::nodes`], in the order they run.
    pub children: Vec<usize>,
}

/// A data node of a compiled tree.
#[derive(Clone, Debug, PartialEq)]
pub struct DataNode {
    pub id: u32,
    pub data: Data,
}

/// A tree value: its name, its type and what it starts at.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueDecl {
    pub name: String,
    pub ty: VariableType,
    pub start: Val,
}

/// A compiled behaviour tree.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tree {
    pub nodes: Vec<TreeNode>,
    pub data: Vec<DataNode>,
    /// The Root's child (an index into `nodes`); `None` while the Root has none.
    pub root: Option<usize>,
    pub values: Vec<ValueDecl>,
    /// The Root node's graph id, for the live view.
    pub root_id: Option<u32>,
}

impl Tree {
    pub fn value(&self, name: &str) -> Option<&ValueDecl> {
        self.values.iter().find(|v| v.name == name)
    }

    /// Whether the tree has a Hearing sense, so sounds and events wait for its next tick.
    pub fn hears(&self) -> bool {
        self.data.iter().any(|d| matches!(d.data, Data::Hearing { .. }))
    }
}

/// Whether `kind` is a node of the tree (it has a Parent input), not a data node.
fn is_tree_node(kind: &str) -> bool {
    CATALOG.get(kind).is_some_and(|d| d.inputs.iter().any(|p| p.ty == PinType::Behaviour))
}

struct Compiler<'g> {
    graph: &'g Graph,
    problems: Vec<Problem>,
    tree: Tree,
    /// Graph node id → index into `tree.nodes` or `tree.data`.
    placed: HashMap<u32, usize>,
    data_placed: HashMap<u32, usize>,
}

/// Compiles a behaviour graph; the problems name their nodes.
pub fn compile(graph: &Graph) -> Result<Tree, Vec<Problem>> {
    let mut c = Compiler { graph, problems: Vec::new(), tree: Tree::default(), placed: HashMap::new(), data_placed: HashMap::new() };
    c.values();
    let roots: Vec<&Node> = graph.nodes.iter().filter(|n| n.kind == "root").collect();
    match roots.as_slice() {
        [] => c.problems.push(Problem::graph("the tree has no Root: add one and link the first node into its Child")),
        [root, ..] => {
            c.tree.root_id = Some(root.id);
            let children = c.children(root, "child");
            if children.is_empty() {
                c.problems.push(Problem::on(root.id, "the Root has no child: link the first node into its Child"));
            }
            if children.len() > 1 {
                c.problems.push(Problem::on(root.id, "the Root takes one child: put a Sequence or Selector under it for more"));
            }
            c.tree.root = children.first().copied();
        }
    }
    // Every tree node is checked, also those under no Root, so their problems show.
    for node in &graph.nodes {
        if is_tree_node(&node.kind) && !c.placed.contains_key(&node.id) {
            let _ = c.node(node);
        }
        if node.kind == "value" || node.kind == "setValue" {
            c.value_node(node);
        }
    }
    if c.problems.is_empty() { Ok(c.tree) } else { Err(c.problems) }
}

/// The children linked from `node`'s output `pin`, in the order they sit: top to bottom, then left
/// to right, then by id.
pub fn ordered_children<'g>(graph: &'g Graph, node: u32, pin: &str) -> Vec<&'g Node> {
    let mut children: Vec<&Node> = graph.links_from(node, pin).filter_map(|l| graph.node(l.to.node)).collect();
    children.sort_by(|a, b| a.position[1].total_cmp(&b.position[1]).then(a.position[0].total_cmp(&b.position[0])).then(a.id.cmp(&b.id)));
    children
}

impl Compiler<'_> {
    fn values(&mut self) {
        if self.graph.variables.len() > MAX_VALUES {
            self.problems.push(Problem::graph(format!("a tree declares at most {MAX_VALUES} values")));
        }
        for v in &self.graph.variables {
            if !v.shape.is_single() {
                self.problems.push(Problem::graph(format!("the tree value {} is a list or map; tree values hold one value", v.name)));
            } else if !VALUE_TYPES.contains(&v.ty) {
                self.problems.push(Problem::graph(format!(
                    "the tree value {} is {}; tree values are numbers, whole numbers, true/false, vectors or objects",
                    v.name,
                    v.ty.label().to_lowercase()
                )));
            }
            self.tree.values.push(ValueDecl { name: v.name.clone(), ty: v.ty, start: Val::from_json(v.ty, &v.start) });
        }
    }

    /// The type of the tree value `name`, or a problem on `node`.
    fn declared(&mut self, node: u32, name: &str) -> Option<VariableType> {
        if name.is_empty() {
            self.problems.push(Problem::on(node, "name a tree value"));
            return None;
        }
        match self.graph.variable(name) {
            Some(v) => Some(v.ty),
            None => {
                self.problems.push(Problem::on(node, format!("there is no tree value {name}: declare it in the tree's Values")));
                None
            }
        }
    }

    fn value_node(&mut self, node: &Node) {
        let name = text(node, "name");
        if let Some(ty) = self.declared(node.id, &name)
            && ty != item_type(node)
        {
            self.problems.push(Problem::on(
                node.id,
                format!(
                    "{name} is a {} value, but this node holds a {} (choose the value again)",
                    ty.label().to_lowercase(),
                    item_type(node).label().to_lowercase()
                ),
            ));
        }
    }

    fn children(&mut self, node: &Node, pin: &str) -> Vec<usize> {
        let mut out = Vec::new();
        for child in ordered_children(self.graph, node.id, pin) {
            if let Some(index) = self.node(child) {
                out.push(index);
            }
        }
        out
    }

    /// Places a tree node and those under it; its index.
    fn node(&mut self, node: &Node) -> Option<usize> {
        if let Some(index) = self.placed.get(&node.id) {
            return Some(*index);
        }
        let index = self.tree.nodes.len();
        self.placed.insert(node.id, index);
        self.tree.nodes.push(TreeNode { id: node.id, kind: Kind::Sequence, children: Vec::new() });
        let pin = if CATALOG.get(&node.kind).is_some_and(|d| d.output("child").is_some()) { "child" } else { "children" };
        let children = self.children(node, pin);
        let single = pin == "child";
        if single && children.len() != 1 {
            let label = CATALOG.get(&node.kind).map_or("this node", |d| d.label);
            self.problems.push(Problem::on(node.id, format!("{label} takes one child: link one node into its Child")));
        }
        let flow = matches!(node.kind.as_str(), "sequence" | "selector" | "parallel" | "random" | "weighted");
        if flow && children.is_empty() {
            self.problems.push(Problem::on(node.id, "link at least one node into its Children"));
        }
        let kind = self.kind(node, children.len());
        if let Some(slot) = self.tree.nodes.get_mut(index) {
            slot.kind = kind;
            slot.children = children;
        }
        Some(index)
    }

    fn kind(&mut self, node: &Node, count: usize) -> Kind {
        let id = node.id;
        match node.kind.as_str() {
            "selector" => Kind::Selector,
            "parallel" => Kind::Parallel { all: text(node, "succeed") != "One" },
            "random" => Kind::Random,
            "weighted" => Kind::Weighted(self.weights(node, count)),
            "invert" => Kind::Invert,
            "repeat" => Kind::Repeat(self.times(node, "times", 0.0)),
            "retry" => Kind::Retry(self.times(node, "tries", 1.0)),
            "cooldown" => Kind::Cooldown(self.input(node, "seconds")),
            "timeLimit" => Kind::TimeLimit(self.input(node, "seconds")),
            "runOnce" => Kind::RunOnce,
            "condition" => {
                let stops = text(node, "stops");
                let at = STOPS.iter().position(|s| *s == stops).unwrap_or(0);
                Kind::Condition { when: self.input(node, "when"), stops: Stops { this_branch: at == 1 || at == 3, lower: at >= 2 } }
            }
            "wait" => Kind::Wait { seconds: self.input(node, "seconds"), random: self.input(node, "random") },
            "moveTo" => Kind::MoveTo {
                target: self.input(node, "target"),
                position: self.input(node, "position"),
                speed: self.input(node, "speed"),
                within: self.input(node, "within"),
            },
            "lookAt" => Kind::LookAt { target: self.input(node, "target"), position: self.input(node, "position"), turn_speed: self.input(node, "turnSpeed") },
            "playAnimation" => {
                let name = text(node, "name");
                if name.is_empty() {
                    self.problems.push(Problem::on(id, "name the clip or state to play"));
                }
                let fade = self.setting_number(node, "fade").clamp(0.0, 60.0);
                Kind::PlayAnimation { state: text(node, "plays") == "State", name, fade, looping: text(node, "repeat") != "Once" }
            }
            "playSound" => {
                let heard = self.setting_number(node, "heard").clamp(0.0, MAX_RANGE);
                Kind::PlaySound { sound: text(node, "sound"), volume: self.input(node, "volume"), heard }
            }
            "setValue" => Kind::SetValue { name: text(node, "name"), value: self.input(node, "value") },
            "sendEvent" => {
                let event = text(node, "event");
                if event.is_empty() || event.len() > 64 {
                    self.problems.push(Problem::on(id, "name the event to send (at most 64 bytes)"));
                }
                let heard = self.setting_number(node, "heard").clamp(0.0, MAX_RANGE);
                Kind::SendEvent { event, to: self.input(node, "to"), value: self.input(node, "value"), heard }
            }
            "spawn" => {
                let prefab = text(node, "prefab");
                if !prefab.to_ascii_lowercase().ends_with(".bprefab") {
                    self.problems.push(Problem::on(id, "choose a prefab (.bprefab) to spawn"));
                }
                let keep = Some(text(node, "keep")).filter(|k| !k.is_empty());
                if let Some(name) = &keep
                    && self.declared(id, name).is_some_and(|t| t != VariableType::Object)
                {
                    self.problems.push(Problem::on(id, format!("Keep In names {name}, which is not an object value")));
                }
                Kind::Spawn { prefab, position: self.input(node, "position"), keep }
            }
            "runFunction" => {
                let function = text(node, "function");
                if function.is_empty() || function.len() > 58 || !function.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    self.problems.push(Problem::on(id, "name the function to run: letters, digits and _ (at most 58)"));
                }
                Kind::RunFunction { function, wait: text(node, "finish") == "When the Script Says" }
            }
            // A Sequence, or a kind this tree does not know (the model refuses those).
            _ => Kind::Sequence,
        }
    }

    fn setting_number(&self, node: &Node, name: &str) -> f32 {
        let default = CATALOG.get(&node.kind).and_then(|d| d.setting(name)).map_or(0.0, |s| match s.kind {
            bayleaf_graph::SettingKind::Float(v) => v,
            _ => 0.0,
        });
        node.values.get(name).and_then(Value::as_f64).map_or(default, |v| v as f32)
    }

    fn times(&mut self, node: &Node, name: &str, least: f32) -> u32 {
        let value = self.setting_number(node, name);
        if !(least..=MAX_TIMES).contains(&value) || value.fract() != 0.0 {
            self.problems.push(Problem::on(node.id, format!("{name} must be a whole number from {least} to {MAX_TIMES}")));
            return 1;
        }
        value as u32
    }

    fn weights(&mut self, node: &Node, count: usize) -> Vec<f32> {
        let text = text(node, "weights");
        let mut weights = Vec::new();
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part.parse::<f32>() {
                Ok(w) if w.is_finite() && w >= 0.0 => weights.push(w),
                _ => {
                    self.problems.push(Problem::on(node.id, format!("\"{part}\" is not a weight: weights are numbers of 0 or more, separated by commas")));
                    return Vec::new();
                }
            }
        }
        if weights.len() > count.max(1) || weights.len() > MAX_WEIGHTS {
            self.problems.push(Problem::on(node.id, format!("{} weights for {count} children", weights.len())));
        }
        weights.resize(count, 1.0);
        if count > 0 && weights.iter().all(|w| *w == 0.0) {
            self.problems.push(Problem::on(node.id, "every weight is 0: give one child more"));
        }
        weights
    }

    /// What input `pin` of `node` reads.
    fn input(&mut self, node: &Node, pin: &str) -> Expr {
        if let Some(link) = self.graph.link_into(node.id, pin) {
            let Some(from) = self.graph.node(link.from.node) else { return Expr::Unset };
            let Some(index) = self.data(from) else { return Expr::Unset };
            let def = CATALOG.def_of(from);
            let out = def.and_then(|d| d.outputs.iter().find(|p| p.name == link.from.pin)).map_or("value", |p| p.name);
            return Expr::Out { node: index, pin: out };
        }
        let Some(def) = CATALOG.def_of(node) else { return Expr::Unset };
        let Some(pin_def) = def.input(pin) else { return Expr::Unset };
        let stored = node.values.get(pin);
        let val = match (pin_def.ty, stored, pin_def.default) {
            (PinType::Float, Some(v), _) => v.as_f64().map(Val::Number),
            (PinType::Int, Some(v), _) => v.as_i64().and_then(|n| i32::try_from(n).ok()).map(Val::Whole),
            (PinType::Bool, Some(v), _) => v.as_bool().map(Val::Bool),
            (PinType::Vec3 | PinType::Color, Some(v), _) => bayleaf_graph::as_triple(v).map(Val::Vector),
            (_, _, PinDefault::Float(v)) => Some(Val::Number(f64::from(v))),
            (_, _, PinDefault::Int(v)) => Some(Val::Whole(v)),
            (_, _, PinDefault::Bool(v)) => Some(Val::Bool(v)),
            (_, _, PinDefault::Vec3(v) | PinDefault::Color(v)) => Some(Val::Vector(v)),
            _ => None,
        };
        val.map_or(Expr::Unset, Expr::Const)
    }

    /// Places a data node and those it reads; its index.
    fn data(&mut self, node: &Node) -> Option<usize> {
        if let Some(index) = self.data_placed.get(&node.id) {
            return Some(*index);
        }
        if is_tree_node(&node.kind) || node.kind == "root" {
            return None;
        }
        let index = self.tree.data.len();
        self.data_placed.insert(node.id, index);
        self.tree.data.push(DataNode { id: node.id, data: Data::ThisObject });
        let data = match node.kind.as_str() {
            "value" => Data::Value(text(node, "name")),
            "findObject" => Data::Find(self.find(node)),
            "positionOf" => Data::PositionOf(self.input(node, "object")),
            "distance" => Data::Distance(self.input(node, "a"), self.input(node, "b")),
            "compare" => {
                let test = text(node, "test");
                let test = match TESTS.iter().position(|t| *t == test).unwrap_or(0) {
                    0 => Test::Greater,
                    1 => Test::Less,
                    2 => Test::AtLeast,
                    3 => Test::AtMost,
                    4 => Test::Equal,
                    _ => Test::NotEqual,
                };
                Data::Compare(self.input(node, "a"), test, self.input(node, "b"))
            }
            "and" => Data::And(self.input(node, "a"), self.input(node, "b")),
            "or" => Data::Or(self.input(node, "a"), self.input(node, "b")),
            "not" => Data::Not(self.input(node, "in")),
            "sight" => {
                let range = self.range(node);
                let angle = self.setting_number(node, "angle").clamp(0.0, 360.0);
                let eye = self.setting_number(node, "eye").clamp(-1000.0, 1000.0);
                let (keep_object, keep_place) = self.keeps(node);
                Data::Sight { spec: SightSpec { find: self.find(node), range, angle, eye }, keep_object, keep_place }
            }
            "hearing" => {
                let range = self.range(node);
                let (keep_object, keep_place) = self.keeps(node);
                Data::Hearing { spec: HearingSpec { range, listen: text(node, "listen") }, keep_object, keep_place }
            }
            _ => Data::ThisObject,
        };
        if let Some(slot) = self.tree.data.get_mut(index) {
            slot.data = data;
        }
        Some(index)
    }

    fn range(&mut self, node: &Node) -> f32 {
        let range = self.setting_number(node, "range");
        if !(range > 0.0 && range <= MAX_RANGE) {
            self.problems.push(Problem::on(node.id, format!("Range must be more than 0 and at most {MAX_RANGE}")));
        }
        range.clamp(0.0, MAX_RANGE)
    }

    fn find(&mut self, node: &Node) -> Find {
        let what = text(node, "what");
        if what.is_empty() {
            self.problems.push(Problem::on(node.id, "say what it looks for in Named"));
        }
        let find = text(node, "find");
        match FIND.iter().position(|f| *f == find).unwrap_or(0) {
            0 => Find::Tag(what),
            1 => Find::Name(what),
            _ => Find::Component(what),
        }
    }

    /// The object and vector values a sense keeps what it finds in.
    fn keeps(&mut self, node: &Node) -> (Option<String>, Option<String>) {
        let mut keep = |setting: &str, ty: VariableType| {
            let name = text(node, setting);
            if name.is_empty() {
                return None;
            }
            let declared = self.declared(node.id, &name)?;
            if declared != ty {
                self.problems
                    .push(Problem::on(node.id, format!("{name} is a {} value; it keeps a {}", declared.label().to_lowercase(), ty.label().to_lowercase())));
            }
            Some(name)
        };
        (keep("keepObject", VariableType::Object), keep("keepPlace", VariableType::Vector))
    }
}

fn text(node: &Node, name: &str) -> String {
    match node.values.get(name).and_then(Value::as_str) {
        Some(t) => t.to_owned(),
        None => CATALOG
            .get(&node.kind)
            .and_then(|d| d.setting(name))
            .map(|s| match s.kind {
                bayleaf_graph::SettingKind::Text(t) | bayleaf_graph::SettingKind::Name(t) => t.to_owned(),
                bayleaf_graph::SettingKind::Choice(c) => c.first().map_or(String::new(), |c| (*c).to_owned()),
                _ => String::new(),
            })
            .unwrap_or_default(),
    }
}

/// The tree values by name, as they start.
pub fn start_values(tree: &Tree) -> BTreeMap<String, Val> {
    tree.values.iter().map(|v| (v.name.clone(), v.start)).collect()
}

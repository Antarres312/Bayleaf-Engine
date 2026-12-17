//! [`compile`] turns a behaviour graph into a [`Tree`]: its nodes in the order they run, each with
//! its children, and the data nodes their inputs read, as [`Expr`]essions.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bayleaf_graph::{Graph, Node, PinDefault, PinType, Problem, Shape, VariableType};
use serde_json::Value;

use crate::catalog::{CASES, FIND, LIST_KINDS, MAP_KINDS, STOPS, TESTS, TEXT_TESTS, VALUE_KINDS, VALUE_TYPES, item_of, registered};

mod registered;

pub use registered::{DataStep, KindCompiler, KindStep, TaskStep};

/// Most tree values a tree declares.
pub const MAX_VALUES: usize = 256;
/// Most children a Weighted Choice weighs.
const MAX_WEIGHTS: usize = 64;
/// Most times a Repeat or Retry counts.
pub const MAX_TIMES: f32 = 1_000_000.0;
/// Farthest a sense reaches.
pub const MAX_RANGE: f32 = 10_000.0;

/// Longest text a text or file tree value holds, in bytes.
pub const MAX_TEXT: usize = 1024;
/// Most items a list tree value holds, and most keys a map tree value holds.
pub const MAX_ITEMS: usize = bayleaf_graph::MAX_ITEMS;

/// A value of the tree: what tree values hold and data pins carry. Text and lists are shared, so
/// passing one on (reading a list, a node's output) copies nothing; a list changed while another
/// holds it is copied then, so each keeps what it had.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Number(f64),
    Whole(i32),
    Bool(bool),
    Vector([f32; 3]),
    Object(Option<bayleaf_core::StableId>),
    /// Text, or a file of the project by its path (empty for none).
    Text(Arc<str>),
    /// Values of one type, in order: never lists or maps themselves.
    List(Arc<Vec<Val>>),
    /// Values of one type under text keys, in the keys' order: never lists or maps themselves.
    Map(Arc<BTreeMap<String, Val>>),
}

impl Val {
    /// What a tree value of `ty` starts at when nothing says.
    pub fn zero(ty: VariableType) -> Val {
        match ty.stored() {
            VariableType::WholeNumber => Val::Whole(0),
            VariableType::TrueFalse => Val::Bool(false),
            VariableType::Vector | VariableType::Color => Val::Vector([0.0; 3]),
            VariableType::Object => Val::Object(None),
            VariableType::Text => Val::Text(Arc::from("")),
            _ => Val::Number(0.0),
        }
    }

    /// What a tree value of `ty` in `shape` starts at when nothing says: an empty list or map for
    /// a list or map.
    pub fn zero_of(ty: VariableType, shape: Shape) -> Val {
        match shape {
            Shape::List => Val::List(Arc::new(Vec::new())),
            Shape::Map => Val::Map(Arc::new(BTreeMap::new())),
            Shape::Single => Val::zero(ty),
        }
    }

    /// A start value from a file, as `ty` (zero where it does not fit).
    pub fn from_json(ty: VariableType, value: &Value) -> Val {
        match ty.stored() {
            VariableType::WholeNumber => value.as_i64().and_then(|n| i32::try_from(n).ok()).map_or(Val::Whole(0), Val::Whole),
            VariableType::TrueFalse => Val::Bool(value.as_bool().unwrap_or(false)),
            VariableType::Vector | VariableType::Color => Val::Vector(bayleaf_graph::as_triple(value).unwrap_or([0.0; 3])),
            VariableType::Object => Val::Object(None),
            VariableType::Text => Val::Text(Arc::from(value.as_str().filter(|t| ty.fits(&Value::from(*t))).unwrap_or(""))),
            _ => Val::Number(value.as_f64().unwrap_or(0.0)),
        }
    }

    /// A start value from a file, as `ty` in `shape`: a list's items, or a map's values under
    /// their keys, each as [`Val::from_json`] reads them.
    pub fn from_json_shaped(ty: VariableType, shape: Shape, value: &Value) -> Val {
        match shape {
            Shape::Single => Val::from_json(ty, value),
            Shape::List => {
                let items = value.as_array().map(|items| items.iter().take(MAX_ITEMS).map(|v| Val::from_json(ty, v)).collect()).unwrap_or_default();
                Val::List(Arc::new(items))
            }
            Shape::Map => {
                let entries = value.as_object().map(|entries| {
                    entries.iter().filter(|(k, _)| k.len() <= MAX_TEXT).take(MAX_ITEMS).map(|(k, v)| (k.clone(), Val::from_json(ty, v))).collect()
                });
                Val::Map(Arc::new(entries.unwrap_or_default()))
            }
        }
    }

    /// The value as a number: a whole number widens, true is 1; a vector, object, text, list or
    /// map is 0.
    pub fn number(&self) -> f64 {
        match self {
            Val::Number(n) => *n,
            Val::Whole(n) => f64::from(*n),
            Val::Bool(b) => f64::from(u8::from(*b)),
            Val::Vector(_) | Val::Object(_) | Val::Text(_) | Val::List(_) | Val::Map(_) => 0.0,
        }
    }

    /// Whether the value is true: true, an object that is there, text, a list or a map that is
    /// not empty, a number that is not 0.
    pub fn truth(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Object(o) => o.is_some(),
            Val::Text(t) => !t.is_empty(),
            Val::List(items) => !items.is_empty(),
            Val::Map(entries) => !entries.is_empty(),
            other => other.number() != 0.0,
        }
    }

    /// The value as a vector: a number fills all three parts.
    pub fn vector(&self) -> [f32; 3] {
        match self {
            Val::Vector(v) => *v,
            Val::Object(_) | Val::Text(_) | Val::List(_) | Val::Map(_) => [0.0; 3],
            other => [other.number() as f32; 3],
        }
    }

    pub fn object(&self) -> Option<bayleaf_core::StableId> {
        match self {
            Val::Object(o) => *o,
            _ => None,
        }
    }

    /// The value's text; empty for a value that is not text.
    pub fn text(&self) -> &str {
        match self {
            Val::Text(t) => t,
            _ => "",
        }
    }

    /// The value as `ty` holds it (a number rounds to a whole number, toward the nearest).
    pub fn as_type(&self, ty: VariableType) -> Val {
        match ty.stored() {
            VariableType::WholeNumber => match self {
                Val::Whole(n) => Val::Whole(*n),
                other => Val::Whole(other.number().round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32),
            },
            VariableType::TrueFalse => Val::Bool(self.truth()),
            VariableType::Vector | VariableType::Color => Val::Vector(self.vector()),
            VariableType::Object => Val::Object(self.object()),
            VariableType::Text => Val::Text(match self {
                Val::Text(t) => Arc::clone(t),
                _ => Arc::from(""),
            }),
            _ => Val::Number(self.number()),
        }
    }

    /// The value as one value of `ty` holds it, or why it cannot: an object goes only into an
    /// object, text only into text (a file's path only into a file of its kind), and numbers,
    /// true/false and vectors into each other.
    pub fn fit(&self, ty: VariableType) -> Result<Val, String> {
        let label = ty.label().to_lowercase();
        match (ty.stored(), self) {
            (_, Val::List(_)) => return Err(format!("a list does not go into a {label}")),
            (_, Val::Map(_)) => return Err(format!("a map does not go into a {label}")),
            (VariableType::Object, Val::Object(_)) | (VariableType::Text, Val::Text(_)) => {}
            (VariableType::Object, _) => return Err("that is not an object".to_owned()),
            (VariableType::Text, _) => return Err(format!("that is not {}", if ty.is_file() { "a file's path" } else { "text" })),
            (_, Val::Object(_)) => return Err(format!("an object does not go into a {label}")),
            (_, Val::Text(_)) => return Err(format!("text does not go into a {label}")),
            _ => {}
        }
        if let Val::Text(text) = self {
            if text.len() > MAX_TEXT {
                return Err(format!("text is at most {MAX_TEXT} bytes"));
            }
            if ty.is_file() && !ty.fits(&Value::from(&**text)) {
                return Err(format!("{text} is not a {} file ({})", label, ty.extensions().iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", ")));
            }
        }
        Ok(self.as_type(ty))
    }

    /// The value as a value of `ty` in `shape` holds it, or why it cannot: a list's items, or a
    /// map's values, each as [`Val::fit`] puts them.
    pub fn fit_shaped(&self, ty: VariableType, shape: Shape) -> Result<Val, String> {
        match shape {
            Shape::Single => return self.fit(ty),
            Shape::Map => return self.fit_map(ty),
            Shape::List => {}
        }
        let Val::List(items) = self else { return Err(format!("that is not a {}", ty.list_label().to_lowercase())) };
        if items.len() > MAX_ITEMS {
            return Err(format!("a list holds at most {MAX_ITEMS} items"));
        }
        // A list whose items fit already is shared as it is.
        if items.iter().all(|item| item.fit(ty).is_ok_and(|fitted| fitted == *item)) {
            return Ok(self.clone());
        }
        let items: Result<Vec<Val>, String> = items.iter().map(|item| item.fit(ty)).collect();
        Ok(Val::List(Arc::new(items?)))
    }

    /// The value as a map of `ty` holds it, or why it cannot: at most [`MAX_ITEMS`] keys of at most
    /// [`MAX_TEXT`] bytes, each value as [`Val::fit`] puts it.
    fn fit_map(&self, ty: VariableType) -> Result<Val, String> {
        let Val::Map(entries) = self else { return Err(format!("that is not a {}", ty.map_label(VariableType::Text).to_lowercase())) };
        if entries.len() > MAX_ITEMS {
            return Err(format!("a map holds at most {MAX_ITEMS} keys"));
        }
        if entries.keys().any(|k| k.len() > MAX_TEXT) {
            return Err(format!("a key is at most {MAX_TEXT} bytes"));
        }
        // A map whose values fit already is shared as it is.
        if entries.values().all(|v| v.fit(ty).is_ok_and(|fitted| fitted == *v)) {
            return Ok(self.clone());
        }
        let entries: Result<BTreeMap<String, Val>, String> = entries.iter().map(|(k, v)| Ok((k.clone(), v.fit(ty)?))).collect();
        Ok(Val::Map(Arc::new(entries?)))
    }

    /// Whether two values of one type are the same: numbers within a millionth of their size.
    pub fn same(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Number(_) | Val::Whole(_), Val::Number(_) | Val::Whole(_)) => close(self.number(), other.number()),
            (Val::Vector(a), Val::Vector(b)) => a.iter().zip(b).all(|(a, b)| close(f64::from(*a), f64::from(*b))),
            _ => self == other,
        }
    }

    /// The value as JSON: a number, true or false, three numbers, an object's id (`null` for
    /// none), text, or a list of these, or an object of these under its keys for a map.
    pub fn to_json(&self) -> Value {
        match self {
            Val::Number(n) => serde_json::json!(n),
            Val::Whole(n) => serde_json::json!(n),
            Val::Bool(b) => serde_json::json!(b),
            Val::Vector(v) => serde_json::json!(v),
            Val::Object(o) => o.map_or(Value::Null, |id| Value::from(id.to_string())),
            Val::Text(t) => Value::from(&**t),
            Val::List(items) => Value::Array(items.iter().map(Val::to_json).collect()),
            Val::Map(entries) => Value::Object(entries.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()),
        }
    }
}

/// Whether two numbers are equal within a millionth of their size (or of 1).
pub(crate) fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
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

/// The tests of Compare Text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTest {
    Same,
    NotSame,
    Contains,
    StartsWith,
    EndsWith,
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
    /// Compare Text: A and B by `test`, upper and lower case the same when `fold`.
    CompareText {
        a: Expr,
        test: TextTest,
        b: Expr,
        fold: bool,
    },
    /// List Item: the list value `name`'s item at `index`.
    ListItem {
        name: String,
        index: Expr,
    },
    /// List Length: how many items the list value `name` holds.
    ListLength(String),
    /// List Contains: whether the list value `name` holds `value`, and where first.
    ListContains {
        name: String,
        value: Expr,
    },
    /// Map Value: the value the map value `name` holds under `key`, and whether it holds one.
    MapValue {
        name: String,
        key: Expr,
    },
    /// Map Count: how many keys the map value `name` holds.
    MapCount(String),
    /// Map Keys: the keys of the map value `name`, in order, as a list of text.
    MapKeys(String),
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
        /// Sound Value: when linked, the sound file to play in place of `sound`.
        from: Expr,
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
        /// Prefab Value: when linked, the prefab to place in place of `prefab`.
        from: Expr,
        position: Expr,
        keep: Option<String>,
    },
    RunFunction {
        function: String,
        wait: bool,
    },
    /// Add to List: `value` at the end of the list value `name`.
    ListAdd {
        name: String,
        value: Expr,
    },
    /// Remove from List: the item of the list value `name` at `index`.
    ListRemove {
        name: String,
        index: Expr,
    },
    /// Remove Value from List: the first item of the list value `name` equal to `value`.
    ListRemoveValue {
        name: String,
        value: Expr,
    },
    /// Clear List: every item of the list value `name`.
    ListClear(String),
    /// Set Map Value: `value` under `key` in the map value `name`.
    MapSet {
        name: String,
        key: Expr,
        value: Expr,
    },
    /// Remove from Map: the key `key` and its value out of the map value `name`.
    MapRemove {
        name: String,
        key: Expr,
    },
    /// Clear Map: every key of the map value `name`.
    MapClear(String),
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
                | Kind::ListAdd { .. }
                | Kind::ListRemove { .. }
                | Kind::ListRemoveValue { .. }
                | Kind::ListClear(_)
                | Kind::MapSet { .. }
                | Kind::MapRemove { .. }
                | Kind::MapClear(_)
        )
    }
}

/// A change to a list tree value: by a list task, a script or an agent.
#[derive(Clone, Debug, PartialEq)]
pub enum ListChange {
    /// At the end.
    Add(Val),
    /// At the index (from 0), the items from there on moving along; the end is fine, past it is not.
    Insert(usize, Val),
    /// In place of the item at the index.
    Replace(usize, Val),
    /// The item at the index out, the items after it moving back.
    Remove(usize),
    Clear,
}

/// A change to a map tree value: by a map task, a script or an agent.
#[derive(Clone, Debug, PartialEq)]
pub enum MapChange {
    /// The value under the key, in place of what was there.
    Set(String, Val),
    /// The key and its value out.
    Remove(String),
    Clear,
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

/// A tree value: its name, its type (of each item, for a list), whether it is one value or a list,
/// and what it starts at.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueDecl {
    pub name: String,
    pub ty: VariableType,
    pub shape: Shape,
    pub start: Val,
}

impl ValueDecl {
    /// Its type as `behaviour.get` and pins name it: `number`, `text`, `list:object`, a map's with
    /// its keys' type, `map:text:number`.
    pub fn code(&self) -> String {
        self.ty.shaped_code(self.shape, VariableType::Text)
    }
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
    registered().get(kind).is_some_and(|d| d.inputs.iter().any(|p| p.ty == PinType::Behaviour))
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
        if VALUE_KINDS.contains(&node.kind.as_str()) || LIST_KINDS.contains(&node.kind.as_str()) || MAP_KINDS.contains(&node.kind.as_str()) {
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
            if v.shape == Shape::Map && v.key != VariableType::Text {
                self.problems.push(Problem::graph(format!(
                    "the tree value {} is a map by {}; a tree's maps have text keys",
                    v.name,
                    v.key.label().to_lowercase()
                )));
            } else if !VALUE_TYPES.contains(&v.ty) {
                self.problems.push(Problem::graph(format!(
                    "the tree value {} is {}; tree values are numbers, whole numbers, true/false, vectors, objects, text or files, or lists or maps of them",
                    v.name,
                    v.ty.label().to_lowercase()
                )));
            }
            let start = Val::from_json_shaped(v.ty, v.shape, &v.start);
            self.tree.values.push(ValueDecl { name: v.name.clone(), ty: v.ty, shape: v.shape, start });
        }
    }

    /// The type and shape of the tree value `name`, or a problem on `node`.
    fn declared(&mut self, node: u32, name: &str) -> Option<(VariableType, Shape)> {
        if name.is_empty() {
            self.problems.push(Problem::on(node, "name a tree value"));
            return None;
        }
        match self.graph.variable(name) {
            Some(v) => Some((v.ty, v.shape)),
            None => {
                self.problems.push(Problem::on(node, format!("there is no tree value {name}: declare it in the tree's Values")));
                None
            }
        }
    }

    /// A node that names a tree value: it must be declared, and hold what the node holds (a list
    /// node, a list; a map node, a map).
    fn value_node(&mut self, node: &Node) {
        let name = text(node, "name");
        let Some(declared) = self.declared(node.id, &name) else { return };
        let held = item_of(node);
        if LIST_KINDS.contains(&node.kind.as_str()) && declared.1 != Shape::List {
            self.problems.push(Problem::on(node.id, format!("{name} is a {} value, not a list: list nodes work on lists", shaped_label(declared))));
        } else if MAP_KINDS.contains(&node.kind.as_str()) && declared.1 != Shape::Map {
            self.problems.push(Problem::on(node.id, format!("{name} is a {} value, not a map: map nodes work on maps", shaped_label(declared))));
        } else if declared != held {
            self.problems.push(Problem::on(
                node.id,
                format!("{name} is a {} value, but this node holds a {} (choose the value again)", shaped_label(declared), shaped_label(held)),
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
        let pin = if registered().get(&node.kind).is_some_and(|d| d.output("child").is_some()) { "child" } else { "children" };
        let children = self.children(node, pin);
        let single = pin == "child";
        if single && children.len() != 1 {
            let label = registered().get(&node.kind).map_or("this node", |d| d.label);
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
                Kind::PlaySound { sound: text(node, "sound"), from: self.input(node, "soundValue"), volume: self.input(node, "volume"), heard }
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
                let from = self.input(node, "prefabValue");
                // A linked Prefab Value says which prefab when it runs.
                if from == Expr::Unset && !prefab.to_ascii_lowercase().ends_with(".bprefab") {
                    self.problems.push(Problem::on(id, "choose a prefab (.bprefab) to spawn, or link a prefab value into Prefab Value"));
                }
                let keep = Some(text(node, "keep")).filter(|k| !k.is_empty());
                if let Some(name) = &keep
                    && self.declared(id, name).is_some_and(|t| t != (VariableType::Object, Shape::Single))
                {
                    self.problems.push(Problem::on(id, format!("Keep In names {name}, which is not an object value")));
                }
                Kind::Spawn { prefab, from, position: self.input(node, "position"), keep }
            }
            "runFunction" => {
                let function = text(node, "function");
                if function.is_empty() || function.len() > 58 || !function.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    self.problems.push(Problem::on(id, "name the function to run: letters, digits and _ (at most 58)"));
                }
                Kind::RunFunction { function, wait: text(node, "finish") == "When the Script Says" }
            }
            "listAdd" => Kind::ListAdd { name: text(node, "name"), value: self.input(node, "value") },
            "listRemove" => Kind::ListRemove { name: text(node, "name"), index: self.input(node, "index") },
            "listRemoveValue" => Kind::ListRemoveValue { name: text(node, "name"), value: self.input(node, "value") },
            "listClear" => Kind::ListClear(text(node, "name")),
            "mapSet" => Kind::MapSet { name: text(node, "name"), key: self.input(node, "key"), value: self.input(node, "value") },
            "mapRemove" => Kind::MapRemove { name: text(node, "name"), key: self.input(node, "key") },
            "mapClear" => Kind::MapClear(text(node, "name")),
            other => match registered::task(self, id, other) {
                Some(Ok(kind)) => kind,
                Some(Err(problem)) => {
                    self.problems.push(problem);
                    Kind::Sequence
                }
                // A Sequence, or a kind this tree does not know (the model refuses those).
                None => Kind::Sequence,
            },
        }
    }

    fn setting_number(&self, node: &Node, name: &str) -> f32 {
        let default = registered().get(&node.kind).and_then(|d| d.setting(name)).map_or(0.0, |s| match s.kind {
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
            let def = registered().def_of(from);
            let out = def.and_then(|d| d.outputs.iter().find(|p| p.name == link.from.pin)).map_or("value", |p| p.name);
            return Expr::Out { node: index, pin: out };
        }
        let Some(def) = registered().def_of(node) else { return Expr::Unset };
        let Some(pin_def) = def.input(pin) else { return Expr::Unset };
        let stored = node.values.get(pin);
        let val = match (pin_def.ty, stored, pin_def.default) {
            (PinType::Float, Some(v), _) => v.as_f64().map(Val::Number),
            (PinType::Int, Some(v), _) => v.as_i64().and_then(|n| i32::try_from(n).ok()).map(Val::Whole),
            (PinType::Bool, Some(v), _) => v.as_bool().map(Val::Bool),
            (PinType::Vec3 | PinType::Color, Some(v), _) => bayleaf_graph::as_triple(v).map(Val::Vector),
            (PinType::Text, Some(v), _) => v.as_str().map(|t| Val::Text(Arc::from(t))),
            (_, _, PinDefault::Float(v)) => Some(Val::Number(f64::from(v))),
            (_, _, PinDefault::Int(v)) => Some(Val::Whole(v)),
            (_, _, PinDefault::Bool(v)) => Some(Val::Bool(v)),
            (_, _, PinDefault::Vec3(v) | PinDefault::Color(v)) => Some(Val::Vector(v)),
            (_, _, PinDefault::Text(v)) => Some(Val::Text(Arc::from(v))),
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
            "compareText" => {
                let test = text(node, "test");
                let test = match TEXT_TESTS.iter().position(|t| *t == test).unwrap_or(0) {
                    0 => TextTest::Same,
                    1 => TextTest::NotSame,
                    2 => TextTest::Contains,
                    3 => TextTest::StartsWith,
                    _ => TextTest::EndsWith,
                };
                let fold = CASES.iter().position(|c| *c == text(node, "case")) == Some(1);
                Data::CompareText { a: self.input(node, "a"), test, b: self.input(node, "b"), fold }
            }
            "listItem" => Data::ListItem { name: text(node, "name"), index: self.input(node, "index") },
            "listLength" => Data::ListLength(text(node, "name")),
            "listContains" => Data::ListContains { name: text(node, "name"), value: self.input(node, "value") },
            "mapValue" => Data::MapValue { name: text(node, "name"), key: self.input(node, "key") },
            "mapCount" => Data::MapCount(text(node, "name")),
            "mapKeys" => Data::MapKeys(text(node, "name")),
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
            other => match registered::data(self, node.id, other) {
                Some(Ok(data)) => data,
                Some(Err(problem)) => {
                    self.problems.push(problem);
                    Data::ThisObject
                }
                None => Data::ThisObject,
            },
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
            if declared != (ty, Shape::Single) {
                self.problems.push(Problem::on(node.id, format!("{name} is a {} value; it keeps a {}", shaped_label(declared), ty.label().to_lowercase())));
            }
            Some(name)
        };
        (keep("keepObject", VariableType::Object), keep("keepPlace", VariableType::Vector))
    }
}

fn text(node: &Node, name: &str) -> String {
    match node.values.get(name).and_then(Value::as_str) {
        Some(t) => t.to_owned(),
        None => registered()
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

/// A type and shape as messages name it: `number`, `list of text`, `map from text to number`.
pub(crate) fn shaped_label((ty, shape): (VariableType, Shape)) -> String {
    match shape {
        Shape::List => ty.list_label().to_lowercase(),
        Shape::Map => ty.map_label(VariableType::Text).to_lowercase(),
        Shape::Single => ty.label().to_lowercase(),
    }
}

/// The tree values by name, as they start.
pub fn start_values(tree: &Tree) -> BTreeMap<String, Val> {
    tree.values.iter().map(|v| (v.name.clone(), v.start.clone())).collect()
}

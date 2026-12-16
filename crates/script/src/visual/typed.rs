//! One node per job: Variable, Set Variable, Property and Set Property read and set a variable or
//! property of any type. The type of the one a node names is kept on the node (`item`, as list and
//! map nodes keep what they hold), and its Value pin takes that type; changing a declaration's type
//! changes only the pin, never the node's kind.
//!
//! Before version 9 each type had nodes of its own (Vector Variable, Set Whole Number Property, …);
//! a file from then is upgraded to these nodes. The compiler still works on the typed nodes: it
//! compiles a copy of the graph where each node is the typed node of its type again.
//!
//! Interface Value and Set Interface Value do the same for an element's number or text (their
//! `type`): before version 12, Interface Text and Set Interface Text were nodes of their own.

use std::borrow::Cow;

use bayleaf_graph::{ComponentType, Graph, Node, NodeDef, PinDef, PinType, Problem, VariableType};

use super::{CATALOG, TYPED_NODES, typed_property_kinds, typed_variable_kinds};

/// Variable (reads) and Set Variable.
pub const VARIABLE_KINDS: [&str; 2] = ["variable", "setVariable"];
/// Property (reads) and Set Property.
pub const PROPERTY_KINDS: [&str; 2] = ["property", "setProperty"];

/// Interface Value (reads) and Set Interface Value.
pub const INTERFACE_KINDS: [&str; 2] = ["interfaceValue", "setInterfaceValue"];
/// What they are when their `type` is Text, as nodes before version 12 were.
const INTERFACE_TEXT_KINDS: [&str; 2] = ["interfaceText", "setInterfaceText"];

/// Whether an Interface Value or Set Interface Value node reads or sets text.
pub fn interface_text(node: &Node) -> bool {
    node.values.get("type").and_then(serde_json::Value::as_str) == Some("Text")
}

fn is_variable(kind: &str) -> bool {
    VARIABLE_KINDS.contains(&kind)
}

fn is_property(kind: &str) -> bool {
    PROPERTY_KINDS.contains(&kind)
}

/// The type a Variable, Set Variable, Property or Set Property node holds (its `item`); a number
/// when it says none.
pub fn item_type(node: &Node) -> VariableType {
    node.values.get("item").and_then(|v| v.as_array()?.first()?.as_str().and_then(VariableType::from_code)).unwrap_or(VariableType::Number)
}

/// The `item` value of a node holding `ty`.
pub fn item_value(ty: VariableType) -> serde_json::Value {
    serde_json::json!([ty.code()])
}

/// The type a variable or property node reads or sets: a unified node's `item`, or an old typed
/// node's own type. `None` for other nodes.
pub fn node_type(node: &Node) -> Option<VariableType> {
    if is_variable(&node.kind) || is_property(&node.kind) {
        return Some(item_type(node));
    }
    unified_of(&node.kind).map(|(_, ty)| ty)
}

/// The unified node an old typed kind became, and the type it held (`flag` is a true/false
/// Variable). The unified kinds map to themselves, holding numbers.
pub fn unified_of(kind: &str) -> Option<(&'static str, VariableType)> {
    VariableType::ALL.into_iter().find_map(|ty| {
        let (variables, properties) = (typed_variable_kinds(ty), typed_property_kinds(ty));
        if let Some(at) = variables.iter().position(|k| *k == kind) {
            return Some((VARIABLE_KINDS[at], ty));
        }
        properties.iter().position(|k| *k == kind).map(|at| (PROPERTY_KINDS[at], ty))
    })
}

/// The typed kind a unified node stands for: a Variable holding a vector is `vectorVariable`.
fn typed_kind(node: &Node) -> Option<&'static str> {
    if let Some(at) = INTERFACE_KINDS.iter().position(|k| *k == node.kind) {
        return Some(if interface_text(node) { INTERFACE_TEXT_KINDS[at] } else { INTERFACE_KINDS[at] });
    }
    let ty = item_type(node);
    let pair = if is_variable(&node.kind) {
        typed_variable_kinds(ty)
    } else if is_property(&node.kind) {
        typed_property_kinds(ty)
    } else {
        return None;
    };
    Some(if node.kind.starts_with("set") { pair[1] } else { pair[0] })
}

/// Unified nodes' definitions made so far, by unified kind and the typed kind they stand for.
static MADE: std::sync::Mutex<Vec<(&'static str, &'static str, &'static NodeDef)>> = std::sync::Mutex::new(Vec::new());

/// The pins a unified node takes from its type (the catalog's are a number's), and an old typed
/// node's own definition, which only the compiler's copy of a graph holds.
pub(super) fn variant(node: &Node) -> Option<&'static NodeDef> {
    let def = plain_variant(node)?;
    match item_type(node) {
        VariableType::Component(Some(ty)) if def.inputs.iter().chain(def.outputs).any(|p| p.ty == PinType::Component) => retyped(def, ty),
        _ => Some(def),
    }
}

/// Definitions whose Component pins hold one type, by the definition they retype and the type.
static RETYPED: std::sync::Mutex<Vec<(usize, ComponentType, &'static NodeDef)>> = std::sync::Mutex::new(Vec::new());

/// `def` with its Component pins of type `ty`: a Variable of a Character gives a Character.
fn retyped(def: &'static NodeDef, ty: ComponentType) -> Option<&'static NodeDef> {
    let key = std::ptr::from_ref(def) as usize;
    let mut made = RETYPED.lock().ok()?;
    if let Some((_, _, made)) = made.iter().find(|(d, t, _)| *d == key && *t == ty) {
        return Some(made);
    }
    let pins = |pins: &'static [PinDef]| -> &'static [PinDef] {
        Box::leak(pins.iter().map(|p| if p.ty == PinType::Component { PinDef { ty: PinType::ComponentOf(ty), ..*p } } else { *p }).collect::<Box<[_]>>())
    };
    // At most one per definition and component type, and types are bounded, so the leak is too.
    let def: &'static NodeDef = Box::leak(Box::new(NodeDef { inputs: pins(def.inputs), outputs: pins(def.outputs), ..*def }));
    made.push((key, ty, def));
    Some(def)
}

/// The definition a unified node takes from its type, before a component type retypes it.
fn plain_variant(node: &Node) -> Option<&'static NodeDef> {
    if let Some(def) = TYPED_NODES.iter().find(|d| d.kind == node.kind) {
        return Some(def);
    }
    let typed = typed_kind(node).filter(|k| *k != node.kind)?;
    let base = CATALOG.nodes.iter().find(|d| d.kind == node.kind)?;
    let typed_def = TYPED_NODES.iter().find(|d| d.kind == typed)?;
    let mut made = MADE.lock().ok()?;
    if let Some((_, _, def)) = made.iter().find(|(kind, t, _)| *kind == base.kind && *t == typed) {
        return Some(def);
    }
    let def = NodeDef { inputs: typed_def.inputs, outputs: typed_def.outputs, ..*base };
    // At most one per unified kind and type, so the leak is bounded.
    let def: &'static NodeDef = Box::leak(Box::new(def));
    made.push((base.kind, typed, def));
    Some(def)
}

/// The type a unified node's name is declared with: a single variable or property of the script.
/// What its `item` should say; `None` when the name is declared nowhere (or as a list or map).
pub fn named_type(graph: &Graph, node: &Node) -> Option<VariableType> {
    let name = node.values.get("name")?.as_str()?;
    if is_variable(&node.kind) {
        graph.variable(name).filter(|v| v.shape.is_single()).map(|v| v.ty)
    } else if is_property(&node.kind) {
        graph.property(name).filter(|p| p.shape.is_single()).map(|p| p.ty)
    } else {
        None
    }
}

/// A unified node holding another type than its name is declared with: the `graph.*` commands keep
/// them in step, so only a file written by hand gets here.
pub(super) fn mismatched(graph: &Graph) -> Vec<Problem> {
    graph
        .nodes
        .iter()
        .filter_map(|node| {
            let declared = named_type(graph, node)?;
            let held = item_type(node);
            (declared != held).then(|| {
                let name = node.values.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
                let what = if is_variable(&node.kind) { "variable" } else { "property" };
                Problem::on(
                    node.id,
                    format!(
                        "{name} is a {} {what}, but this node holds a {} (choose the {what} again)",
                        declared.label().to_lowercase(),
                        held.label().to_lowercase()
                    ),
                )
            })
        })
        .collect()
}

/// The graph the compiler reads: each unified node as the typed node of its type.
pub(super) fn typed(graph: &Graph) -> Cow<'_, Graph> {
    if !graph.nodes.iter().any(|n| typed_kind(n).is_some_and(|k| k != n.kind)) {
        return Cow::Borrowed(graph);
    }
    let mut copy = graph.clone();
    for node in &mut copy.nodes {
        if let Some(kind) = typed_kind(node) {
            kind.clone_into(&mut node.kind);
        }
    }
    Cow::Owned(copy)
}

/// Version 12: Interface Text and Set Interface Text become Interface Value and Set Interface Value
/// of text; their pins and links stay.
pub(super) fn upgrade_interface(graph: &mut Graph) {
    for node in &mut graph.nodes {
        if let Some(at) = INTERFACE_TEXT_KINDS.iter().position(|k| *k == node.kind) {
            INTERFACE_KINDS[at].clone_into(&mut node.kind);
            node.values.insert("type".to_owned(), serde_json::json!("Text"));
        }
    }
}

/// Version 9: each old typed node becomes the unified node of its job, holding its type.
pub(super) fn upgrade(graph: &mut Graph) {
    for node in &mut graph.nodes {
        if let Some((kind, ty)) = unified_of(&node.kind) {
            kind.clone_into(&mut node.kind);
            if ty != VariableType::Number {
                node.values.insert("item".to_owned(), item_value(ty));
            }
        }
    }
}

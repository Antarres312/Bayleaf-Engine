//! Calling a function of another script through its component. Call Function with a component
//! linked (and the script whose function it is in `script`, with the scripts it derives from in
//! `bases`) sends that component the message `invoke:` and the function's name, its inputs as the
//! message's values, after this step; the script answers by running the function. What the
//! function gives back stays with it: such a call has no outputs. Unlinked, Call Function runs a
//! function of this script and gives its outputs back, as before.
//!
//! A script lists the functions others can call in its description (`functions`: each its name,
//! inputs and outputs as `name:type`, and whether a behaviour tree's Run Function can call it,
//! `tree`). A visual script lists its own and answers `invoke:` itself; a Rust script lists what it
//! answers (`docs/script-abi.md`).

use std::fmt::Write as _;

use bayleaf_graph::{Graph, Problem, VariableType};
use serde_json::{Value, json};

use super::{Compiler, as_component, component_handle, component_script};

/// What the message calling a function of another script starts with.
pub const INVOKE_PREFIX: &str = "invoke:";

/// Whether another script can call `function` through its component: each input one value a
/// message carries (not a list, a map or a component).
pub(super) fn invokable(function: &bayleaf_graph::Function) -> bool {
    function.inputs.iter().all(|p| p.shape.is_single() && !p.ty.is_component())
}

/// The functions a visual script lists in its description: those another script can call, and
/// those a behaviour tree can.
pub(super) fn described_functions(graph: &Graph) -> Vec<Value> {
    graph
        .functions
        .iter()
        .filter(|f| invokable(f) || super::answers_call(f))
        .map(|f| {
            json!({
                "name": f.name,
                "inputs": bayleaf_graph::param_pins(&f.inputs),
                "outputs": bayleaf_graph::param_pins(&f.outputs),
                "invoke": invokable(f),
                "tree": super::answers_call(f),
            })
        })
        .collect()
}

/// The answers to `invoke:` messages: each function another script can call runs with the
/// message's values as its inputs; what it gives back is dropped.
pub(super) fn answer_invokes(c: &mut Compiler<'_>, functions: &str, message: &mut String) {
    let graph = c.graph;
    for function in graph.functions.iter().filter(|f| invokable(f)) {
        let head = format!("(func $fn_{}", function.name);
        if !functions.match_indices(&head).any(|(at, _)| functions[at + head.len()..].starts_with([' ', '\n'])) {
            continue;
        }
        let mut args = String::new();
        for (k, param) in function.inputs.iter().enumerate() {
            let at = format!("(i32.const {k})");
            let read = match param.ty {
                VariableType::Number => format!(" (call $event_number {at})"),
                VariableType::WholeNumber => format!(" (call $event_whole {at})"),
                VariableType::TrueFalse => format!(" (call $event_flag {at})"),
                VariableType::Object => format!(" (call $event_object {at})"),
                VariableType::Vector | VariableType::Color => (0..3).map(|j| format!(" (call $event_vector {at} (i32.const {j}))")).collect(),
                _ => format!(" (call $event_string {at})"),
            };
            args.push_str(&read);
        }
        let results: usize = function.outputs.iter().map(|p| super::wasm_types(p).len()).sum();
        let drops = "\n        (drop)".repeat(results);
        let (at, len) = c.text(format!("{INVOKE_PREFIX}{}", function.name).as_bytes());
        let _ = writeln!(
            message,
            "    (if (call $message_is (i32.const {at}) (i32.const {len}))\n      (then\n        (call $fn_{}{args}){drops}\n      ))",
            function.name
        );
    }
}

impl Compiler<'_> {
    /// Call Function on a component: sends it `invoke:` and the function's name, with the node's
    /// inputs as the message's values, after this step. Without a component linked, this object's
    /// script named in `script`.
    pub(super) fn call_component_function(&mut self, node: u32, indent: &str, code: &mut String) -> Result<(), Problem> {
        let n = self.graph.node(node).cloned().ok_or_else(|| Problem::on(node, "there is no such node"))?;
        let script = n.values.get("script").and_then(Value::as_str).unwrap_or_default().to_owned();
        let function = n.values.get("function").and_then(Value::as_str).unwrap_or_default().to_owned();
        if function.is_empty() {
            return Err(Problem::on(node, format!("choose a function of {script}")));
        }
        let component = if self.graph.link_into(node, "component").is_some() {
            let value = self.input(node, "component").and_then(|v| as_component(node, v))?;
            let kept = format!("$call_component_{node}");
            self.global(format!("(global {kept} (mut i64) (i64.const 0))"));
            let _ = writeln!(code, "{indent}(global.set {kept} {value})");
            format!("(global.get {kept})")
        } else {
            let (at, len) = self.text(script.as_bytes());
            format!("(call $component_of (call $self_handle) (i32.const {at}) (i32.const {len}))")
        };
        let params = super::event_params_in(self.graph, node, "inputs");
        if let Some(p) = params.iter().find(|p| !p.shape.is_single() || p.ty.is_component()) {
            let what = if p.ty.is_component() { "a component" } else { p.shape.label() };
            return Err(Problem::on(node, format!("{function} of {script} takes {what} ({}): another script's function takes single values", p.name)));
        }
        let send = format!("(call $event_send_to {} {}", component_handle(&component), component_script(&component));
        self.send_values(node, &send, &format!("{INVOKE_PREFIX}{function}"), &params, indent, code)
    }
}

/// Whether a Call Function node calls another script's function: it names one (`script`).
pub(super) fn calls_other(node: &bayleaf_graph::Node) -> bool {
    node.kind == "callFunction" && node.values.get("script").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

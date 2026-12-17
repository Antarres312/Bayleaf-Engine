//! Calling a function of another script through its component. Call Function with a component
//! linked (and the script whose function it is in `script`, with the scripts it derives from in
//! `bases`) runs that script's function at once through the host's `call_function`, nested in this
//! call, and its outputs are what the function gave back; Called says whether it ran (a component
//! that is none or gone, or a script that does not answer the function, gives zeros). Unlinked,
//! Call Function runs a function of this script, or, naming a script, that script's function on
//! this object.
//!
//! A script lists the functions others can call in its description (`functions`: each its name,
//! inputs and outputs as `name:type`, whether another script calls it through its component,
//! `invoke`, and whether a behaviour tree's Run Function can, `tree`). A visual script lists its own
//! and answers the host's `bayleaf_call` (or `bayleaf_call_slot`) for each of them; a Rust script
//! answers in `Script::call` (`docs/script-abi.md`).

use std::fmt::Write as _;

use bayleaf_graph::{Graph, Problem, VariableType};
use serde_json::{Value, json};

use super::{Compiler, as_component, component_handle, component_script};

/// The pin that says whether a Call Function on a component ran the function.
pub(super) const CALLED: &str = "called";

/// Whether another script can call `function` through its component: each input and output one
/// value (not a list, a map or a component).
pub(super) fn invokable(function: &bayleaf_graph::Function) -> bool {
    function.inputs.iter().chain(&function.outputs).all(|p| p.shape.is_single() && !p.ty.is_component())
}

/// The functions a visual script lists in its description: those another script can call, and
/// those a behaviour tree can.
fn listed(graph: &Graph) -> impl Iterator<Item = &bayleaf_graph::Function> {
    graph.functions.iter().filter(|f| invokable(f) || super::answers_call(f))
}

pub(super) fn described_functions(graph: &Graph) -> Vec<Value> {
    listed(graph)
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

/// The kind of a value in `call_function`'s and `call_return`'s lists (`event_send`'s kinds).
fn kind_of(ty: VariableType) -> u32 {
    match ty {
        VariableType::Number => 0,
        VariableType::WholeNumber => 1,
        VariableType::TrueFalse => 2,
        VariableType::Vector | VariableType::Color => 3,
        VariableType::Object => 5,
        _ => 4,
    }
}

/// The body of `bayleaf_call(function)` (or its form for a slot): for each function another script
/// can call, by its place in the description's list, the function run with the call's inputs (read
/// as an event's values) and what it gives back handed to `call_return`; `$done` set when one ran.
/// With the locals the body uses. `None` when the script lets no other script call a function.
pub(super) fn call_answers(c: &mut Compiler<'_>, functions: &str) -> Option<(String, String)> {
    let graph = c.graph;
    let (mut locals, mut body) = (String::new(), String::new());
    for (index, function) in listed(graph).enumerate().filter(|(_, f)| invokable(f)) {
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
        // What it gives back, into locals last first, then listed for `call_return`.
        let count = function.outputs.len();
        let (list, _) = c.reserve(&[], (count.max(1) * 16) as u32);
        let mut parts: Vec<Vec<String>> = Vec::new();
        for (k, param) in function.outputs.iter().enumerate() {
            let mut names = Vec::new();
            for (j, ty) in super::wasm_types(param).iter().enumerate() {
                let local = format!("$r{index}_{k}_{j}");
                let _ = write!(locals, " (local {local} {ty})");
                names.push(local);
            }
            parts.push(names);
        }
        let mut code = format!("    (if (i32.eq (local.get $f) (i32.const {index}))\n      (then\n        (call $fn_{}{args})\n", function.name);
        for local in parts.iter().flatten().rev() {
            let _ = writeln!(code, "        (local.set {local})");
        }
        for (k, (param, names)) in function.outputs.iter().zip(&parts).enumerate() {
            let place = |offset: usize| format!("(i32.const {})", list as usize + k * 16 + offset);
            let get = |j: usize| names.get(j).map_or_else(String::new, |n| format!("(local.get {n})"));
            let _ = writeln!(code, "        (i32.store {} (i32.const {}))", place(0), kind_of(param.ty));
            match param.ty {
                VariableType::Number => {
                    let _ = writeln!(code, "        (f32.store {} {})", place(4), get(0));
                }
                VariableType::Vector | VariableType::Color => {
                    for j in 0..3 {
                        let _ = writeln!(code, "        (f32.store {} {})", place(4 + j * 4), get(j));
                    }
                }
                VariableType::WholeNumber | VariableType::TrueFalse | VariableType::Object => {
                    let _ = writeln!(code, "        (i32.store {} {})", place(4), get(0));
                }
                _ => {
                    let _ = writeln!(code, "        (i32.store {} (call $tp {}))", place(4), get(0));
                    let _ = writeln!(code, "        (i32.store {} (call $tl {}))", place(8), get(0));
                }
            }
        }
        let _ = writeln!(code, "        (drop (call $call_return (i32.const {list}) (i32.const {count})))\n        (local.set $done (i32.const 1))))");
        body.push_str(&code);
    }
    (!body.is_empty()).then(|| (format!(" (local $done i32){locals}"), body))
}

impl Compiler<'_> {
    /// Call Function on a component: runs the function at once with the node's inputs, through
    /// `call_function`, and keeps what it gave back for the node's outputs and whether it ran for
    /// Called. Without a component linked, this object's script named in `script`.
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
        let outputs = super::event_params_in(self.graph, node, "outputs");
        if let Some(p) = params.iter().chain(&outputs).find(|p| !p.shape.is_single() || p.ty.is_component()) {
            let what = if p.ty.is_component() { "a component" } else { p.shape.label() };
            return Err(Problem::on(
                node,
                format!("{function} of {script} takes or gives {what} ({}): another script's function takes and gives single values", p.name),
            ));
        }
        if outputs.iter().any(|p| p.name == CALLED) {
            return Err(Problem::on(node, format!("{function} of {script} has an output named {CALLED}, which Call Function's Called already is: rename it")));
        }
        let list = self.value_list(node, &params, indent, code)?;
        // Where the outputs come back: each place asks for its output's kind.
        let out = format!("$call_out_{node}");
        self.global(format!("(global {out} (mut i32) (i32.const 0))"));
        let _ = writeln!(code, "{indent}(global.set {out} (call $alloc (i32.const {})))", outputs.len().max(1) * 16);
        let place = |k: usize, offset: usize| format!("(i32.add (global.get {out}) (i32.const {}))", k * 16 + offset);
        for (k, p) in outputs.iter().enumerate() {
            let _ = writeln!(code, "{indent}(i32.store {} (i32.const {}))", place(k, 0), kind_of(p.ty));
        }
        let (at, len) = self.text(function.as_bytes());
        let called = format!("$called_{node}");
        self.global(format!("(global {called} (mut i32) (i32.const 0))"));
        let _ = writeln!(
            code,
            "{indent}(global.set {called} (i32.eq (call $call_function {} {} (i32.const {at}) (i32.const {len}) (global.get {list}) (i32.const {}) (global.get {out}) (i32.const {})) (i32.const 1)))",
            component_handle(&component),
            component_script(&component),
            params.len(),
            outputs.len()
        );
        // What it gave back, kept for the nodes that read its outputs; a text copied into this
        // script's memory.
        for (k, p) in outputs.iter().enumerate() {
            let global = |j: usize| format!("$ret_{node}_{k}_{j}");
            for (j, ty) in super::wasm_types(p).iter().enumerate() {
                self.global(format!("(global {} (mut {ty}) ({ty}.const 0))", global(j)));
            }
            match p.ty {
                VariableType::Number => {
                    let _ = writeln!(code, "{indent}(global.set {} (f32.load {}))", global(0), place(k, 4));
                }
                VariableType::Vector | VariableType::Color => {
                    for j in 0..3 {
                        let _ = writeln!(code, "{indent}(global.set {} (f32.load {}))", global(j), place(k, 4 + j * 4));
                    }
                }
                VariableType::WholeNumber | VariableType::TrueFalse | VariableType::Object => {
                    let _ = writeln!(code, "{indent}(global.set {} (i32.load {}))", global(0), place(k, 4));
                }
                _ => {
                    let size = format!("$call_len_{node}");
                    self.global(format!("(global {size} (mut i32) (i32.const 0))"));
                    let _ = writeln!(code, "{indent}(global.set {size} (i32.load {}))", place(k, 4));
                    let _ = writeln!(code, "{indent}(global.set {} (call $mk (call $alloc (global.get {size})) (global.get {size})))", global(0));
                    let _ = writeln!(code, "{indent}(drop (call $call_text (i32.const {k}) (call $tp (global.get {})) (global.get {size})))", global(0));
                }
            }
        }
        Ok(())
    }

    /// An output of a Call Function on a component: Called, or what the function gave back there.
    pub(super) fn component_call_output(&mut self, node: u32, pin: &str) -> Result<super::Val, Problem> {
        if pin == CALLED {
            let called = format!("$called_{node}");
            self.global(format!("(global {called} (mut i32) (i32.const 0))"));
            return Ok(super::Val::B(format!("(global.get {called})")));
        }
        let outputs = super::event_params_in(self.graph, node, "outputs");
        let (k, param) =
            outputs.iter().enumerate().find(|(_, p)| p.name == pin).ok_or_else(|| Problem::on(node, format!("the function gives no output {pin}")))?;
        let parts = super::wasm_types(param)
            .iter()
            .enumerate()
            .map(|(j, ty)| {
                let global = format!("$ret_{node}_{k}_{j}");
                self.global(format!("(global {global} (mut {ty}) ({ty}.const 0))"));
                format!("(global.get {global})")
            })
            .collect();
        Ok(super::val_of(param, parts))
    }
}

/// Whether a Call Function node calls another script's function: it names one (`script`).
pub(super) fn calls_other(node: &bayleaf_graph::Node) -> bool {
    node.kind == "callFunction" && node.values.get("script").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

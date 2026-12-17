//! Node kinds a module registers into visual scripts through the node framework
//! (`bayleaf_graph::kinds`): their compile step, which the module gives as a [`KindStep`] in its
//! [`bayleaf_graph::KindSet`]'s `compile`.
//!
//! A step works through a [`KindCompiler`], which reads the node's inputs and settings as
//! WebAssembly text, and gives back what an output is ([`Expr`]) or what running the node does.
//! The text may call the module's helper functions and the host's imports by their names in
//! `docs/script-abi.md` (`$spline_value`, say).

use std::fmt::Write as _;

use bayleaf_graph::Problem;

use serde_json::Value;

use super::{Compiler, Val, as_bool, as_float, as_int, as_object, as_vec};

/// What one of a kind's outputs gives: the node, the output's name.
pub type ValueStep = fn(&mut KindCompiler<'_, '_>, u32, &str) -> Result<Expr, Problem>;

/// What running a kind's node does, as WebAssembly instructions: the node.
pub type ActionStep = fn(&mut KindCompiler<'_, '_>, u32) -> Result<String, Problem>;

/// How a registered kind compiles in visual scripts.
pub struct KindStep {
    /// What one of its outputs gives (the node, the output's name); `None` for a kind without
    /// value outputs.
    pub value: Option<ValueStep>,
    /// What running it does, as WebAssembly instructions (the node); the actions linked to its
    /// Then output run after them. `None` for a kind that is not an action.
    pub action: Option<ActionStep>,
}

/// A value as WebAssembly text that leaves it on the stack.
pub enum Expr {
    /// An `f32`.
    Number(String),
    /// An `i32` whole number.
    Whole(String),
    /// An `i32`, 0 or 1.
    Bool(String),
    /// Three `f32`s.
    Vector([String; 3]),
    /// An object's `i32` handle (0 for none).
    Object(String),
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

    /// The `i32` handle of the object the node works on: the one linked into its `target` input,
    /// else the first named in its `object` setting, else this object.
    pub fn target(&mut self, node: u32) -> Result<String, Problem> {
        self.c.target(node, Ok("(call $self_handle)"))
    }

    /// The input `pin` as an `f32`: what is linked into it, else the value typed in, else its default.
    pub fn number(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input(node, pin).and_then(|v| as_float(node, v))
    }

    /// The input `pin` as three `f32`s.
    pub fn vector(&mut self, node: u32, pin: &str) -> Result<[String; 3], Problem> {
        self.c.input(node, pin).and_then(|v| as_vec(node, v))
    }

    /// The input `pin` as an `i32` of 0 or 1.
    pub fn truth(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input(node, pin).and_then(|v| as_bool(node, v))
    }

    /// The input `pin` as an `i32` whole number.
    pub fn whole(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input(node, pin).and_then(|v| as_int(node, v))
    }

    /// The input `pin` as an object's `i32` handle (0 for none).
    pub fn object(&mut self, node: u32, pin: &str) -> Result<String, Problem> {
        self.c.input(node, pin).and_then(|v| as_object(node, v))
    }

    /// The text setting `name` (else `default`).
    pub fn setting_text(&self, node: u32, name: &str, default: &str) -> String {
        self.c.setting_text(node, name, default)
    }

    /// The number setting `name` (else `default`).
    pub fn setting_number(&self, node: u32, name: &str, default: f32) -> f32 {
        self.c.setting_number(node, name, default)
    }

    /// The value the node keeps for the setting `name`, if any.
    pub fn setting(&self, node: u32, name: &str) -> Option<&Value> {
        self.c.graph.value(node, name)
    }
}

/// The step of a registered kind, when `kind` is one.
fn step(kind: &str) -> Option<&'static KindStep> {
    super::catalog().added_by(kind).and_then(|set| set.step::<KindStep>())
}

/// An output of a registered kind's node; `None` when `kind` is not registered with a value step.
pub(super) fn value(c: &mut Compiler<'_>, node: u32, kind: &str, pin: &str) -> Option<Result<Val, Problem>> {
    let value = step(kind)?.value?;
    Some(value(&mut KindCompiler { c }, node, pin).map(|expr| match expr {
        Expr::Number(v) => Val::F(v),
        Expr::Whole(v) => Val::I(v),
        Expr::Bool(v) => Val::B(v),
        Expr::Vector(v) => Val::V(v),
        Expr::Object(v) => Val::O(v),
    }))
}

/// Running a registered kind's node, written to `code`; `None` when `kind` is not registered as
/// an action.
pub(super) fn action(c: &mut Compiler<'_>, node: u32, kind: &str, indent: &str, code: &mut String) -> Option<Result<(), Problem>> {
    let action = step(kind)?.action?;
    Some(action(&mut KindCompiler { c }, node).map(|instructions| {
        for line in instructions.lines().filter(|l| !l.trim().is_empty()) {
            let _ = writeln!(code, "{indent}{}", line.trim());
        }
    }))
}

//! Visual scripts that draw (see `crate::drawing`): the On Draw and On Draw Selected events, which
//! become `bayleaf_draw` and `bayleaf_draw_selected`, and the drawing nodes, which call the host's
//! `draw` and `draw_text`. A script with a drawing event runs each object in its own instance.

use std::fmt::Write as _;

use bayleaf_graph::{Problem, SettingDef, SettingKind};

use super::{Compiler, as_float, as_text, as_vec, event_chain, lit};
use crate::drawing::{LineStyle, STYLE_SHIFT};

/// The drawing events: every time the Scene view draws, and while the object is selected.
pub(super) const EVENTS: [&str; 2] = ["draw", "drawSelected"];

/// How a drawing node's lines show where a surface covers them (`crate::drawing::LineStyle`):
/// every drawing node has it but Draw Text, whose text always shows whole. A node without it draws
/// Dashed When Hidden, as nodes made before it did.
pub(super) const LINE_STYLE: SettingDef = SettingDef {
    name: "style",
    label: "Line Style",
    kind: SettingKind::Choice(&[LineStyle::DashedWhenHidden.label(), LineStyle::Solid.label(), LineStyle::Dashed.label()]),
    ..SettingDef::BASE
};

/// The drawing nodes.
pub(super) const KINDS: [&str; 8] = ["drawLine", "drawRay", "drawArrow", "drawWireBox", "drawWireSphere", "drawWireCircle", "drawPoint", "drawText"];

/// The code of a graph's drawing events, gathered while the events compile.
#[derive(Default)]
pub(super) struct Events {
    draw: Option<String>,
    selected: Option<String>,
}

impl Events {
    /// The code of the graph's drawing events, in the order of their nodes; their problems go to
    /// `problems`.
    pub(super) fn compile(c: &mut Compiler<'_>, graph: &bayleaf_graph::Graph, problems: &mut Vec<Problem>) -> Self {
        let mut events = Self::default();
        let mut nodes: Vec<&bayleaf_graph::Node> = graph.nodes.iter().filter(|n| EVENTS.contains(&n.kind.as_str())).collect();
        nodes.sort_by_key(|n| n.id);
        for node in nodes {
            match event_chain(c, graph, node) {
                Ok(code) => {
                    let into = if node.kind == "drawSelected" { &mut events.selected } else { &mut events.draw };
                    into.get_or_insert_with(String::new).push_str(&code);
                }
                Err(problem) => problems.push(problem),
            }
        }
        events
    }

    /// No drawing event: the script may run many objects in one instance.
    pub(super) fn is_empty(&self) -> bool {
        self.draw.is_none() && self.selected.is_none()
    }

    /// The description, saying which drawing events the script has.
    pub(super) fn describe(&self, description: String) -> String {
        if self.is_empty() {
            return description;
        }
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&description) else { return description };
        if self.draw.is_some() {
            value["draw"] = serde_json::Value::Bool(true);
        }
        if self.selected.is_some() {
            value["drawSelected"] = serde_json::Value::Bool(true);
        }
        value.to_string()
    }

    /// The exported functions that run them; `fresh` empties the text made while a call runs.
    pub(super) fn exports(&self, fresh: &str) -> String {
        let mut out = String::new();
        for (name, code) in [("bayleaf_draw", &self.draw), ("bayleaf_draw_selected", &self.selected)] {
            if let Some(code) = code {
                let _ = writeln!(out, "  (func (export \"{name}\")\n{fresh}{code}  )");
            }
        }
        out
    }
}

/// A drawing node's call and the chain after it, after `code`; any other kind (`label` names
/// it) is no action.
pub(super) fn chained(c: &mut Compiler<'_>, node: u32, (kind, label): (&str, &str), indent: &str, mut code: String, depth: usize) -> Result<String, Problem> {
    action(c, node, kind, label, indent, &mut code)?;
    code.push_str(&c.chain(node, "then", depth)?);
    Ok(code)
}

/// One drawing node's call; any other kind (`label` names it) is no action.
fn action(c: &mut Compiler<'_>, node: u32, kind: &str, label: &str, indent: &str, code: &mut String) -> Result<(), Problem> {
    if !KINDS.contains(&kind) {
        return Err(Problem::on(node, format!("{label} is not an action; link flow only into actions")));
    }
    let vector = |c: &mut Compiler<'_>, pin: &str| c.input(node, pin).and_then(|v| as_vec(node, v));
    let [red, green, blue] = vector(c, "color")?;
    let opaque = lit(1.0);
    if kind == "drawText" {
        let [x, y, z] = vector(c, "position")?;
        let text = c.input(node, "text").and_then(|v| as_text(node, v))?;
        // The text is made once and read twice: where it is, and how long.
        c.global("(global $drawn_text (mut i64) (i64.const 0))".to_owned());
        let _ = writeln!(code, "{indent}(global.set $drawn_text {text})");
        let _ = writeln!(
            code,
            "{indent}(drop (call $draw_text (call $tp (global.get $drawn_text)) (call $tl (global.get $drawn_text)) {x} {y} {z} {red} {green} {blue} {opaque}))"
        );
        return Ok(());
    }
    let none = || [lit(0.0), lit(0.0), lit(0.0)];
    let number = |c: &mut Compiler<'_>, pin: &str| c.input(node, pin).and_then(|v| as_float(node, v));
    let (shape, a, b, size) = match kind {
        "drawLine" => (0, vector(c, "from")?, vector(c, "to")?, lit(0.0)),
        "drawRay" => (1, vector(c, "from")?, vector(c, "direction")?, lit(0.0)),
        "drawArrow" => (2, vector(c, "from")?, vector(c, "to")?, lit(0.0)),
        "drawWireBox" => (3, vector(c, "center")?, vector(c, "size")?, lit(0.0)),
        "drawWireSphere" => (4, vector(c, "center")?, none(), number(c, "radius")?),
        "drawWireCircle" => (5, vector(c, "center")?, vector(c, "normal")?, number(c, "radius")?),
        "drawPoint" => (6, vector(c, "position")?, none(), number(c, "size")?),
        _ => return Err(Problem::on(node, format!("{kind} is not a drawing node"))),
    };
    let style = c.setting_text(node, LINE_STYLE.name, LineStyle::default().label());
    let style = LineStyle::ALL.into_iter().find(|s| s.label() == style).unwrap_or_default();
    let kind = shape | style.number() << STYLE_SHIFT;
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    let _ = writeln!(code, "{indent}(drop (call $draw (i32.const {kind}) {ax} {ay} {az} {bx} {by} {bz} {size} {red} {green} {blue} {opaque}))");
    Ok(())
}

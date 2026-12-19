//! A component type's own nodes: reading and setting each of its fields, and the actions that work
//! on it. Get Field and Set Field keep the type they work on (`type`: a built-in component, or a
//! script with the scripts it derives from in `bases` and its properties in `fields`, as Get
//! Component keeps them) and the field (`field`), and show as the type's own nodes (`Point Light
//! Intensity`, `Set Point Light Intensity`). Their Component input takes a component of that type
//! or of a type derived from it; with nothing linked it is this object's component of that type.
//!
//! Nothing here is written per type: a built-in component's fields come from
//! [`COMPONENTS`](super::COMPONENTS), a script's from what it declares, so a new component or
//! script gets its nodes on its own. A type's actions ([`ACTIONS`]) are the hand-written nodes that
//! work on such a component through their Object input, which takes the component as its object.

use std::fmt::Write as _;

use bayleaf_graph::{ComponentType, Node, NodeDef, PinDef, PinDefault, PinType, Problem, SettingDef, SettingKind};
use serde_json::{Value, json};

use super::Val;
use super::fields::{BASES, FIELDS, builtin_named, named_component_type};

/// Get Field and Set Field.
pub const FIELD_KINDS: [&str; 2] = ["componentField", "setComponentField"];

/// The type a field node works on: a built-in component (`PointLight`) or a script by its name.
pub(super) const TYPE: SettingDef = SettingDef { name: "type", label: "Type", kind: SettingKind::Text("Transform"), ..SettingDef::BASE };
/// The field a field node reads or sets, by its name (`intensity`).
pub(super) const FIELD: SettingDef = SettingDef { name: "field", label: "Field", kind: SettingKind::Text("position"), ..SettingDef::BASE };

pub(super) const GET_FIELD: &str = "Reads one field of a component of the type named in Type: the linked component, else this object's. A built-in component's field, or a script's number, whole number, true/false, vector or colour property. 0 (false) when there is none.";
pub(super) const SET_FIELD: &str = "Sets one field of a component of the type named in Type (the linked component, else this object's), for the rest of play. Rigid Body, Collider and Character fields are read only in play: physics reads them when play starts.";

/// The component a field node takes, of any type until its type is known.
pub(super) const COMPONENT_IN: PinDef = PinDef::new("component", "Component", PinType::Component);

/// The actions each built-in type has: nodes that work on such a component through their Object
/// input (`target`), which takes the component as the object it is on.
pub const ACTIONS: &[(&str, &[&str])] = &[
    ("Character", &["walk", "jump", "onGround", "characterVelocity", "setCharacterVelocity", "pushCharacter", "dropThrough"]),
    ("RigidBody", &["addImpulse", "setVelocity", "velocity"]),
    ("RigidBody2D", &["addImpulse", "setVelocity", "velocity"]),
    ("Sprite", &["setSpriteImage"]),
    ("CameraPicture", &["refreshPicture"]),
];

/// Field node pin sets made so far, by kind, type and field.
type FieldVariants = Vec<(&'static str, ComponentType, String, PinType, &'static NodeDef)>;
static FIELD_VARIANTS: std::sync::Mutex<FieldVariants> = std::sync::Mutex::new(Vec::new());
/// Most field node pin sets kept at once; each is made once and kept for the program's life.
const MAX_FIELD_VARIANTS: usize = 4096;

/// What a script's field is as a pin, from how nodes keep it (`speed`, `count:whole`, `on:bool`,
/// `offset:vector`, `tint:color`); text and objects are not fields.
fn script_field_type(code: &str) -> Option<PinType> {
    Some(match code {
        "number" => PinType::Float,
        "whole" => PinType::Int,
        "bool" => PinType::Bool,
        "vector" => PinType::Vec3,
        "color" => PinType::Color,
        _ => return None,
    })
}

/// The field named `name` of a component of type `ty` as a pin: a built-in component's, or one of
/// the script properties a node keeps (`fields`).
pub(super) fn field_pin(node: &Node, ty: ComponentType, name: &str) -> Option<PinDef> {
    if let Some(builtin) = builtin_named(ty.id()) {
        return builtin.fields().iter().find(|f| f.name == name).copied();
    }
    let kept = node.values.get("fields")?.as_array()?;
    kept.iter().filter_map(Value::as_str).find_map(|entry| {
        let (field, code) = entry.split_once(':').unwrap_or((entry, "number"));
        (field == name).then(|| script_field_type(code)).flatten().map(|ty| {
            let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
            PinDef::new(leak(field.to_owned()), leak(super::title(field)), ty)
        })
    })
}

/// A setter's default for a pin of `ty`.
fn default_of(ty: PinType) -> PinDefault {
    match ty {
        PinType::Int => PinDefault::Int(0),
        PinType::Bool => PinDefault::Bool(false),
        PinType::Vec3 => PinDefault::Vec3([0.0; 3]),
        PinType::Color => PinDefault::Color([1.0; 3]),
        _ => PinDefault::Float(0.0),
    }
}

/// The pins of a Get Field or Set Field node: its type's component in, and the field's value out
/// (or in). `None` while it names no type, or a field its type does not have: the catalog's pins
/// stay, and the compiler says what is missing.
pub(super) fn variant(node: &Node) -> Option<&'static NodeDef> {
    let kind = FIELD_KINDS.into_iter().find(|k| *k == node.kind)?;
    let ty = named_component_type(node, "type", "Transform")?;
    let name = node.values.get("field").and_then(Value::as_str).unwrap_or("position");
    let field = field_pin(node, ty, name)?;
    let mut made = FIELD_VARIANTS.lock().ok()?;
    if let Some((.., def)) = made.iter().find(|(k, t, f, pin, _)| *k == kind && *t == ty && f == name && *pin == field.ty) {
        return Some(def);
    }
    if made.len() >= MAX_FIELD_VARIANTS {
        return None;
    }
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let component = PinDef::new("component", ty.label(), PinType::ComponentOf(ty));
    let def = if kind == FIELD_KINDS[0] {
        NodeDef {
            kind: FIELD_KINDS[0],
            label: leak(format!("{} {}", ty.label(), field.label)),
            category: "Components",
            description: GET_FIELD,
            inputs: Box::leak(Box::new([component])),
            outputs: Box::leak(Box::new([PinDef::new("value", field.label, field.ty)])),
            settings: &[TYPE, FIELD, FIELDS, BASES],
            unique: false,
            ..NodeDef::BASE
        }
    } else {
        let value = PinDef::with("value", field.label, field.ty, default_of(field.ty));
        NodeDef {
            kind: FIELD_KINDS[1],
            label: leak(format!("Set {} {}", ty.label(), field.label)),
            category: "Components",
            description: SET_FIELD,
            inputs: Box::leak(Box::new([super::RUN, component, value])),
            outputs: &[super::THEN],
            settings: &[TYPE, FIELD, FIELDS, BASES],
            unique: false,
            ..NodeDef::BASE
        }
    };
    let def: &'static NodeDef = Box::leak(Box::new(def));
    made.push((kind, ty, name.to_owned(), field.ty, def));
    Some(def)
}

/// One node a component type offers: what it is called, its kind, the values it is made with, and
/// the input that takes the component.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeNode {
    pub label: String,
    pub kind: &'static str,
    pub values: serde_json::Map<String, Value>,
    pub input: &'static str,
}

impl TypeNode {
    /// As agents read it in `graph.types`.
    pub fn to_json(&self) -> Value {
        json!({ "label": self.label, "kind": self.kind, "values": self.values, "input": self.input })
    }
}

/// The nodes a component of type `ty` goes into as its own: As (for a type derived from it), each
/// field's Get and Set (Set only where play lets it change), and its actions. `fields` are a
/// script's properties as nodes keep them (`name:type`); a built-in component's are its own.
pub fn type_nodes(ty: ComponentType, fields: &[String]) -> Vec<TypeNode> {
    let builtin = builtin_named(ty.id());
    let bases: Vec<&str> = ty.bases().iter().filter_map(|b| ComponentType::parse(b).and_then(|t| t.script_name())).collect();
    let mut common = serde_json::Map::new();
    common.insert("type".to_owned(), json!(builtin.map_or_else(|| ty.script_name().unwrap_or_default().to_owned(), |b| b.ty.id().to_owned())));
    if builtin.is_none() {
        common.insert("bases".to_owned(), json!(bases));
    }
    let mut out = vec![TypeNode { label: format!("As {}", ty.label()), kind: super::AS_KIND, values: common.clone(), input: "component" }];
    let named: Vec<(String, String)> = match builtin {
        Some(b) => b.fields().iter().map(|f| (f.name.to_owned(), f.label.to_owned())).collect(),
        None => fields
            .iter()
            .filter_map(|entry| {
                let (name, code) = entry.split_once(':').unwrap_or((entry, "number"));
                script_field_type(code).map(|_| (name.to_owned(), super::title(name)))
            })
            .collect(),
    };
    let settable = builtin.is_none_or(|b| b.settable());
    for (name, label) in named {
        let mut values = common.clone();
        values.insert("field".to_owned(), json!(name));
        if builtin.is_none() {
            values.insert("fields".to_owned(), json!(fields));
        }
        out.push(TypeNode { label: format!("{} {label}", ty.label()), kind: FIELD_KINDS[0], values: values.clone(), input: "component" });
        if settable {
            out.push(TypeNode { label: format!("Set {} {label}", ty.label()), kind: FIELD_KINDS[1], values, input: "component" });
        }
    }
    let actions = ACTIONS.iter().filter(|(id, _)| *id == ty.id()).flat_map(|(_, kinds)| kinds.iter());
    for kind in actions {
        if let Some(def) = super::CATALOG.nodes.iter().find(|d| d.kind == *kind) {
            out.push(TypeNode { label: def.label.to_owned(), kind: def.kind, values: serde_json::Map::new(), input: "target" });
        }
    }
    out
}

impl super::Compiler<'_> {
    /// What a Get Field or Set Field node works on: the object its component is on (the linked
    /// component's, else this object), the component as the host names it (`pointLight`, or a
    /// script's name), the field and whether play lets it change.
    fn field_target(&mut self, node: u32) -> Result<(String, String, PinDef, bool), Problem> {
        let n = self.graph.node(node).cloned().ok_or_else(|| Problem::on(node, "there is no such node"))?;
        let ty = named_component_type(&n, "type", "Transform").ok_or_else(|| Problem::on(node, "name the type: a component (Character) or a script"))?;
        let name = n.values.get("field").and_then(Value::as_str).unwrap_or("position").to_owned();
        let field =
            field_pin(&n, ty, &name).ok_or_else(|| Problem::on(node, format!("{} has no number, true/false, vector or colour field {name}", ty.label())))?;
        let (component, settable) = match (builtin_named(ty.id()), ty.script_name()) {
            (Some(builtin), _) => (builtin.name.to_owned(), builtin.settable()),
            (None, Some(script)) => (script.to_owned(), true),
            (None, None) => return Err(Problem::on(node, format!("{} is not a component type this engine knows", ty.label()))),
        };
        let handle = if self.graph.link_into(node, "component").is_some() {
            let value = self.input(node, "component").and_then(|v| super::as_component(node, v))?;
            super::component_handle(&value)
        } else {
            "(call $self_handle)".to_owned()
        };
        Ok((handle, component, field, settable))
    }

    /// A Get Field node's value.
    pub(super) fn field_value(&mut self, node: u32) -> Result<Val, Problem> {
        let (handle, component, field, _) = self.field_target(node)?;
        let (c_at, c_len) = self.text(component.as_bytes());
        let (f_at, f_len) = self.text(field.name.as_bytes());
        let part = |offset: u32| {
            format!("(call $field_value {handle} (i32.const {c_at}) (i32.const {c_len}) (i32.const {f_at}) (i32.const {f_len}) (i32.const {offset}))")
        };
        Ok(match field.ty {
            PinType::Int => Val::I(format!("(i32.trunc_sat_f32_s {})", part(0))),
            PinType::Bool => Val::B(format!("(f32.ne {} (f32.const 0))", part(0))),
            PinType::Vec3 | PinType::Color => Val::V([part(0), part(4), part(8)]),
            _ => Val::F(part(0)),
        })
    }

    /// A Set Field node's action. Physics components' fields are refused: physics reads them when
    /// play starts.
    pub(super) fn set_field_node(&mut self, node: u32, indent: &str, code: &mut String) -> Result<(), Problem> {
        let (handle, component, field, settable) = self.field_target(node)?;
        if !settable {
            let label = builtin_named(&component).map_or(component.as_str(), |b| b.label);
            return Err(Problem::on(node, format!("{label} is read only in play: physics reads it when play starts; use Add Impulse, Set Velocity or Walk")));
        }
        let value = self.input(node, "value")?;
        let zero = super::lit(0.0);
        let [x, y, z] = match field.ty {
            PinType::Int => [format!("(f32.convert_i32_s {})", super::as_int(node, value)?), zero.clone(), zero],
            PinType::Bool => [format!("(f32.convert_i32_u {})", super::as_bool(node, value)?), zero.clone(), zero],
            PinType::Vec3 | PinType::Color => super::as_vec(node, value)?,
            _ => [super::as_float(node, value)?, zero.clone(), zero],
        };
        let (c_at, c_len) = self.text(component.as_bytes());
        let (f_at, f_len) = self.text(field.name.as_bytes());
        let _ = writeln!(
            code,
            "{indent}(drop (call $set_field {handle} (i32.const {c_at}) (i32.const {c_len}) (i32.const {f_at}) (i32.const {f_len}) {x} {y} {z}))"
        );
        Ok(())
    }
}

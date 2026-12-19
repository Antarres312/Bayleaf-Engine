//! The components visual scripts read and set field by field: Get Component, Try Get Component
//! and Set Component show the fields of the component named in their Component setting as pins.
//! Only fields that are numbers, vectors, colours or true/false are listed; a field's pin name is
//! its name in scene files (`intensity`, `skyColor`).
//!
//! A script on an object is a component too: named by its name (`Bob`), its properties are number
//! pins. The node keeps the property names in its `fields` setting, chosen in the editor from what
//! the script declares, so a graph compiles without reading other scripts.

use bayleaf_graph::{ComponentType, Node, NodeDef, PinDef, PinDefault, PinType};

use super::{RUN, TARGET, THEN};
use PinType::{Bool, Color, Float, Vec3};

/// The Component setting of Get Component, Try Get Component and Set Component Values.
pub(super) const COMPONENT: bayleaf_graph::SettingDef = bayleaf_graph::SettingDef {
    name: "component",
    label: "Component",
    kind: bayleaf_graph::SettingKind::Text("Point Light"),
    ..bayleaf_graph::SettingDef::BASE
};
/// The properties of the script a node names, kept by the node.
pub(super) const FIELDS: bayleaf_graph::SettingDef =
    bayleaf_graph::SettingDef { name: "fields", label: "Fields", kind: bayleaf_graph::SettingKind::Names, ..bayleaf_graph::SettingDef::BASE };
/// The scripts the script a node names derives from, nearest first, kept by the node (as the
/// editor read them from the scripts), so its Component pin carries the whole type.
pub(super) const BASES: bayleaf_graph::SettingDef =
    bayleaf_graph::SettingDef { name: "bases", label: "Bases", kind: bayleaf_graph::SettingKind::Names, ..bayleaf_graph::SettingDef::BASE };

/// The data shape whose fields a Data File node shows (`.bshape`), chosen in the editor.
pub(super) const DATA_SHAPE: bayleaf_graph::SettingDef =
    bayleaf_graph::SettingDef::new("shape", "Shape", bayleaf_graph::SettingKind::Text("")).file(&["bshape"]);
/// The data file a Data File node reads, by its path in the project (or linked text).
pub(super) const DATA_FILE: PinDef = PinDef::new("file", "File", PinType::Text);
pub(super) const DATA: &str = "The fields of a data file (.bdata) as it was saved when play started, each the shape's default where the file sets none. The fields are the chosen shape's; lists and maps have no pin.";

pub(super) const GET: &str = "The fields of a component on the linked object (else this object), as the step began. A missing component reads as zeros; Try Get Component says whether it was found.";
pub(super) const TRY_GET: &str = "The fields of a component on the linked object (else this object), as the step began, and whether the object has it.";
pub(super) const SET: &str = "Sets the values of the linked fields of a component on the linked object (else this object), after this step; the component stays, and fields without a link keep their values.";

/// One component's field pins, as the three node kinds show them.
pub struct ComponentNodes {
    /// The component's name in scene files (`pointLight`).
    pub name: &'static str,
    /// Its name in the editor (`Point Light`).
    pub label: &'static str,
    /// Its type (`PointLight`): what its Component pins carry.
    pub ty: ComponentType,
    fields: &'static [PinDef],
    get: NodeDef,
    try_get: NodeDef,
    set: NodeDef,
}

impl ComponentNodes {
    /// Whether Set Component can change it while the game plays. Physics reads Rigid Bodies,
    /// Colliders (2D and 3D) and Character once, when play starts, so those are read only.
    pub fn settable(&self) -> bool {
        !matches!(self.name, "rigidBody" | "collider" | "characterBody" | "rigidBody2d" | "collider2d")
    }

    /// Its fields, as Get Component shows them.
    pub fn fields(&self) -> &'static [PinDef] {
        self.fields
    }

    /// What it is as a component value: [`BUILTIN`] and its place in [`COMPONENTS`].
    pub fn code(&self) -> u32 {
        let place = COMPONENTS.iter().position(|c| c.name == self.name).unwrap_or(0);
        BUILTIN | u32::try_from(place).unwrap_or(0)
    }
}

/// A built-in component as a component value keeps it, in place of a script's place plus one: this
/// bit and its place in [`COMPONENTS`].
pub const BUILTIN: u32 = 0x4000_0000;

macro_rules! component {
    ($name:literal, $ty:literal, $label:literal, [$(($field:literal, $field_label:literal, $fty:expr)),* $(,)?]) => {
        ComponentNodes {
            name: $name,
            label: $label,
            ty: ComponentType::of(&[$ty]),
            fields: &[$(PinDef::new($field, $field_label, $fty)),*],
            get: NodeDef {
                kind: "getComponent",
                label: "Get Component",
                category: "Find",
                description: GET,
                inputs: &[TARGET],
                outputs: &[PinDef::new("component", "Component", PinType::ComponentOf(ComponentType::of(&[$ty]))), $(PinDef::new($field, $field_label, $fty)),*],
                settings: &[COMPONENT, FIELDS, BASES],
                unique: false,
                ..NodeDef::BASE
            },
            try_get: NodeDef {
                kind: "tryGetComponent",
                label: "Try Get Component",
                category: "Find",
                description: TRY_GET,
                inputs: &[TARGET],
                outputs: &[
                    PinDef::new("found", "Found", Bool),
                    PinDef::new("component", "Component", PinType::ComponentOf(ComponentType::of(&[$ty]))),
                    $(PinDef::new($field, $field_label, $fty)),*
                ],
                settings: &[COMPONENT, FIELDS, BASES],
                unique: false,
                ..NodeDef::BASE
            },
            set: NodeDef {
                kind: "setComponent",
                label: "Set Component Values",
                category: "Actions",
                description: SET,
                inputs: &[RUN, TARGET, $(PinDef::with($field, $field_label, $fty, PinDefault::Implicit("unchanged"))),*],
                outputs: &[THEN],
                settings: &[COMPONENT, FIELDS, BASES],
                unique: false,
                ..NodeDef::BASE
            },
        }
    };
}

/// Every component whose fields visual scripts can read and set.
pub const COMPONENTS: &[ComponentNodes] = &[
    component!("transform", "Transform", "Transform", [("position", "Position", Vec3), ("rotation", "Rotation", Vec3), ("scale", "Scale", Vec3)]),
    component!("mesh", "Mesh", "Mesh", [("color", "Color", Color), ("metallic", "Metallic", Float), ("roughness", "Roughness", Float)]),
    component!("sprite", "Sprite", "Sprite", [("color", "Color", Color)]),
    component!("camera", "Camera", "Camera", [("fov", "Field of View", Float), ("size", "Size", Float), ("near", "Near", Float), ("far", "Far", Float)]),
    component!(
        "directionalLight",
        "DirectionalLight",
        "Directional Light",
        [("color", "Color", Color), ("intensity", "Intensity", Float), ("shadows", "Shadows", Bool)]
    ),
    component!(
        "pointLight",
        "PointLight",
        "Point Light",
        [("color", "Color", Color), ("intensity", "Intensity", Float), ("range", "Range", Float), ("shadows", "Shadows", Bool)]
    ),
    component!(
        "spotLight",
        "SpotLight",
        "Spot Light",
        [
            ("color", "Color", Color),
            ("intensity", "Intensity", Float),
            ("range", "Range", Float),
            ("angle", "Angle", Float),
            ("softness", "Softness", Float),
            ("shadows", "Shadows", Bool),
        ]
    ),
    component!(
        "light2d",
        "Light2D",
        "Light 2D",
        [
            ("color", "Color", Color),
            ("intensity", "Intensity", Float),
            ("radius", "Radius", Float),
            ("falloff", "Falloff", Float),
            ("angle", "Angle", Float),
            ("softness", "Softness", Float),
        ]
    ),
    component!(
        "environment",
        "Environment",
        "Environment",
        [
            ("skyColor", "Sky Color", Color),
            ("horizonColor", "Horizon Color", Color),
            ("groundColor", "Ground Color", Color),
            ("ambient", "Ambient", Float),
            ("fogDistance", "Fog Distance", Float),
            ("showSky", "Show Sky", Bool),
        ]
    ),
    component!(
        "rigidBody",
        "RigidBody",
        "Rigid Body",
        [("mass", "Mass", Float), ("gravityScale", "Gravity Scale", Float), ("lockRotation", "Lock Rotation", Bool)]
    ),
    component!(
        "collider",
        "Collider",
        "Collider",
        [("size", "Size", Vec3), ("friction", "Friction", Float), ("restitution", "Restitution", Float), ("trigger", "Trigger", Bool)]
    ),
    component!(
        "rigidBody2d",
        "RigidBody2D",
        "Rigid Body 2D",
        [("mass", "Mass", Float), ("gravityScale", "Gravity Scale", Float), ("lockRotation", "Lock Rotation", Bool)]
    ),
    component!(
        "collider2d",
        "Collider2D",
        "Collider 2D",
        [("friction", "Friction", Float), ("restitution", "Restitution", Float), ("trigger", "Trigger", Bool)]
    ),
    component!(
        "characterBody",
        "Character",
        "Character",
        [("height", "Height", Float), ("radius", "Radius", Float), ("maxSlope", "Max Slope", Float), ("stepHeight", "Step Height", Float)]
    ),
    component!(
        "playerControl",
        "PlayerControl",
        "Player Control",
        [
            ("speed", "Speed", Float),
            ("jumpSpeed", "Jump Speed", Float),
            ("turnToMove", "Turn to Move", Bool),
            ("cameraDistance", "Camera Distance", Float),
            ("cameraHeight", "Camera Height", Float),
        ]
    ),
    component!(
        "joint",
        "Joint",
        "Joint",
        [
            ("motorSpeed", "Motor Speed", Float),
            ("motorForce", "Motor Force", Float),
            ("limited", "Limited", Bool),
            ("lower", "Lower", Float),
            ("upper", "Upper", Float),
        ]
    ),
    component!(
        "joint2d",
        "Joint2D",
        "Joint 2D",
        [
            ("motorSpeed", "Motor Speed", Float),
            ("motorForce", "Motor Force", Float),
            ("limited", "Limited", Bool),
            ("lower", "Lower", Float),
            ("upper", "Upper", Float),
        ]
    ),
    component!(
        "gameRules",
        "GameRules",
        "Game Rules",
        [("respawn", "Respawn", Bool), ("respawnHeight", "Respawn Height", Float), ("timeLimit", "Time Limit", Float)]
    ),
    // Refresh is a choice: 0 Every Frame, 1 Every Few Frames, 2 When Asked (`crate::CHOICE_FIELDS`).
    component!(
        "cameraPicture",
        "CameraPicture",
        "Camera Picture",
        [("on", "On", Bool), ("refresh", "Refresh", PinType::Int), ("every", "Every", PinType::Int)]
    ),
];

/// The built-in component `named` names (by its name, label or type id; case and spaces do not
/// matter), if visual scripts can read it.
pub fn builtin_named(named: &str) -> Option<&'static ComponentNodes> {
    let key = crate::kind_key(named);
    COMPONENTS.iter().find(|c| crate::kind_key(c.name) == key || crate::kind_key(c.label) == key)
}

/// The component a node's Component setting names (by its name or label; case and spaces do not
/// matter), if visual scripts can read it.
pub fn component_of(node: &Node) -> Option<&'static ComponentNodes> {
    builtin_named(node.values.get("component").and_then(serde_json::Value::as_str).unwrap_or("Point Light"))
}

/// The names a node keeps in a list-of-names setting.
pub(super) fn kept_names(node: &Node, key: &str) -> Vec<String> {
    node.values.get(key).and_then(serde_json::Value::as_array).map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// The component type a node names in `setting` (`default` when it has none): a built-in
/// component, else the script of that name, deriving from the scripts the node keeps in `bases`.
pub fn named_component_type(node: &Node, setting: &str, default: &str) -> Option<ComponentType> {
    let named = node.values.get(setting).and_then(serde_json::Value::as_str).unwrap_or(default);
    if let Some(builtin) = builtin_named(named) {
        return Some(builtin.ty);
    }
    if named.trim().is_empty() {
        return None;
    }
    ComponentType::script(named, &kept_names(node, "bases"))
}

/// The property names a node keeps for the script it names, if it names a script.
pub fn script_fields(node: &Node) -> Option<Vec<String>> {
    if component_of(node).is_some() {
        return None;
    }
    let names = node.values.get("fields")?.as_array()?;
    Some(names.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect())
}

/// Most distinct script pin sets kept at once; each is made once and kept for the program's life.
const MAX_SCRIPT_VARIANTS: usize = 1024;

/// Script variants made so far, by node kind, the script's type and property names.
type ScriptVariants = Vec<(String, Option<ComponentType>, Vec<String>, &'static NodeDef)>;
static SCRIPT_VARIANTS: std::sync::Mutex<ScriptVariants> = std::sync::Mutex::new(Vec::new());

/// The pins of a node that names a script: one pin per property, typed as `name:type` says
/// (`speed`, a number, or `count:whole`, `on:bool`, `offset:vector`, `tint:color`). Text and object
/// properties have no pin: fields are read and set as numbers.
fn script_variant(node: &Node, fields: Vec<String>) -> Option<&'static NodeDef> {
    let ty = named_component_type(node, "component", "");
    let mut made = SCRIPT_VARIANTS.lock().ok()?;
    if let Some((_, _, _, def)) = made.iter().find(|(kind, t, names, _)| *kind == node.kind && *t == ty && *names == fields) {
        return Some(def);
    }
    // The script itself, as a component of its type (of any type while it names none).
    let component_out = PinDef::new("component", "Component", ty.map_or(PinType::Component, PinType::ComponentOf));
    if made.len() >= MAX_SCRIPT_VARIANTS {
        return None;
    }
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let pins = |default: PinDefault| -> Vec<PinDef> {
        fields
            .iter()
            .filter_map(|field| {
                let (name, code) = field.split_once(':').unwrap_or((field, "number"));
                let ty = match code {
                    "number" => Float,
                    "whole" => PinType::Int,
                    "bool" => Bool,
                    "vector" => Vec3,
                    "color" => PinType::Color,
                    _ => return None,
                };
                Some(PinDef { name: leak(name.to_owned()), label: leak(super::title(name)), ty, default })
            })
            .collect()
    };
    let def = match node.kind.as_str() {
        "getComponent" => NodeDef {
            kind: "getComponent",
            label: "Get Component",
            category: "Find",
            description: GET,
            inputs: &[TARGET],
            outputs: Box::leak([vec![component_out], pins(PinDefault::None)].concat().into_boxed_slice()),
            settings: &[COMPONENT, FIELDS, BASES],
            unique: false,
            ..NodeDef::BASE
        },
        "tryGetComponent" => {
            let mut outputs = vec![PinDef::new("found", "Found", Bool), component_out];
            outputs.extend(pins(PinDefault::None));
            NodeDef {
                kind: "tryGetComponent",
                label: "Try Get Component",
                category: "Find",
                description: TRY_GET,
                inputs: &[TARGET],
                outputs: Box::leak(outputs.into_boxed_slice()),
                settings: &[COMPONENT, FIELDS, BASES],
                unique: false,
                ..NodeDef::BASE
            }
        }
        "setComponent" => {
            let mut inputs = vec![RUN, TARGET];
            inputs.extend(pins(PinDefault::Implicit("unchanged")));
            NodeDef {
                kind: "setComponent",
                label: "Set Component Values",
                category: "Actions",
                description: SET,
                inputs: Box::leak(inputs.into_boxed_slice()),
                outputs: &[THEN],
                settings: &[COMPONENT, FIELDS, BASES],
                unique: false,
                ..NodeDef::BASE
            }
        }
        _ => return None,
    };
    let def: &'static NodeDef = Box::leak(Box::new(def));
    made.push((node.kind.clone(), ty, fields, def));
    Some(def)
}

/// Data File pin sets made so far, by their fields.
static DATA_VARIANTS: std::sync::Mutex<Vec<(Vec<String>, &'static NodeDef)>> = std::sync::Mutex::new(Vec::new());

/// The pin type a data field of type `code` reads as; `None` for a list or map (no pin).
pub(super) fn data_pin_type(code: &str) -> Option<PinType> {
    Some(match code {
        "number" => Float,
        "whole" => PinType::Int,
        "bool" => Bool,
        "vector" => Vec3,
        "color" => Color,
        "object" => PinType::Object,
        "text" | "prefab" | "sound" | "material" | "data" => PinType::Text,
        _ => return None,
    })
}

/// The pins of a Data File node: one output per field of its shape, as the node keeps them in its
/// `fields` setting (`name:type`, the editor keeps it in step with the shape).
fn data_variant(node: &Node) -> Option<&'static NodeDef> {
    let fields: Vec<String> =
        node.values.get("fields").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let mut made = DATA_VARIANTS.lock().ok()?;
    if let Some((_, def)) = made.iter().find(|(names, _)| *names == fields) {
        return Some(def);
    }
    if made.len() >= MAX_SCRIPT_VARIANTS {
        return None;
    }
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let outputs: Vec<PinDef> = fields
        .iter()
        .filter_map(|entry| {
            let (name, code) = entry.split_once(':')?;
            Some(PinDef { name: leak(name.to_owned()), label: leak(super::title(name)), ty: data_pin_type(code)?, default: PinDefault::None })
        })
        .collect();
    let def: &'static NodeDef = Box::leak(Box::new(NodeDef {
        kind: "dataFile",
        label: "Data File",
        category: "Values",
        description: DATA,
        inputs: &[DATA_FILE],
        outputs: Box::leak(outputs.into_boxed_slice()),
        settings: &[DATA_SHAPE, FIELDS],
        unique: false,
        ..NodeDef::BASE
    }));
    made.push((fields, def));
    Some(def)
}

/// The pins of a node whose pins depend on its settings: a Get Component, Try Get Component or
/// Set Component node (its component's fields, or the properties of the script it names), or a
/// Function, Return or Call Function node (its function's inputs and outputs).
pub fn variant(node: &Node) -> Option<&'static NodeDef> {
    if let Some(def) = super::typed::variant(node) {
        return Some(def);
    }
    if super::TREE_VALUE_KINDS.contains(&node.kind.as_str()) {
        return super::tree_variant(node);
    }
    if super::COLLECTION_KINDS.contains(&node.kind.as_str()) {
        return super::collections::variant(node);
    }
    if super::FUNCTION_KINDS.contains(&node.kind.as_str()) {
        return function_variant(node);
    }
    if super::EVENT_KINDS.contains(&node.kind.as_str()) {
        return function_variant(node);
    }
    if super::COMPONENT_EVENT_KINDS.contains(&node.kind.as_str()) {
        return function_variant(node);
    }
    if node.kind == "dataFile" {
        return data_variant(node);
    }
    if node.kind == AS_KIND {
        return as_variant(node);
    }
    if super::FIELD_KINDS.contains(&node.kind.as_str()) {
        return super::members::variant(node);
    }
    if !matches!(node.kind.as_str(), "getComponent" | "tryGetComponent" | "setComponent") {
        return None;
    }
    let Some(component) = component_of(node) else { return script_variant(node, script_fields(node)?) };
    match node.kind.as_str() {
        "getComponent" => Some(&component.get),
        "tryGetComponent" => Some(&component.try_get),
        "setComponent" => Some(&component.set),
        _ => None,
    }
}

/// The kind of As nodes: a component as one of a type, if it is one.
pub const AS_KIND: &str = "asComponent";
/// The type an As node asks for: a built-in component, or a script by its name.
pub(super) const AS_TYPE: bayleaf_graph::SettingDef =
    bayleaf_graph::SettingDef { name: "type", label: "Type", kind: bayleaf_graph::SettingKind::Text("Character"), ..bayleaf_graph::SettingDef::BASE };
pub(super) const AS: &str = "The linked component as one of the type named in Type, and whether it is one: a component of that type or of a type derived from it. A component of any type goes in; one of another type, or none, gives none and Found false.";
/// What an As node takes: a component of any type.
pub(super) const ANY_COMPONENT_IN: PinDef = PinDef::new("component", "Component", PinType::Component);

/// As node pin sets made so far, by type.
static AS_VARIANTS: std::sync::Mutex<Vec<(ComponentType, &'static NodeDef)>> = std::sync::Mutex::new(Vec::new());

/// The pins of an As node: Found, and the component as one of its type (`As Character`).
fn as_variant(node: &Node) -> Option<&'static NodeDef> {
    let ty = named_component_type(node, "type", "Character")?;
    let mut made = AS_VARIANTS.lock().ok()?;
    if let Some((_, def)) = made.iter().find(|(t, _)| *t == ty) {
        return Some(def);
    }
    if made.len() >= MAX_SCRIPT_VARIANTS {
        return None;
    }
    let outputs = [PinDef::new("found", "Found", Bool), PinDef::new("component", ty.label(), PinType::ComponentOf(ty))];
    let def: &'static NodeDef = Box::leak(Box::new(NodeDef {
        kind: AS_KIND,
        label: Box::leak(format!("As {}", ty.label()).into_boxed_str()),
        category: "Find",
        description: AS,
        inputs: &[ANY_COMPONENT_IN],
        outputs: Box::leak(Box::new(outputs)),
        settings: &[AS_TYPE, BASES],
        unique: false,
        ..NodeDef::BASE
    }));
    made.push((ty, def));
    Some(def)
}

/// Function node pin sets made so far, by node kind, inputs and outputs.
type FunctionVariants = Vec<(String, Vec<String>, Vec<String>, Option<ComponentType>, &'static NodeDef)>;
static FUNCTION_VARIANTS: std::sync::Mutex<FunctionVariants> = std::sync::Mutex::new(Vec::new());

/// The pins a list of `name:type` entries becomes; an entry of an unknown type is left out.
fn typed_pins(entries: &[String], with_defaults: bool) -> Vec<PinDef> {
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    entries
        .iter()
        .filter_map(|entry| {
            let (name, code) = entry.split_once(':')?;
            // A list or map: no default, it comes only from a link.
            if let Some((item, shape, key)) = bayleaf_graph::VariableType::from_shaped_code(code).filter(|(_, s, _)| !s.is_single()) {
                return Some(PinDef { name: leak(name.to_owned()), label: leak(super::title(name)), ty: item.pin(shape, key), default: PinDefault::None });
            }
            let (ty, default) = match code {
                "number" => (Float, PinDefault::Float(0.0)),
                "whole" => (PinType::Int, PinDefault::Int(0)),
                "bool" => (Bool, PinDefault::Bool(false)),
                "vector" => (Vec3, PinDefault::Vec3([0.0; 3])),
                "color" => (Color, PinDefault::Color([1.0; 3])),
                "text" => (PinType::Text, PinDefault::Text("")),
                "object" => (PinType::Object, PinDefault::None),
                // A component, of any type or of one.
                other => match bayleaf_graph::VariableType::from_code(other) {
                    Some(ty) if ty.is_component() => (ty.pin(bayleaf_graph::Shape::Single, ty), PinDefault::None),
                    _ => return None,
                },
            };
            let default = if with_defaults { default } else { PinDefault::None };
            Some(PinDef { name: leak(name.to_owned()), label: leak(super::title(name)), ty, default })
        })
        .collect()
}

/// What Call Function takes to call a function of another script: its component, of any type
/// until the script is chosen. Unlinked, the function is this script's own.
pub(super) const CALL_COMPONENT_IN: PinDef = PinDef::new("component", "Component", PinType::Component);

/// The pins of a Function, Return or Call Function node: the function's inputs and outputs as the
/// node keeps them (`inputs` and `outputs`, each `name:type`).
pub(super) fn function_variant(node: &Node) -> Option<&'static NodeDef> {
    let list = |key: &str| -> Vec<String> {
        node.values.get(key).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect()).unwrap_or_default()
    };
    // An event node keeps its values as `params`: the inputs of a Trigger Event, the outputs of an
    // On Event.
    let (inputs, outputs) = if super::EVENT_KINDS.contains(&node.kind.as_str()) || super::COMPONENT_EVENT_KINDS.contains(&node.kind.as_str()) {
        (list("params"), Vec::new())
    } else {
        (list("inputs"), list("outputs"))
    };
    // A Call Function naming another script's function takes a component of that script's type.
    let called = (node.kind == "callFunction").then(|| named_component_type(node, "script", "")).flatten();
    let mut made = FUNCTION_VARIANTS.lock().ok()?;
    if let Some((.., def)) = made.iter().find(|(kind, i, o, t, _)| *kind == node.kind && *i == inputs && *o == outputs && *t == called) {
        return Some(def);
    }
    if made.len() >= MAX_SCRIPT_VARIANTS {
        return None;
    }
    let base = super::CATALOG.nodes.iter().find(|d| d.kind == node.kind)?;
    let leak_pins = |pins: Vec<PinDef>| -> &'static [PinDef] { Box::leak(pins.into_boxed_slice()) };
    let def = match node.kind.as_str() {
        "functionStart" => {
            let mut outs = vec![THEN];
            outs.extend(typed_pins(&inputs, false));
            NodeDef { outputs: leak_pins(outs), ..*base }
        }
        "functionReturn" => {
            let mut ins = vec![RUN];
            ins.extend(typed_pins(&outputs, true));
            NodeDef { inputs: leak_pins(ins), ..*base }
        }
        "callFunction" => {
            let component = called.map_or(CALL_COMPONENT_IN, |ty| PinDef::new("component", ty.label(), PinType::ComponentOf(ty)));
            let mut ins = vec![RUN, component];
            ins.extend(typed_pins(&inputs, true));
            let mut outs = vec![THEN];
            // Calling another script's function, whether it ran comes first.
            if called.is_some() {
                outs.push(PinDef::new(super::calls::CALLED, "Called", Bool));
            }
            outs.extend(typed_pins(&outputs, false));
            NodeDef { inputs: leak_pins(ins), outputs: leak_pins(outs), ..*base }
        }
        "eventStart" => {
            let mut outs = vec![THEN];
            outs.extend(typed_pins(&inputs, false));
            NodeDef { outputs: leak_pins(outs), ..*base }
        }
        "triggerEvent" => {
            let mut ins = vec![RUN, super::TARGET];
            ins.extend(typed_pins(&inputs, true));
            NodeDef { inputs: leak_pins(ins), ..*base }
        }
        "triggerComponentEvent" => {
            let mut ins = vec![RUN, super::COMPONENT_IN];
            ins.extend(typed_pins(&inputs, true));
            NodeDef { inputs: leak_pins(ins), ..*base }
        }
        "componentEventStart" => {
            let mut outs = vec![THEN, PinDef::new("source", "Source", PinType::Component)];
            outs.extend(typed_pins(&inputs, false));
            NodeDef { outputs: leak_pins(outs), ..*base }
        }
        _ => return None,
    };
    let def: &'static NodeDef = Box::leak(Box::new(def));
    made.push((node.kind.clone(), inputs, outputs, called, def));
    Some(def)
}

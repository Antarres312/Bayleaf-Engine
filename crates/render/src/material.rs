//! Material graphs: their node kinds and the compiler that turns a graph into a WGSL surface function.
//!
//! The mesh shader asks `surface(s)` for the base colour, metallic, roughness, emission and opacity
//! of each pixel and then applies the lighting. Meshes without a material use a built-in `surface`
//! that reads the mesh component's colour and sliders; a material graph replaces it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_graph::{Catalog, Graph, ModelMap, NodeDef, PinDef, PinDefault, PinType, Problem, SettingDef, SettingKind, VariableType, summary};

use PinType::{Any, Color, Float, Vec3};

mod registered;
pub mod variant;

pub use registered::{Expr, KindCompiler, KindStep, ValueStep};

const fn pin(name: &'static str, label: &'static str, ty: PinType) -> PinDef {
    PinDef::new(name, label, ty)
}

const fn number(name: &'static str, label: &'static str, ty: PinType, value: f32) -> PinDef {
    PinDef::with(name, label, ty, PinDefault::Float(value))
}

const fn node(
    kind: &'static str,
    label: &'static str,
    category: &'static str,
    description: &'static str,
    inputs: &'static [PinDef],
    outputs: &'static [PinDef],
) -> NodeDef {
    NodeDef { kind, label, category, description, inputs, outputs, settings: &[], unique: false, ..NodeDef::BASE }
}

const MATH_OUT: &[PinDef] = &[pin("result", "Result", Any)];

/// The outline option of a material's output: a rim of the width, in the colour, round what
/// [`OutlineAround`] says.
const OUTLINE_SETTINGS: &[SettingDef] = &[
    SettingDef { name: "outlineWidth", label: "Outline Width", kind: SettingKind::Float(0.0), ..SettingDef::BASE },
    SettingDef { name: "outlineColor", label: "Outline Color", kind: SettingKind::Color([0.0, 0.0, 0.0]), ..SettingDef::BASE },
    SettingDef { name: "outlineAround", label: "Outline Around", kind: SettingKind::Choice(OutlineAround::WORDS), ..SettingDef::BASE },
];

/// What a material's outline goes round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutlineAround {
    /// The edges the camera sees of the shape itself: its back faces, grown along their normals.
    #[default]
    VisibleEdges,
    /// The part of the shape that shows on screen: a band round it, so it also runs where another
    /// shape (a floor it stands in) cuts it or covers it.
    VisiblePart,
    /// The whole shape, also where others hide it: a band round all of it, over what is in front.
    WholeShape,
}

impl OutlineAround {
    /// The words a graph stores, in the order of the variants; the first is the default.
    pub const WORDS: &'static [&'static str] = &["Visible Edges", "Visible Part", "Whole Shape"];

    /// The choice a graph's word names; the default for any other.
    pub fn from_word(word: &str) -> Self {
        match word {
            "Visible Part" => Self::VisiblePart,
            "Whole Shape" => Self::WholeShape,
            _ => Self::VisibleEdges,
        }
    }

    /// Whether it is drawn as a band round a mask of the shape on screen (not grown back faces).
    pub fn banded(self) -> bool {
        self != Self::VisibleEdges
    }
}

/// A material's outline: its colour (linear RGB), width in world units and what it goes round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub color: [f32; 3],
    pub width: f32,
    pub around: OutlineAround,
}

/// How an Image node's image repeats past 0 to 1: tiled, its edge pixels kept, or tiled mirrored.
pub const IMAGE_WRAPS: &[&str] = &["Repeat", "Clamp", "Mirror"];
/// Which set of a model's texture coordinates the Texture Coordinates node gives.
pub const UV_SETS: &[&str] = &["First", "Second"];
/// How an Image node reads between pixels: blended, or the nearest pixel (hard steps).
pub const IMAGE_FILTERS: &[&str] = &["Linear", "Nearest"];
/// The samplers Image nodes read through, one for each wrap and filter (wrap times the filters plus
/// the filter): the first, Repeat and Linear, is the group's own (`material_sampler`, which an
/// image's import settings can make sharp); the others are fixed and sit at group 2's bindings from
/// [`SAMPLER_BINDING`] on, in this order, declared by the surfaces that read through them.
pub const IMAGE_SAMPLERS: usize = 6;
/// Group 2's binding of the second sampler of [`IMAGE_SAMPLERS`] (Repeat and Nearest).
pub const SAMPLER_BINDING: u32 = 7;

/// The wrap and filter of sampler `mode` of [`IMAGE_SAMPLERS`].
pub const fn sampler_mode(mode: usize) -> (usize, usize) {
    (mode / IMAGE_FILTERS.len(), mode % IMAGE_FILTERS.len())
}

pub use bayleaf_graph::ramp::{INTERPOLATIONS, interpolation_of, ramp_color, ramp_stops, sort_stops, stops_of};

/// A surface facing straight out, as a tangent-space normal: x along the image's right, y up it,
/// z out of the surface.
const FLAT_NORMAL: [f32; 3] = [0.0, 0.0, 1.0];

/// The property a Property node reads, by name (declared in the graph's `properties`).
const PROPERTY_NAME: SettingDef = SettingDef::new("name", "Property", SettingKind::Name(""));
/// The type of the property a Property node names (`["color"]`; a number when left out), which its
/// pins follow; kept in step with the declaration by the `graph.*` commands, and not shown.
const PROPERTY_ITEM: SettingDef = SettingDef::new("item", "Type", SettingKind::Names);

/// The Property node as the catalog lists it: of a number, until it names a property.
const PROPERTY_NODE: NodeDef = NodeDef {
    kind: "property",
    label: "Property",
    category: "Inputs",
    description: "A property of this material: a number, vector, colour or image each object (and each material variant) may set, else the default in the material's panel. An image property reads its image by Coordinates, as an Image node does, and may take each model's own map.",
    inputs: &[],
    outputs: &[pin("value", "Value", Float)],
    settings: &[PROPERTY_NAME, PROPERTY_ITEM],
    unique: false,
    search: &["parameter", "per object", "override", "exposed"],
    variant: Some(property_variant),
    ..NodeDef::BASE
};

/// A Property node of a vector, a colour or an image.
const PROPERTY_VECTOR: NodeDef = NodeDef { outputs: &[pin("value", "Value", Vec3)], variant: None, ..PROPERTY_NODE };
const PROPERTY_COLOR: NodeDef = NodeDef { outputs: &[pin("value", "Value", Color)], variant: None, ..PROPERTY_NODE };
const PROPERTY_IMAGE: NodeDef = NodeDef {
    inputs: &[PinDef::with("uv", "Coordinates", Vec3, PinDefault::Implicit("uv"))],
    outputs: &[pin("color", "Color", Color), pin("alpha", "Alpha", Float)],
    settings: &[
        PROPERTY_NAME,
        PROPERTY_ITEM,
        SettingDef::new("wrap", "Wrap", SettingKind::Choice(IMAGE_WRAPS)),
        SettingDef::new("filter", "Filter", SettingKind::Choice(IMAGE_FILTERS)),
    ],
    variant: None,
    ..PROPERTY_NODE
};

/// The types a material's properties may be.
pub const PROPERTY_TYPES: [VariableType; 4] = [VariableType::Number, VariableType::Vector, VariableType::Color, VariableType::Image];

/// The type a Property node holds (its `item`): a number when it says none.
pub fn property_item(node: &bayleaf_graph::Node) -> VariableType {
    node.values
        .get("item")
        .and_then(|v| v.as_array()?.first()?.as_str().and_then(VariableType::from_code))
        .filter(|t| PROPERTY_TYPES.contains(t))
        .unwrap_or(VariableType::Number)
}

/// The `item` value of a Property node of `ty`.
pub fn property_item_value(ty: VariableType) -> serde_json::Value {
    serde_json::json!([ty.code()])
}

/// A Property node's pins, by the type it holds.
fn property_variant(node: &bayleaf_graph::Node) -> Option<&'static NodeDef> {
    match property_item(node) {
        VariableType::Vector => Some(&PROPERTY_VECTOR),
        VariableType::Color => Some(&PROPERTY_COLOR),
        VariableType::Image => Some(&PROPERTY_IMAGE),
        _ => None,
    }
}

/// The node kinds of material graphs.
pub const CATALOG: Catalog = Catalog {
    domain: "material",
    label: "Material",
    extension: "bmaterial",
    converts: false,
    starter: &[("output", [360.0, 40.0])],
    variant: bayleaf_graph::no_variant,
    upgrade: bayleaf_graph::no_upgrade,
    // Materials have no whole numbers; the list stays for the rule's sake.
    fractional: &[],
    added: std::borrow::Cow::Borrowed(&[]),
    nodes: std::borrow::Cow::Borrowed(&[
        NodeDef {
            kind: "output",
            label: "Material Output",
            category: "Output",
            description: "What the surface looks like, lit by the engine. Normal, when linked or set, turns the surface the way a normal map says (x along its texture's right, y up it, z out of it; a Normal Map node gives it from an image), for meshes and for sprites in the light of 2D lights. A material has one output: this or Custom Lighting Output.",
            inputs: &[
                PinDef::with("baseColor", "Base Color", Color, PinDefault::Color([0.8, 0.8, 0.8])),
                number("metallic", "Metallic", Float, 0.0),
                number("roughness", "Roughness", Float, 0.5),
                PinDef::with("emissive", "Emission", Color, PinDefault::Color([0.0, 0.0, 0.0])),
                number("opacity", "Opacity", Float, 1.0),
                PinDef::with("normal", "Normal", Vec3, PinDefault::Vec3(FLAT_NORMAL)),
            ],
            outputs: &[],
            settings: OUTLINE_SETTINGS,
            unique: true,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "customLighting",
            label: "Custom Lighting Output",
            category: "Output",
            description: "The colour the surface shows, worked out by the graph itself (with the Lights nodes and Lit Surface) instead of the engine's lighting. Normal, when linked or set, turns the surface the way a normal map says, as the Material Output's does, before the rest of the graph reads it: the Lights nodes, This Light's N·L, Lit Surface and the Normal node all follow the bumps (what leads into Normal reads the surface unbent, and no light).",
            inputs: &[
                PinDef::with("color", "Color", Color, PinDefault::Color([0.8, 0.8, 0.8])),
                number("alpha", "Opacity", Float, 1.0),
                PinDef::with("normal", "Normal", Vec3, PinDefault::Vec3(FLAT_NORMAL)),
            ],
            outputs: &[],
            settings: OUTLINE_SETTINGS,
            unique: true,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "eachLightOutput",
            label: "Each Light Output",
            category: "Output",
            description: "How one light becomes colour, worked out again for every light that reaches the pixel (the main light and the others) from what This Light gives; an Each Light Sum in the rest of the graph reads their sum. What leads into it reads This Light and the pixel, not images or the other Lights nodes. Meshes only.",
            inputs: &[PinDef::with("color", "Color", Color, PinDefault::Color([0.0, 0.0, 0.0]))],
            outputs: &[],
            settings: &[],
            unique: true,
            ..NodeDef::BASE
        },
        node(
            "mainLight",
            "Main Light",
            "Lights",
            "The main light at this point (the sun when there is one): the direction towards it, its colour and strength, and how much of it the shadows let through (1 lit).",
            &[],
            &[pin("direction", "Direction", Vec3), pin("color", "Color", Color), pin("shadow", "Shadow", Float)],
        ),
        node(
            "otherLights",
            "Other Lights",
            "Lights",
            "The light every other light gives this point, added up (facing them, past shadows).",
            &[],
            &[pin("color", "Color", Color)],
        ),
        node(
            "allLights",
            "All Lights",
            "Lights",
            "The light every light gives this point, main light included, added up: each one's colour times how much the surface faces it, its falloff and its shadow; and how bright that is as one number, to cut into bands.",
            &[],
            &[pin("color", "Color", Color), pin("strength", "Strength", Float)],
        ),
        node(
            "thisLight",
            "This Light",
            "Lights",
            "One light, for what leads into the Each Light Output, which runs for each light in turn: N·L (how much the surface faces it, −1 to 1), its falloff with distance and cone (0 to 1), how much of it the shadows let through (1 lit), its colour and strength, the direction towards it, and 1 when it is the main light (0 for the others).",
            &[],
            &[
                pin("nDotL", "N·L", Float),
                pin("falloff", "Falloff", Float),
                pin("shadow", "Shadow", Float),
                pin("color", "Color", Color),
                pin("direction", "Direction", Vec3),
                pin("main", "Main Light", Float),
            ],
        ),
        node(
            "eachLightSum",
            "Each Light Sum",
            "Lights",
            "What the Each Light Output gives for every light reaching this point, added up; and how bright that is as one number.",
            &[],
            &[pin("color", "Color", Color), pin("strength", "Strength", Float)],
        ),
        node(
            "ambientLight",
            "Ambient Light",
            "Lights",
            "The light from all around at this point that a matte surface facing the surface's normal gets, as the engine's own lighting gives it there: the sky's (or the image of the surroundings'), a Baked Light Area's where there is one, or the still shape's own light map; and how bright that is as one number. Times a colour, it is that colour in the shade, so a toon band in shadow darkens in a closed room.",
            &[],
            &[pin("color", "Color", Color), pin("strength", "Strength", Float)],
        ),
        NodeDef {
            kind: "litSurface",
            label: "Lit Surface",
            category: "Lights",
            description: "The surface lit as the engine lights it with a Material Output (the light from all around, each light with its shadow, reflections of the surroundings), to work on in a Custom Lighting Output: the colour (with Emission added), the light it sends back evenly (Diffuse) and the light it mirrors (Specular) apart, and how bright the light reaching it is as one number (what a white matte surface there would show), to cut into bands. It faces the surface's normal, which the Custom Lighting Output's Normal bends. Meshes only: sprites get their colour unlit.",
            inputs: &[
                PinDef::with("baseColor", "Base Color", Color, PinDefault::Color([0.8, 0.8, 0.8])),
                number("metallic", "Metallic", Float, 0.0),
                number("roughness", "Roughness", Float, 0.5),
                PinDef::with("emissive", "Emission", Color, PinDefault::Color([0.0, 0.0, 0.0])),
                number("occlusion", "Occlusion", Float, 1.0),
            ],
            outputs: &[pin("color", "Color", Color), pin("diffuse", "Diffuse", Color), pin("specular", "Specular", Color), pin("strength", "Strength", Float)],
            settings: &[],
            unique: false,
            search: &["standard", "lit", "shaded", "pbr", "physically based", "toon"],
            ..NodeDef::BASE
        },
        node("viewDirection", "View Direction", "Inputs", "From the point towards the camera.", &[], &[pin("direction", "Direction", Vec3)]),
        node(
            "screenPosition",
            "Screen Position",
            "Inputs",
            "Where the pixel is on the screen, 0 to 1 from the top left, as a vector (x, y, 0).",
            &[],
            &[pin("position", "Position", Vec3)],
        ),
        node(
            "dot",
            "Dot Product",
            "Math",
            "How much two directions agree: 1 the same, 0 at right angles, −1 opposite (for unit vectors).",
            &[pin("a", "A", Vec3), pin("b", "B", Vec3)],
            &[pin("result", "Result", Float)],
        ),
        node("normalize", "Normalize", "Math", "The same direction with length 1.", &[pin("vector", "Vector", Vec3)], &[pin("vector", "Vector", Vec3)]),
        node(
            "step",
            "Step",
            "Math",
            "0 below the edge, 1 from the edge up: a hard band.",
            &[number("edge", "Edge", Float, 0.5), number("value", "Value", Any, 0.0)],
            MATH_OUT,
        ),
        node(
            "smoothstep",
            "Smooth Step",
            "Math",
            "0 below Low, 1 above High, a smooth curve between: a soft band.",
            &[number("low", "Low", Float, 0.0), number("high", "High", Float, 1.0), number("value", "Value", Any, 0.5)],
            MATH_OUT,
        ),
        node(
            "posterize",
            "Posterize",
            "Math",
            "Cuts values from 0 to 1 into a number of flat bands (2 or more).",
            &[number("value", "Value", Any, 0.0), number("steps", "Bands", Float, 3.0)],
            MATH_OUT,
        ),
        node(
            "remap",
            "Remap",
            "Math",
            "Moves a value from one range to another: From Low becomes To Low and From High To High.",
            &[
                number("value", "Value", Any, 0.5),
                number("fromLow", "From Low", Float, 0.0),
                number("fromHigh", "From High", Float, 1.0),
                number("toLow", "To Low", Float, 0.0),
                number("toHigh", "To High", Float, 1.0),
            ],
            MATH_OUT,
        ),
        NodeDef {
            kind: "valueToColor",
            label: "Value to Color",
            category: "Math",
            description: bayleaf_graph::ramp::DESCRIPTION,
            inputs: &[number("value", "Value", Float, 0.5)],
            outputs: &[pin("color", "Color", Color), pin("alpha", "Alpha", Float)],
            settings: bayleaf_graph::ramp::SETTINGS,
            search: bayleaf_graph::ramp::SEARCH,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "number",
            label: "Number",
            category: "Values",
            description: "A fixed number.",
            inputs: &[],
            outputs: &[pin("value", "Value", Float)],
            settings: &[SettingDef { name: "value", label: "Value", kind: SettingKind::Float(1.0), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "color",
            label: "Color",
            category: "Values",
            description: "A fixed colour.",
            inputs: &[],
            outputs: &[pin("color", "Color", Color)],
            settings: &[SettingDef { name: "color", label: "Color", kind: SettingKind::Color([1.0, 1.0, 1.0]), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        node(
            "vector",
            "Make Vector",
            "Values",
            "A vector from three numbers.",
            &[number("x", "X", Float, 0.0), number("y", "Y", Float, 0.0), number("z", "Z", Float, 0.0)],
            &[pin("vector", "Vector", Vec3)],
        ),
        node(
            "split",
            "Split Vector",
            "Values",
            "The three numbers of a vector or colour.",
            &[pin("vector", "Vector", Vec3)],
            &[pin("x", "X", Float), pin("y", "Y", Float), pin("z", "Z", Float)],
        ),
        node(
            "objectColor",
            "Object Color",
            "Inputs",
            "The colour set on the object's Mesh component; on a sprite, its colour times its image.",
            &[],
            &[pin("color", "Color", Color), pin("alpha", "Alpha", Float)],
        ),
        node("time", "Time", "Inputs", "Seconds since the view started; animates the material.", &[], &[pin("seconds", "Seconds", Float)]),
        node("position", "World Position", "Inputs", "Where the pixel is in the world.", &[], &[pin("position", "Position", Vec3)]),
        node(
            "localPosition",
            "Local Position",
            "Inputs",
            "Where the pixel is in the object's own space: from the object's origin, before its rotation and scale, so a pattern stays on the object as it moves.",
            &[],
            &[pin("position", "Position", Vec3)],
        ),
        node("objectPosition", "Object Position", "Inputs", "Where the object's origin is in the world.", &[], &[pin("position", "Position", Vec3)]),
        node(
            "objectRotation",
            "Object Rotation",
            "Inputs",
            "How the object is turned in the world, in degrees about X, Y and Z, as its Transform gives it.",
            &[],
            &[pin("rotation", "Rotation", Vec3)],
        ),
        node(
            "objectScale",
            "Object Scale",
            "Inputs",
            "How much the object is scaled in the world along its own axes; on a sprite, its width and height in the world.",
            &[],
            &[pin("scale", "Scale", Vec3)],
        ),
        NodeDef {
            kind: "uv",
            label: "Texture Coordinates",
            category: "Inputs",
            description: "Where on the shape's surface the pixel is: 0 to 1 across each face, as a vector (u, v, 0). Set chooses the model's first set of texture coordinates or its second (the first again on a model without one; a shape reading the second is not lit by a light map, which takes it).",
            inputs: &[],
            outputs: &[pin("uv", "Coordinates", Vec3)],
            settings: &[SettingDef::new("set", "Set", SettingKind::Choice(UV_SETS))],
            unique: false,
            ..NodeDef::BASE
        },
        PROPERTY_NODE,
        NodeDef {
            kind: "texture",
            label: "Image",
            category: "Inputs",
            description: "Colours from an image (PNG, JPEG, OpenEXR) or a Camera Picture, laid over the surface by its texture coordinates. Wrap says what lies past 0 and 1: the image again (Repeat), its edge pixels (Clamp, so a colour table read at its ends keeps them) or the image mirrored (Mirror). Filter Linear blends between pixels; Nearest takes the nearest one, for hard steps.",
            inputs: &[PinDef::with("uv", "Coordinates", Vec3, PinDefault::Implicit("uv"))],
            outputs: &[pin("color", "Color", Color), pin("alpha", "Alpha", Float)],
            settings: &[
                SettingDef::new("image", "Image File", SettingKind::Text("")).file(bayleaf_assets::picture::SHOWN_EXTENSIONS),
                SettingDef::new("wrap", "Wrap", SettingKind::Choice(IMAGE_WRAPS)),
                SettingDef::new("filter", "Filter", SettingKind::Choice(IMAGE_FILTERS)),
            ],
            unique: false,
            ..NodeDef::BASE
        },
        node("normal", "Normal", "Inputs", "Which way the surface faces, in world space.", &[], &[pin("normal", "Normal", Vec3)]),
        node(
            "normalMap",
            "Normal Map",
            "Inputs",
            "A normal map's colour (from an Image whose import settings read it as plain numbers) as the way the surface faces across it, for the Material Output's Normal: x along the image's right, y up it, z out of the surface, as the image lies at the texture coordinates it is read with. Strength tilts it more (above 1) or less (0 is flat).",
            &[PinDef::with("color", "Color", Color, PinDefault::Color([0.5, 0.5, 1.0])), number("strength", "Strength", Float, 1.0)],
            &[pin("normal", "Normal", Vec3)],
        ),
        node(
            "fresnel",
            "Edge Glow",
            "Inputs",
            "1 where the surface turns away from the viewer, 0 where it faces them.",
            &[number("power", "Sharpness", Float, 5.0)],
            &[pin("factor", "Factor", Float)],
        ),
        node("add", "Add", "Math", "A + B.", &[number("a", "A", Any, 0.0), number("b", "B", Any, 0.0)], MATH_OUT),
        node("subtract", "Subtract", "Math", "A − B.", &[number("a", "A", Any, 0.0), number("b", "B", Any, 0.0)], MATH_OUT),
        node("multiply", "Multiply", "Math", "A × B.", &[number("a", "A", Any, 1.0), number("b", "B", Any, 1.0)], MATH_OUT),
        node("divide", "Divide", "Math", "A ÷ B.", &[number("a", "A", Any, 1.0), number("b", "B", Any, 1.0)], MATH_OUT),
        node(
            "blend",
            "Lerp",
            "Math",
            "Linear interpolation (a blend): from A (factor 0) to B (factor 1) on a straight line; factors outside 0 to 1 go past A or B.",
            &[number("a", "A", Any, 0.0), number("b", "B", Any, 1.0), number("factor", "Factor", Float, 0.5)],
            MATH_OUT,
        ),
        node(
            "inverseLerp",
            "Inverse Lerp",
            "Math",
            "Where the value lies from A to B: 0 at A, 1 at B, 0.5 halfway, and past 0 or 1 beyond them; 0 when A and B are equal.",
            &[number("a", "A", Float, 0.0), number("b", "B", Float, 1.0), number("value", "Value", Any, 0.5)],
            MATH_OUT,
        ),
        node(
            "power",
            "Power",
            "Math",
            "Base to the power of the exponent.",
            &[number("base", "Base", Any, 1.0), number("exponent", "Exponent", Float, 2.0)],
            MATH_OUT,
        ),
        node(
            "squareRoot",
            "Square Root",
            "Math",
            "The number that times itself gives the input (0 below 0); for a vector, of each part.",
            &[number("value", "Value", Any, 1.0)],
            MATH_OUT,
        ),
        node(
            "vectorLength",
            "Vector Length",
            "Math",
            "How long a vector is: the distance from 0 to the point it names.",
            &[pin("vector", "Vector", Vec3)],
            &[pin("length", "Length", Float)],
        ),
        node("oneMinus", "One Minus", "Math", "1 − the input.", &[number("value", "Value", Any, 0.0)], MATH_OUT),
        node("clamp", "Clamp 0 to 1", "Math", "Keeps the input between 0 and 1.", &[number("value", "Value", Any, 0.0)], MATH_OUT),
        node("sine", "Sine", "Math", "The sine of the input, in radians.", &[number("value", "Value", Any, 0.0)], MATH_OUT),
        node(
            "checker",
            "Checker",
            "Patterns",
            "Alternating 0 and 1 cubes in space.",
            &[PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")), number("scale", "Cells per Unit", Float, 1.0)],
            &[pin("value", "Value", Float)],
        ),
        node(
            "noise",
            "Noise",
            "Patterns",
            "Smooth random values between 0 and 1.",
            &[PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")), number("scale", "Scale", Float, 1.0)],
            &[pin("value", "Value", Float)],
        ),
        NodeDef {
            kind: "fractalNoise",
            label: "Fractal Noise",
            category: "Patterns",
            description: "Noise in layers, each finer and fainter than the one before: Smooth for clouds and terrain, Ridged for sharp crests, Billowy for puffy shapes. Detail is how many layers (1 to 8), Roughness how strong each finer one is, Lacunarity how much finer.",
            inputs: &[
                PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")),
                number("scale", "Scale", Float, 1.0),
                number("detail", "Detail", Float, 4.0),
                number("roughness", "Roughness", Float, 0.5),
                number("lacunarity", "Lacunarity", Float, 2.0),
            ],
            outputs: &[pin("value", "Value", Float)],
            settings: &[SettingDef { name: "kind", label: "Kind", kind: SettingKind::Choice(&["Smooth", "Ridged", "Billowy"]), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        node(
            "voronoi",
            "Voronoi",
            "Patterns",
            "Cells round scattered points: Distance to the nearest point (0 at it), Edge (0 on a border between cells), and a random value 0 to 1 for each cell. Randomness 0 lines the points up in a grid.",
            &[
                PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")),
                number("scale", "Scale", Float, 1.0),
                number("randomness", "Randomness", Float, 1.0),
            ],
            &[pin("distance", "Distance", Float), pin("edge", "Edge", Float), pin("cell", "Cell Value", Float)],
        ),
        NodeDef {
            kind: "waves",
            label: "Waves",
            category: "Patterns",
            description: "Soft stripes from 0 to 1: Bands along X, or Rings round the centre. Distortion bends them with noise.",
            inputs: &[
                PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")),
                number("scale", "Scale", Float, 1.0),
                number("distortion", "Distortion", Float, 0.0),
            ],
            outputs: &[pin("value", "Value", Float)],
            settings: &[SettingDef { name: "kind", label: "Kind", kind: SettingKind::Choice(&["Bands", "Rings"]), ..SettingDef::BASE }],
            unique: false,
            ..NodeDef::BASE
        },
        NodeDef {
            kind: "gradient",
            label: "Gradient",
            category: "Patterns",
            description: "0 to 1 across the coordinates: Linear along X, Quadratic (eased), Spherical (1 at the middle, 0 half a unit away) or Radial (round the middle); the middle is X and Y 0.5, the centre of texture coordinates.",
            inputs: &[PinDef::with("uv", "Coordinates", Vec3, PinDefault::Implicit("uv"))],
            outputs: &[pin("value", "Value", Float)],
            settings: &[SettingDef {
                name: "kind",
                label: "Kind",
                kind: SettingKind::Choice(&["Linear", "Quadratic", "Spherical", "Radial"]),
                ..SettingDef::BASE
            }],
            unique: false,
            ..NodeDef::BASE
        },
        node(
            "random",
            "Random",
            "Patterns",
            "A different random value 0 to 1 for every point (white noise), and a random colour; Scale sets how fine.",
            &[PinDef::with("position", "Position", Vec3, PinDefault::Implicit("position")), number("scale", "Scale", Float, 100.0)],
            &[pin("value", "Value", Float), pin("color", "Color", Color)],
        ),
    ]),
};

/// The node kinds of material graphs: [`CATALOG`] with those the engine's modules and a project's
/// plugins registered (`bayleaf_graph::register`), as editors, commands and the compiler use them.
pub fn catalog() -> &'static Catalog {
    bayleaf_graph::registered(&CATALOG)
}

/// Most images one material may use.
pub const MAX_TEXTURES: usize = 4;

/// A material graph turned into shader code.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledMaterial {
    /// The image files its Image nodes read, by texture slot, as written in the graph.
    pub textures: Vec<String>,
    /// WGSL `fn surface(s: SurfaceIn) -> Surface`.
    pub surface: String,
    /// Identifies the shader: equal code, equal key.
    pub key: u64,
    /// Drawn with blending, after opaque objects.
    pub transparent: bool,
    /// Uses time, so views that show it keep redrawing.
    pub animated: bool,
    /// An outline around the shape.
    pub outline: Option<Outline>,
    /// Reads the 3D lights (Main Light, Other Lights, All Lights, Each Light Sum, Ambient Light, Lit Surface),
    /// which sprites do not take.
    pub lights: bool,
    /// The numbers and colours set in the graph, which the shader reads from `material_values`
    /// (each in its own slot), so changing one needs no new shader: only these differ.
    pub values: Vec<[f32; 4]>,
    /// Identifies `values`: equal numbers, equal key (0 with none).
    pub values_key: u64,
    /// The surface's roughness when the graph sets it as a plain number (its Material Output's
    /// Roughness not linked), for choosing the shapes that reflect a picture of their own
    /// ([`crate::reflections`]); `None` when it is worked out for each pixel or the material lights
    /// itself.
    pub roughness: Option<f32>,
    /// The properties the graph declares, in order: what each object (and each variant) may set.
    pub properties: Vec<MaterialProperty>,
    /// Reads the second set of texture coordinates (a Texture Coordinates node set to Second),
    /// which a light map would take: a shape drawn with it is not light-mapped.
    pub reads_second_uvs: bool,
}

/// A property of a compiled material: its name and type, what it is unless something sets it, and
/// where the shader reads it (a slot of the values, or the texture slots of an image).
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialProperty {
    pub name: String,
    /// A number, vector, colour or image ([`PROPERTY_TYPES`]).
    pub ty: VariableType,
    /// Its value where nothing else sets it: the graph's default, or the variant's value. A number,
    /// three numbers, or an image's path (`""` for none).
    pub default: serde_json::Value,
    /// For a number: the range the Inspector keeps to, and whether a value typed in may go past it.
    pub range: Option<[f64; 2]>,
    pub overridable: bool,
    /// An image property's map from the model the material is drawn on, used before its default.
    pub from_model: Option<ModelMap>,
    /// The slot of `values` the shader reads a number, vector or colour from; `None` when no node
    /// reads it.
    pub slot: Option<usize>,
    /// The texture slots an image property's image fills (one for each way its nodes read it).
    pub textures: Vec<usize>,
    /// The texture slots whose image a material variant chose (taking the place of the model's map).
    pub chosen: bool,
}

/// What a value set for a property is: a number, three numbers, or text (an image's path).
fn fits_property(ty: VariableType, value: &serde_json::Value) -> bool {
    ty.fits(value)
}

impl MaterialProperty {
    /// The four numbers of the values slot that hold `value`, when it fits the property.
    fn packed(&self, value: &serde_json::Value) -> Option<[f32; 4]> {
        if !fits_property(self.ty, value) {
            return None;
        }
        match self.ty {
            VariableType::Number => Some([value.as_f64()? as f32, 0.0, 0.0, 0.0]),
            VariableType::Vector | VariableType::Color => {
                let [x, y, z] = bayleaf_graph::as_triple(value)?;
                Some([x, y, z, 0.0])
            }
            _ => None,
        }
    }
}

/// Values set for a material's properties, by name, as a mesh or a variant keeps them.
pub type PropertyValues = std::collections::BTreeMap<String, serde_json::Value>;

/// What [`CompiledMaterial::set_values`] could not use: names the material does not declare, and
/// values not of their property's type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unused {
    pub unknown: Vec<String>,
    pub mistyped: Vec<String>,
}

impl Unused {
    pub fn is_empty(&self) -> bool {
        self.unknown.is_empty() && self.mistyped.is_empty()
    }
}

/// How many numbers and colours a material's shader reads from its values; past these, the rest
/// are written into the shader.
pub const MAX_VALUES: usize = 64;

/// The key of a material's values, for [`CompiledMaterial::values_key`].
pub fn values_key(values: &[[f32; 4]]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for v in values {
        for n in v {
            n.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish() | 1
}

/// What material graphs are compiled against, in every shader that draws with them: the
/// `Surface` and `SurfaceIn` structs and the pattern helpers the nodes call. A shader puts it at
/// its `// @material` mark, and the compiled `surface` at its `// @surface` mark.
pub const SURFACE_WGSL: &str = include_str!("shaders/material.wgsl");

impl CompiledMaterial {
    /// A property by name.
    pub fn property(&self, name: &str) -> Option<&MaterialProperty> {
        self.properties.iter().find(|p| p.name == name)
    }

    /// Whether an image property takes a map from the model it is drawn on (so each part of a
    /// model draws with its own maps).
    pub fn from_model(&self) -> bool {
        self.properties.iter().any(|p| p.from_model.is_some() && !p.chosen)
    }

    /// Sets the properties `values` names, as a variant does: each value becomes the property's
    /// default (an image's path takes the place of the model's map). Values of a property it does
    /// not declare, or not of its type, are left out and said.
    pub fn set_values(&mut self, values: &PropertyValues) -> Unused {
        let mut unused = Unused::default();
        for (name, value) in values {
            let Some(index) = self.properties.iter().position(|p| p.name == *name) else {
                unused.unknown.push(name.clone());
                continue;
            };
            let property = &self.properties[index];
            if !fits_property(property.ty, value) {
                unused.mistyped.push(name.clone());
                continue;
            }
            if property.ty == VariableType::Image {
                let path = value.as_str().unwrap_or_default().trim().to_owned();
                for slot in property.textures.clone() {
                    if let Some(texture) = self.textures.get_mut(slot) {
                        texture.clone_from(&path);
                    }
                }
                let property = &mut self.properties[index];
                property.default = serde_json::Value::from(path);
                property.chosen = true;
                continue;
            }
            if let (Some(slot), Some(packed)) = (property.slot, property.packed(value))
                && let Some(kept) = self.values.get_mut(slot)
            {
                *kept = packed;
            }
            self.properties[index].default = value.clone();
        }
        self.values_key = values_key(&self.values);
        unused
    }

    /// The values the shader reads with an object's own `values` set over the material's (images
    /// left out: [`CompiledMaterial::image_values`] gives those); `None` when they change nothing.
    pub fn object_values(&self, values: &PropertyValues) -> Option<Vec<[f32; 4]>> {
        let mut made = self.values.clone();
        let mut changed = false;
        for (name, value) in values {
            let Some(property) = self.property(name).filter(|p| p.ty != VariableType::Image) else { continue };
            if let (Some(slot), Some(packed)) = (property.slot, property.packed(value))
                && made.get(slot).is_some_and(|kept| *kept != packed)
            {
                made[slot] = packed;
                changed = true;
            }
        }
        changed.then_some(made)
    }

    /// This material with other values in its slots (one object's): the same shader and images.
    pub fn with_slot_values(&self, values: Vec<[f32; 4]>) -> Self {
        Self { values_key: values_key(&values), values, ..self.clone() }
    }

    /// Whether the 2D path can draw this material on sprites, and why not.
    pub fn in_2d(&self) -> Result<(), String> {
        if self.lights {
            return Err("its Main Light, Other Lights, All Lights, Each Light Sum, Ambient Light or Lit Surface node reads the 3D lights, which sprites do not take (they take the light of Lights 2D)".to_owned());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    F,
    V,
}

/// WGSL code and its type.
type Code = (String, Ty);

struct Compiler<'g> {
    graph: &'g Graph,
    lines: Vec<String>,
    textures: Vec<String>,
    /// The sampler each texture slot is read through (of [`IMAGE_SAMPLERS`]): an image read two
    /// ways takes two slots, so each slot pairs with one sampler (as OpenGL counts them).
    modes: Vec<usize>,
    /// The nodes whose shared line is written in the function being compiled: an image's sample,
    /// a Lit Surface's lighting.
    sampled: std::collections::HashSet<u32>,
    done: HashMap<(u32, &'static str), Code>,
    animated: bool,
    /// Reads Main Light, Other Lights, All Lights, Each Light Sum or Ambient Light, so the shader works
    /// them out first.
    uses_lights: bool,
    /// The surface reads Ambient Light, so ambient occlusion darkens the share of the colour it
    /// gives (the shader works the surface out again without it).
    reads_ambient: bool,
    /// Reads the second set of texture coordinates (a Texture Coordinates node set to Second).
    reads_second_uvs: bool,
    /// Reads Each Light Sum: the sum of what the Each Light Output gives for each light.
    reads_each_light: bool,
    /// Has a Lit Surface node, which lights the surface itself in the 3D lights (sprites take none).
    lit_surface: bool,
    /// The numbers and colours set in the graph, read from `material_values`.
    values: Vec<[f32; 4]>,
    /// Which part of the graph is being compiled: the surface, or what leads into the Each Light
    /// Output, which the shader runs once for each light.
    part: Part,
    /// The graph's properties, with the slots their nodes read them from as they are compiled.
    properties: Vec<MaterialProperty>,
    /// For each texture slot, the image property that fills it (`None`: an Image node's file).
    owners: Vec<Option<String>>,
    /// What leads into the output's Normal reads images at different texture coordinates, so each
    /// Normal Map gives its normal turned into the first set's frame, where they can be blended.
    mixed_frames: bool,
}

/// The texture coordinates a tangent-space normal was read with: its x and y run along how these
/// change across the surface.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Frame {
    /// The first set.
    First,
    /// The second set.
    Second,
    /// Where the model's own map in this image property is read (`bl_model_uv`).
    Model(String),
}

/// A part of a material graph, compiled into a function of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// What leads into the Material Output or Custom Lighting Output: `surface`, run once a pixel.
    Surface,
    /// What leads into the Each Light Output: `bl_each_light`, run for each light in the light loop.
    EachLight,
    /// What leads into the Custom Lighting Output's Normal: `bl_surface_normal`, run before the
    /// lights are worked out, as they read the normal it gives.
    Normal,
}

/// The per-light function of a material without an Each Light Output: it gives no light, and the
/// light loop does not call it. Every surface a mesh shader draws with ends with it (the compiled
/// ones write their own).
pub const NO_EACH_LIGHT: &str = "const EACH_LIGHT: bool = false;
fn bl_each_light(s: SurfaceIn, light: LightIn) -> vec3<f32> {
    return vec3<f32>(0.0);
}
";

/// The bent normal of a surface whose normal nothing bends before the lights: the shader keeps
/// its own. Every surface a mesh or sprite shader draws with ends with it (the compiled ones with a
/// Custom Lighting Output's Normal write their own); a Material Output's Normal bends the normal in
/// `surface`, for the engine's lighting only.
pub const NO_BENT_NORMAL: &str = "const BENT_NORMAL: bool = false;
fn bl_surface_normal(s: SurfaceIn) -> vec3<f32> {
    return s.normal;
}
";

/// Compiles a material graph. Problems name the node they are on.
pub fn compile(graph: &Graph) -> Result<CompiledMaterial, Vec<Problem>> {
    if let Err(e) = graph.check(catalog()) {
        return Err(vec![Problem::graph(e.to_string())]);
    }
    let outputs: Vec<&bayleaf_graph::Node> = graph.nodes.iter().filter(|n| n.kind == "output" || n.kind == "customLighting").collect();
    let output = match outputs.as_slice() {
        [one] => *one,
        [] => return Err(vec![Problem::graph("add a Material Output node (or a Custom Lighting Output)")]),
        _ => return Err(vec![Problem::graph("a material has one output: remove the Material Output or the Custom Lighting Output")]),
    };
    let custom = output.kind == "customLighting";
    let mut compiler = Compiler {
        graph,
        lines: Vec::new(),
        textures: Vec::new(),
        modes: Vec::new(),
        sampled: Default::default(),
        done: HashMap::new(),
        animated: false,
        uses_lights: false,
        reads_ambient: false,
        reads_second_uvs: false,
        reads_each_light: false,
        lit_surface: false,
        values: Vec::new(),
        part: Part::Surface,
        properties: Vec::new(),
        owners: Vec::new(),
        mixed_frames: false,
    };
    compiler.mixed_frames = compiler.frames(output.id, "normal").len() > 1;
    for declared in &graph.properties {
        if !PROPERTY_TYPES.contains(&declared.ty) || !declared.shape.is_single() {
            return Err(vec![Problem::graph(format!(
                "property {} is a {}: a material's properties are numbers, vectors, colours or images",
                declared.name,
                declared.ty.label()
            ))]);
        }
        compiler.properties.push(MaterialProperty {
            name: declared.name.clone(),
            ty: declared.ty,
            default: declared.default.clone(),
            range: declared.inspector.range,
            overridable: declared.inspector.overridable,
            from_model: declared.from_model,
            slot: None,
            textures: Vec::new(),
            chosen: false,
        });
    }
    let mut problems = Vec::new();
    let mut fields = Vec::new();
    // Custom lighting: its colour goes out as emission, which the shader shows as it is.
    let pins: &[(&str, Ty)] = if custom {
        &[("color", Ty::V), ("alpha", Ty::F)]
    } else {
        &[("baseColor", Ty::V), ("metallic", Ty::F), ("roughness", Ty::F), ("emissive", Ty::V), ("opacity", Ty::F)]
    };
    for (pin, want) in pins {
        match compiler.input(output.id, pin).and_then(|value| convert(value, *want).map_err(|m| problem(output.id, &m))) {
            Ok(code) => fields.push(code),
            Err(p) => problems.push(p),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let each_light = each_light(graph, &mut compiler)?;
    let bent_normal = if custom { bent_normal(graph, output.id, &mut compiler)? } else { NO_BENT_NORMAL.to_owned() };
    if custom {
        let (color, alpha) = (fields[0].clone(), fields[1].clone());
        fields = vec!["vec3<f32>(0.0)".to_owned(), "0.0".to_owned(), "1.0".to_owned(), color, alpha];
    }
    // The surface's own normal, bent by the output's Normal when it is linked or set; and all the
    // light from around. A Custom Lighting Output's Normal bent it before the lights (`bl_surface_normal`).
    let bent = !custom && bends(graph, output.id);
    let normal = if bent {
        match compiler.input(output.id, "normal").and_then(|value| convert(value, Ty::V).map_err(|m| problem(output.id, &m))) {
            Ok(mapped) => compiler.bent_by(output.id, &mapped),
            Err(p) => return Err(vec![p]),
        }
    } else {
        "s.normal".to_owned()
    };
    fields.push(normal);
    fields.push("1.0".to_owned());
    let opacity = if custom { "alpha" } else { "opacity" };
    let transparent = graph.link_into(output.id, opacity).is_some() || graph.value(output.id, opacity).and_then(bayleaf_graph::as_f32).is_some_and(|v| v < 1.0);
    let width = graph.value(output.id, "outlineWidth").and_then(bayleaf_graph::as_f32).filter(|w| w.is_finite() && *w > 0.0);
    let around = OutlineAround::from_word(graph.value(output.id, "outlineAround").and_then(|v| v.as_str()).unwrap_or_default());
    let outline = width.map(|w| Outline {
        color: graph.value(output.id, "outlineColor").and_then(bayleaf_graph::as_triple).unwrap_or([0.0; 3]),
        width: w.min(MAX_OUTLINE),
        around,
    });
    let mut surface = String::new();
    if !compiler.values.is_empty() {
        // The graph's numbers and colours, beside its images: a new value is new data, not a new shader.
        let _ = writeln!(surface, "@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, {MAX_VALUES}>;");
    }
    // The fixed samplers its Image nodes read through, other than the group's own.
    let mut samplers: Vec<usize> = compiler.modes.iter().copied().filter(|m| *m != 0).collect();
    samplers.sort_unstable();
    samplers.dedup();
    for mode in samplers {
        let _ = writeln!(surface, "@group(2) @binding({}) var bl_sampler_{mode}: sampler;", SAMPLER_BINDING + mode as u32 - 1);
    }
    surface.push_str("fn surface(s: SurfaceIn) -> Surface {\n");
    for line in &compiler.lines {
        let _ = writeln!(surface, "    {line}");
    }
    let _ = writeln!(surface, "    return Surface({});\n}}", fields.join(", "));
    let (outline_color, outline_width) = outline.map_or(([0.0; 3], 0.0), |o| (o.color, o.width));
    surface.push_str(&each_light);
    surface.push_str(&bent_normal);
    let _ = writeln!(surface, "const USES_LIGHTS: bool = {};", compiler.uses_lights);
    let _ = writeln!(surface, "const CUSTOM_LIGHTING: bool = {custom};");
    let _ = writeln!(surface, "const READS_AMBIENT: bool = {};", compiler.reads_ambient);
    let _ = writeln!(surface, "const MODEL_UV: bool = {};", compiler.properties.iter().any(|p| p.from_model.is_some()));
    let _ = writeln!(surface, "const OUTLINE: vec4<f32> = vec4<f32>({}, {});", vec_lit(outline_color), lit(outline_width));
    if let Some(o) = outline.filter(|o| o.around.banded()) {
        // Drawn another way, so a shader of its own (its key differs from the rim's).
        let _ = writeln!(surface, "// Outline around: {}", OutlineAround::WORDS[o.around as usize]);
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    surface.hash(&mut hasher);
    transparent.hash(&mut hasher);
    let lights = compiler.uses_lights || compiler.lit_surface;
    let values_key = values_key(&compiler.values);
    let roughness = (!custom && graph.link_into(output.id, "roughness").is_none())
        .then(|| graph.value(output.id, "roughness").map_or(Some(DEFAULT_ROUGHNESS), bayleaf_graph::as_f32))
        .flatten();
    Ok(CompiledMaterial {
        surface,
        key: hasher.finish() | 1,
        transparent,
        animated: compiler.animated,
        textures: compiler.textures,
        outline,
        lights,
        values: compiler.values,
        values_key,
        roughness,
        properties: compiler.properties,
        reads_second_uvs: compiler.reads_second_uvs,
    })
}

/// Whether an output's Normal is linked or set.
fn bends(graph: &Graph, output: u32) -> bool {
    graph.link_into(output, "normal").is_some() || graph.value(output, "normal").is_some()
}

/// The surface's normal as the Custom Lighting Output's Normal bends it, as `bl_surface_normal`, or
/// [`NO_BENT_NORMAL`] when it is left flat. The shader works it out before the lights, which read
/// it, so what leads into it reads the surface unbent and no light; its images and values are the
/// surface's own (the same slots).
fn bent_normal(graph: &Graph, output: u32, surface: &mut Compiler<'_>) -> Result<String, Vec<Problem>> {
    if !bends(graph, output) {
        return Ok(NO_BENT_NORMAL.to_owned());
    }
    // Its own function: the lines and the samples written in it are not the surface's.
    let lines = std::mem::take(&mut surface.lines);
    let done = std::mem::take(&mut surface.done);
    let sampled = std::mem::take(&mut surface.sampled);
    let uses_lights = surface.uses_lights;
    surface.part = Part::Normal;
    let mapped = surface.input_as(output, "normal", Ty::V);
    surface.part = Part::Surface;
    surface.uses_lights = uses_lights;
    let own = std::mem::replace(&mut surface.lines, lines);
    surface.done = done;
    surface.sampled = sampled;
    let mapped = mapped.map_err(|p| vec![p])?;
    let bent = surface.bent_by(output, &mapped);
    let mut code = String::from("const BENT_NORMAL: bool = true;\nfn bl_surface_normal(s: SurfaceIn) -> vec3<f32> {\n");
    for line in &own {
        let _ = writeln!(code, "    {line}");
    }
    let _ = writeln!(code, "    return {bent};\n}}");
    Ok(code)
}

/// The Material Output's Roughness when the graph leaves it as it starts.
const DEFAULT_ROUGHNESS: f32 = 0.5;

/// The per-light function: what leads into the graph's Each Light Output as `bl_each_light`, or
/// [`NO_EACH_LIGHT`] without one. Compiled after the surface, with its numbers and colours in the
/// same values; it may read only what is there for each light (This Light) and the pixel.
fn each_light(graph: &Graph, surface: &mut Compiler<'_>) -> Result<String, Vec<Problem>> {
    let outputs: Vec<u32> = graph.nodes.iter().filter(|n| n.kind == "eachLightOutput").map(|n| n.id).collect();
    let output = match outputs.as_slice() {
        [] => {
            if let Some(sum) = graph.nodes.iter().find(|n| n.kind == "eachLightSum").filter(|_| surface.reads_each_light) {
                return Err(vec![problem(sum.id, "add an Each Light Output: Each Light Sum adds up what it gives for each light")]);
            }
            return Ok(NO_EACH_LIGHT.to_owned());
        }
        [one] => *one,
        [_, second, ..] => return Err(vec![problem(*second, "a material has one Each Light Output: remove this one")]),
    };
    if !surface.reads_each_light {
        return Err(vec![problem(
            output,
            "nothing reads this Each Light Output: link an Each Light Sum into the material's output to show the sum of what it gives",
        )]);
    }
    let mut part = Compiler {
        graph,
        lines: Vec::new(),
        textures: Vec::new(),
        // Images are refused here, so no sampler is chosen.
        modes: Vec::new(),
        sampled: Default::default(),
        done: HashMap::new(),
        animated: false,
        uses_lights: false,
        reads_ambient: false,
        reads_second_uvs: false,
        reads_each_light: false,
        lit_surface: false,
        values: std::mem::take(&mut surface.values),
        part: Part::EachLight,
        properties: std::mem::take(&mut surface.properties),
        owners: Vec::new(),
        mixed_frames: surface.mixed_frames,
    };
    let color = part.input_as(output, "color", Ty::V);
    surface.values = std::mem::take(&mut part.values);
    surface.properties = std::mem::take(&mut part.properties);
    surface.animated |= part.animated;
    surface.reads_second_uvs |= part.reads_second_uvs;
    let color = color.map_err(|p| vec![p])?;
    let mut code = String::from("const EACH_LIGHT: bool = true;\nfn bl_each_light(s: SurfaceIn, light: LightIn) -> vec3<f32> {\n");
    for line in &part.lines {
        let _ = writeln!(code, "    {line}");
    }
    let _ = writeln!(code, "    return {color};\n}}");
    Ok(code)
}

/// Why a node cannot be in `part` of the graph, if it cannot.
fn refused_in(part: Part, kind: &str, label: &str) -> Option<String> {
    match (part, kind) {
        (Part::Surface, "thisLight") => Some(
            "This Light gives one light at a time, so it only works in what leads into the Each Light Output; read the sum of what that gives with Each Light Sum"
                .to_owned(),
        ),
        (Part::EachLight, "texture" | "propertyImage") => Some(
            "an Image cannot lead into the Each Light Output, which runs once for each light; read images in the rest of the graph".to_owned(),
        ),
        (Part::EachLight, "mainLight" | "otherLights" | "allLights") => Some(format!(
            "{label} cannot lead into the Each Light Output, which runs once for each light; use This Light's outputs there"
        )),
        (Part::EachLight, "ambientLight") => Some(
            "Ambient Light cannot lead into the Each Light Output, which runs once for each light: the light from all around is the same for every light; add it to the Each Light Sum in the rest of the graph"
                .to_owned(),
        ),
        (Part::EachLight, "eachLightSum") => {
            Some("Each Light Sum cannot lead into the Each Light Output: it adds up what that output gives".to_owned())
        }
        (Part::EachLight, "litSurface") => {
            Some("Lit Surface cannot lead into the Each Light Output, which runs once for each light: it lights the surface with all of them; use it in the rest of the graph".to_owned())
        }
        (Part::Normal, "mainLight" | "otherLights" | "allLights" | "ambientLight" | "eachLightSum" | "litSurface" | "thisLight") => Some(format!(
            "{label} cannot lead into the Custom Lighting Output's Normal: the lights are worked out from the normal it gives, after it"
        )),
        _ => None,
    }
}

/// Widest outline, in world units.
const MAX_OUTLINE: f32 = 1.0;

fn problem(node: u32, message: &str) -> Problem {
    Problem::on(node, message)
}

fn convert((code, ty): Code, want: Ty) -> Result<String, String> {
    match (ty, want) {
        (Ty::F, Ty::V) => Ok(format!("vec3<f32>({code})")),
        (Ty::V, Ty::F) => Err("this input takes a number but gets a vector or colour; use Split Vector".to_owned()),
        _ => Ok(code),
    }
}

/// A WGSL float literal.
pub(crate) fn lit(value: f32) -> String {
    let text = format!("{value:?}");
    let text = if text.contains(['.', 'e']) { text } else { format!("{text}.0") };
    // The `f` suffix makes the literal an f32, so built-ins like `mix` never see only abstract floats.
    let text = format!("{text}f");
    if value < 0.0 { format!("({text})") } else { text }
}

fn vec_lit(v: [f32; 3]) -> String {
    format!("vec3<f32>({}, {}, {})", lit(v[0]), lit(v[1]), lit(v[2]))
}

fn vec4_lit(v: [f32; 4]) -> String {
    format!("vec4<f32>({}, {}, {}, {})", lit(v[0]), lit(v[1]), lit(v[2]), lit(v[3]))
}

impl Compiler<'_> {
    /// The surface's normal bent by `mapped`, what the output's Normal gets, in the frame of the
    /// texture coordinates it was read with.
    fn bent_by(&self, output: u32, mapped: &str) -> String {
        let frame = if self.mixed_frames { Frame::First } else { self.frame(output, "normal") };
        format!("bl_normal_map(s.normal, s.position, {}, normalize(({mapped}) + vec3<f32>(0.0, 0.0, 1e-6)))", self.frame_uv(&frame))
    }

    /// The frame of the tangent-space value an input gets: that of the images leading into it when
    /// they are read at the same coordinates, else the first set's.
    fn frame(&self, node: u32, pin: &str) -> Frame {
        match self.frames(node, pin).as_slice() {
            [one] => one.clone(),
            _ => Frame::First,
        }
    }

    /// The different texture coordinates the images leading into an input are read at; without an
    /// image, the sets its Texture Coordinates nodes give (a normal worked out from them).
    fn frames(&self, node: u32, pin: &str) -> Vec<Frame> {
        fn add(frames: &mut Vec<Frame>, frame: Frame) {
            if !frames.contains(&frame) {
                frames.push(frame);
            }
        }
        let (mut images, mut coordinates) = (Vec::new(), Vec::new());
        let mut open: Vec<u32> = self.graph.link_into(node, pin).map(|l| l.from.node).into_iter().collect();
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = open.pop() {
            let Some(n) = self.graph.node(id).filter(|_| seen.insert(id)) else { continue };
            let property = (n.kind == "property").then(|| self.graph.value(id, "name").and_then(|v| v.as_str()).unwrap_or_default());
            let property = property.and_then(|name| self.graph.properties.iter().find(|p| p.name == name && p.ty == VariableType::Image));
            match property {
                Some(p) if p.from_model.is_some() && self.own_coordinates(id) => add(&mut images, Frame::Model(p.name.clone())),
                Some(_) => add(&mut images, self.frame(id, "uv")),
                None if n.kind == "texture" => add(&mut images, self.frame(id, "uv")),
                None if n.kind == "uv" => add(&mut coordinates, if self.choice(id, "set", UV_SETS) == 1 { Frame::Second } else { Frame::First }),
                None => open.extend(self.graph.links.iter().filter(|l| l.to.node == id).map(|l| l.from.node)),
            }
        }
        if images.is_empty() { coordinates } else { images }
    }

    /// Whether an image node's Coordinates are left as they are.
    fn own_coordinates(&self, node: u32) -> bool {
        self.graph.link_into(node, "uv").is_none() && self.graph.value(node, "uv").is_none()
    }

    /// A frame's texture coordinates in the shader. What leads into the normal is compiled before,
    /// so a model map has its texture slot by then.
    fn frame_uv(&self, frame: &Frame) -> String {
        match frame {
            Frame::First => "s.uv".to_owned(),
            Frame::Second => "s.uv2".to_owned(),
            Frame::Model(name) => match self.owners.iter().position(|o| o.as_deref() == Some(name)) {
                Some(slot) => format!("bl_model_uv(s, {slot}u)"),
                None => "s.uv".to_owned(),
            },
        }
    }

    /// The code and type of an input: its link, its stored value, or its default.
    fn input(&mut self, node: u32, pin: &str) -> Result<Code, Problem> {
        let graph = self.graph;
        let (_, def) = graph.node_def(catalog(), node).map_err(|e| problem(node, &e.to_string()))?;
        let pin_def = def.input(pin).ok_or_else(|| problem(node, &format!("{} has no input {pin}", def.label)))?;
        if let Some(link) = self.graph.link_into(node, pin) {
            let (from, from_pin) = (link.from.node, link.from.pin.clone());
            return self.output(from, &from_pin);
        }
        let declared = match pin_def.ty {
            Float => Ty::F,
            _ => Ty::V,
        };
        if let Some(value) = self.graph.value(node, pin) {
            if let Some(v) = bayleaf_graph::as_f32(value) {
                return Ok((self.number(v), Ty::F));
            }
            if let Some(v) = bayleaf_graph::as_triple(value) {
                return Ok((self.vector(v), Ty::V));
            }
        }
        Ok(match pin_def.default {
            PinDefault::Float(v) => (lit(v), if pin_def.ty == Any { Ty::F } else { declared }),
            PinDefault::Vec3(v) | PinDefault::Color(v) => (vec_lit(v), Ty::V),
            PinDefault::Implicit("normal") => ("s.normal".to_owned(), Ty::V),
            PinDefault::Implicit("uv") => ("vec3<f32>(s.uv, 0.0)".to_owned(), Ty::V),
            // A world position, as the World Position node gives it.
            PinDefault::Implicit(_) => ("(s.position + globals.origin.xyz)".to_owned(), Ty::V),
            PinDefault::Bool(_) | PinDefault::Text(_) | PinDefault::Int(_) | PinDefault::None => {
                (if declared == Ty::F { "0.0f".to_owned() } else { "vec3<f32>(0.0)".to_owned() }, declared)
            }
        })
        .map(|(code, ty)| if declared == Ty::V && ty == Ty::F && pin_def.ty != Any { (format!("vec3<f32>({code})"), Ty::V) } else { (code, ty) })
    }

    /// A number set in the graph: read from the material's values while there is room, else written in.
    fn number(&mut self, v: f32) -> String {
        if self.values.len() < MAX_VALUES {
            self.values.push([v, 0.0, 0.0, 0.0]);
            format!("material_values[{}].x", self.values.len() - 1)
        } else {
            lit(v)
        }
    }

    /// A vector or colour set in the graph, as [`Self::number`].
    fn vector(&mut self, v: [f32; 3]) -> String {
        if self.values.len() < MAX_VALUES {
            self.values.push([v[0], v[1], v[2], 0.0]);
            format!("material_values[{}].xyz", self.values.len() - 1)
        } else {
            vec_lit(v)
        }
    }

    /// A Value to Color's colour with alpha, worked out once for both its outputs: from the first
    /// stop's colour, each next stop's blended in as far as the value has gone towards it. Its
    /// stops are values (a moved stop needs no new shader) while there is room for them all.
    fn ramp(&mut self, node: u32) -> Result<String, Problem> {
        let ramp = format!("n{node}_ramp");
        if !self.sampled.insert(node) {
            return Ok(ramp);
        }
        let value = self.input_as(node, "value", Ty::F)?;
        let stops = ramp_stops(self.graph, node);
        let mode = self.choice(node, "interpolation", INTERPOLATIONS);
        let v = format!("n{node}_v");
        self.lines.push(format!("let {v} = {value};"));
        // A colour each, and the positions four to a slot.
        let room = self.values.len() + stops.len() + stops.len().div_ceil(4) <= MAX_VALUES;
        let (colors, positions): (Vec<String>, Vec<String>) = if room {
            let colors = stops.iter().map(|s| self.slot(s.color)).collect();
            let mut positions = Vec::new();
            for chunk in stops.chunks(4) {
                let mut packed = [0.0; 4];
                for (p, s) in packed.iter_mut().zip(chunk) {
                    *p = s.position;
                }
                let at = self.slot(packed);
                positions.extend(["x", "y", "z", "w"].iter().take(chunk.len()).map(|c| format!("{at}.{c}")));
            }
            (colors, positions)
        } else {
            (stops.iter().map(|s| vec4_lit(s.color)).collect(), stops.iter().map(|s| lit(s.position)).collect())
        };
        let mut last = colors.first().cloned().unwrap_or_else(|| "vec4<f32>(0.0)".to_owned());
        for (i, (color, ends)) in colors.iter().skip(1).zip(positions.windows(2)).enumerate() {
            let next = format!("n{node}_r{}", i + 1);
            self.lines.push(format!("let {next} = mix({last}, {color}, bl_ramp_step({v}, {}, {}, {mode}));", ends[0], ends[1]));
            last = next;
        }
        self.lines.push(format!("let {ramp} = {last};"));
        Ok(ramp)
    }

    /// Four numbers set in the graph, as one slot of the material's values; there must be room.
    fn slot(&mut self, v: [f32; 4]) -> String {
        self.values.push(v);
        format!("material_values[{}]", self.values.len() - 1)
    }

    fn input_as(&mut self, node: u32, pin: &str, want: Ty) -> Result<String, Problem> {
        let value = self.input(node, pin)?;
        convert(value, want).map_err(|m| problem(node, &m))
    }

    /// The variable holding one output of a node, computing the node first if needed.
    /// A setting's choice as its position in the list (0 for the first, or when unset).
    fn choice(&self, node: u32, name: &str, choices: &[&str]) -> usize {
        let chosen = self.graph.value(node, name).and_then(|v| v.as_str()).unwrap_or_default();
        choices.iter().position(|c| *c == chosen).unwrap_or(0)
    }

    /// Fractal Noise, Voronoi, Waves, Gradient and Random.
    fn pattern(&mut self, node: u32, kind: &str, pin: &str) -> Result<Code, Problem> {
        Ok(match kind {
            "fractalNoise" => {
                let p = self.input_as(node, "position", Ty::V)?;
                let scale = self.input_as(node, "scale", Ty::F)?;
                let detail = self.input_as(node, "detail", Ty::F)?;
                let roughness = self.input_as(node, "roughness", Ty::F)?;
                let lacunarity = self.input_as(node, "lacunarity", Ty::F)?;
                let style = self.choice(node, "kind", &["Smooth", "Ridged", "Billowy"]);
                (format!("bl_fractal({p} * {scale}, {detail}, {roughness}, {lacunarity}, {style})"), Ty::F)
            }
            "voronoi" => {
                let cells = format!("n{node}_cells");
                if self.sampled.insert(node) {
                    let p = self.input_as(node, "position", Ty::V)?;
                    let scale = self.input_as(node, "scale", Ty::F)?;
                    let randomness = self.input_as(node, "randomness", Ty::F)?;
                    self.lines.push(format!("let {cells} = bl_voronoi({p} * {scale}, {randomness});"));
                }
                match pin {
                    "distance" => (format!("{cells}.x"), Ty::F),
                    "edge" => (format!("({cells}.y - {cells}.x)"), Ty::F),
                    _ => (format!("{cells}.z"), Ty::F),
                }
            }
            "waves" => {
                let p = self.input_as(node, "position", Ty::V)?;
                let scale = self.input_as(node, "scale", Ty::F)?;
                let distortion = self.input_as(node, "distortion", Ty::F)?;
                let rings = self.choice(node, "kind", &["Bands", "Rings"]);
                (format!("bl_waves({p} * {scale}, {distortion}, {rings})"), Ty::F)
            }
            "gradient" => {
                let uv = self.input_as(node, "uv", Ty::V)?;
                let style = self.choice(node, "kind", &["Linear", "Quadratic", "Spherical", "Radial"]);
                (format!("bl_gradient({uv}, {style})"), Ty::F)
            }
            _ => {
                let p = self.input_as(node, "position", Ty::V)?;
                let scale = self.input_as(node, "scale", Ty::F)?;
                if pin == "color" { (format!("bl_hash3(floor({p} * {scale}))"), Ty::V) } else { (format!("bl_hash(floor({p} * {scale}))"), Ty::F) }
            }
        })
    }

    fn output(&mut self, node: u32, pin: &str) -> Result<Code, Problem> {
        let graph = self.graph;
        let (n, def) = graph.node_def(catalog(), node).map_err(|e| problem(node, &e.to_string()))?;
        let pin_def = def.output(pin).ok_or_else(|| problem(node, &format!("{} has no output {pin}", def.label)))?;
        if let Some(done) = self.done.get(&(node, pin_def.name)) {
            return Ok(done.clone());
        }
        if let Some(why) = refused_in(self.part, &n.kind, def.label) {
            return Err(problem(node, &why));
        }
        let name = |p: &str| format!("n{node}_{p}");
        let (code, ty): Code = match n.kind.as_str() {
            "number" => (self.number(self.graph.value(node, "value").and_then(bayleaf_graph::as_f32).unwrap_or(1.0)), Ty::F),
            "color" => (self.vector(self.graph.value(node, "color").and_then(bayleaf_graph::as_triple).unwrap_or([1.0; 3])), Ty::V),
            "vector" => {
                let (x, y, z) = (self.input_as(node, "x", Ty::F)?, self.input_as(node, "y", Ty::F)?, self.input_as(node, "z", Ty::F)?);
                (format!("vec3<f32>({x}, {y}, {z})"), Ty::V)
            }
            "split" => {
                let v = self.input_as(node, "vector", Ty::V)?;
                (format!("({v}).{pin}"), Ty::F)
            }
            "objectColor" if pin == "alpha" => ("s.color.a".to_owned(), Ty::F),
            "objectColor" => ("s.color.rgb".to_owned(), Ty::V),
            "time" => {
                self.animated = true;
                ("s.time".to_owned(), Ty::F)
            }
            // Measured from the world's centre: the surface's positions start from the view's origin,
            // which moves with the eye, so a pattern from them would slide along with the camera.
            "position" => ("(s.position + globals.origin.xyz)".to_owned(), Ty::V),
            "localPosition" => ("s.local".to_owned(), Ty::V),
            // From the world's centre, as World Position.
            "objectPosition" => ("(s.object + globals.origin.xyz)".to_owned(), Ty::V),
            "objectRotation" => ("s.rotation".to_owned(), Ty::V),
            "objectScale" => ("s.scale".to_owned(), Ty::V),
            "uv" => {
                if self.choice(node, "set", UV_SETS) == 1 {
                    self.reads_second_uvs = true;
                    ("vec3<f32>(s.uv2, 0.0)".to_owned(), Ty::V)
                } else {
                    ("vec3<f32>(s.uv, 0.0)".to_owned(), Ty::V)
                }
            }
            "texture" => {
                let sample = format!("n{node}_sample");
                if self.sampled.insert(node) {
                    let image = graph.value(node, "image").and_then(|v| v.as_str()).unwrap_or_default().trim().to_owned();
                    if image.is_empty() {
                        return Err(problem(node, "choose a PNG image for this Image node"));
                    }
                    let mode = self.choice(node, "wrap", IMAGE_WRAPS) * IMAGE_FILTERS.len() + self.choice(node, "filter", IMAGE_FILTERS);
                    let slot = match (0..self.textures.len()).find(|&i| self.textures[i] == image && self.modes[i] == mode && self.owners[i].is_none()) {
                        Some(slot) => slot,
                        None if self.textures.len() < MAX_TEXTURES => {
                            self.textures.push(image);
                            self.modes.push(mode);
                            self.owners.push(None);
                            self.textures.len() - 1
                        }
                        None => {
                            return Err(problem(
                                node,
                                &format!("a material may use at most {MAX_TEXTURES} images (an image read with two Wrap or Filter settings counts twice)"),
                            ));
                        }
                    };
                    let uv = self.input_as(node, "uv", Ty::V)?;
                    let sampler = if mode == 0 { "material_sampler".to_owned() } else { format!("bl_sampler_{mode}") };
                    self.lines.push(format!("let {sample} = textureSample(t{slot}, {sampler}, ({uv}).xy);"));
                }
                if pin == "alpha" { (format!("{sample}.a"), Ty::F) } else { (format!("{sample}.rgb"), Ty::V) }
            }
            "property" => self.property(node, pin)?,
            "normal" => ("s.normal".to_owned(), Ty::V),
            "normalMap" => {
                let color = self.input_as(node, "color", Ty::V)?;
                let strength = self.input_as(node, "strength", Ty::F)?;
                let raw = name("raw");
                self.lines.push(format!("let {raw} = ({color}) * 2.0 - vec3<f32>(1.0);"));
                let mapped = format!("normalize(vec3<f32>({raw}.xy * max({strength}, 0.0), max({raw}.z, 1e-3)))");
                let frame = self.frame(node, "color");
                if self.mixed_frames && frame != Frame::First {
                    (format!("bl_normal_to_first(s, {}, {mapped})", self.frame_uv(&frame)), Ty::V)
                } else {
                    (mapped, Ty::V)
                }
            }
            "fresnel" => {
                let power = self.input_as(node, "power", Ty::F)?;
                (format!("pow(1.0 - clamp(dot(s.normal, s.view), 0.0, 1.0), max({power}, 0.0))"), Ty::F)
            }
            "add" | "subtract" | "multiply" | "divide" => {
                let op = match n.kind.as_str() {
                    "add" => "+",
                    "subtract" => "-",
                    "multiply" => "*",
                    _ => "/",
                };
                let (a, b) = self.pair(node, "a", "b")?;
                (format!("({} {op} {})", a.0, b.0), a.1)
            }
            "blend" => {
                let (a, b) = self.pair(node, "a", "b")?;
                let factor = self.input_as(node, "factor", Ty::F)?;
                (format!("mix({}, {}, {factor})", a.0, b.0), a.1)
            }
            "inverseLerp" => {
                let (v, ty) = self.input(node, "value")?;
                let (a, b) = (self.input_as(node, "a", Ty::F)?, self.input_as(node, "b", Ty::F)?);
                // Equal ends give 0 instead of dividing by zero.
                let span = format!("select({b} - {a}, 1.0, {b} == {a})");
                let zero = widen("0.0", ty);
                (format!("select(({v} - {}) / {span}, {zero}, {b} == {a})", widen(&a, ty)), ty)
            }
            "power" => {
                let (base, ty) = self.input(node, "base")?;
                let exponent = self.input_as(node, "exponent", Ty::F)?;
                let exponent = if ty == Ty::V { format!("vec3<f32>({exponent})") } else { exponent };
                (format!("pow(max({base}, {}), {exponent})", if ty == Ty::V { "vec3<f32>(0.0)" } else { "0.0" }), ty)
            }
            "squareRoot" => {
                let (v, ty) = self.input(node, "value")?;
                (format!("sqrt(max({v}, {}))", if ty == Ty::V { "vec3<f32>(0.0)" } else { "0.0" }), ty)
            }
            "vectorLength" => {
                let v = self.input_as(node, "vector", Ty::V)?;
                (format!("length({v})"), Ty::F)
            }
            "oneMinus" => {
                let (v, ty) = self.input(node, "value")?;
                (format!("(1.0 - {v})"), ty)
            }
            "clamp" => {
                let (v, ty) = self.input(node, "value")?;
                (
                    format!(
                        "clamp({v}, {z}, {o})",
                        z = if ty == Ty::V { "vec3<f32>(0.0)" } else { "0.0" },
                        o = if ty == Ty::V { "vec3<f32>(1.0)" } else { "1.0" }
                    ),
                    ty,
                )
            }
            "sine" => {
                let (v, ty) = self.input(node, "value")?;
                (format!("sin({v})"), ty)
            }
            "fractalNoise" | "voronoi" | "waves" | "gradient" | "random" => self.pattern(node, &n.kind, pin)?,
            "valueToColor" => {
                let ramp = self.ramp(node)?;
                if pin == "alpha" { (format!("{ramp}.a"), Ty::F) } else { (format!("{ramp}.rgb"), Ty::V) }
            }
            "checker" => {
                let p = self.input_as(node, "position", Ty::V)?;
                let scale = self.input_as(node, "scale", Ty::F)?;
                (format!("bl_checker({p} * {scale})"), Ty::F)
            }
            "noise" => {
                let p = self.input_as(node, "position", Ty::V)?;
                let scale = self.input_as(node, "scale", Ty::F)?;
                (format!("bl_noise({p} * {scale})"), Ty::F)
            }
            "mainLight" => {
                self.uses_lights = true;
                match pin {
                    "direction" => ("s.light_dir".to_owned(), Ty::V),
                    "color" => ("s.light_color".to_owned(), Ty::V),
                    _ => ("s.light_shadow".to_owned(), Ty::F),
                }
            }
            "otherLights" => {
                self.uses_lights = true;
                ("s.other_light".to_owned(), Ty::V)
            }
            "allLights" | "eachLightSum" => {
                self.uses_lights = true;
                let field = if n.kind == "allLights" { "s.all_light" } else { "s.each_light" };
                if n.kind == "eachLightSum" {
                    self.reads_each_light = true;
                }
                if pin == "strength" { (format!("dot({field}, vec3<f32>(0.2126, 0.7152, 0.0722))"), Ty::F) } else { (field.to_owned(), Ty::V) }
            }
            "ambientLight" => {
                self.uses_lights = true;
                self.reads_ambient |= self.part == Part::Surface;
                if pin == "strength" { ("dot(s.ambient, vec3<f32>(0.2126, 0.7152, 0.0722))".to_owned(), Ty::F) } else { ("s.ambient".to_owned(), Ty::V) }
            }
            "litSurface" => {
                self.lit_surface = true;
                let lit = name("lit");
                // Its lighting is worked out once, whichever of its outputs are read.
                if self.sampled.insert(node) {
                    let base = self.input_as(node, "baseColor", Ty::V)?;
                    let metallic = self.input_as(node, "metallic", Ty::F)?;
                    let roughness = self.input_as(node, "roughness", Ty::F)?;
                    let occlusion = self.input_as(node, "occlusion", Ty::F)?;
                    self.lines.push(format!("let {lit} = bl_lit_surface(s, {base}, {metallic}, {roughness}, {occlusion});"));
                }
                match pin {
                    "color" => {
                        let emissive = self.input_as(node, "emissive", Ty::V)?;
                        (format!("({lit}.color + max({emissive}, vec3<f32>(0.0)))"), Ty::V)
                    }
                    "diffuse" => (format!("{lit}.diffuse"), Ty::V),
                    "specular" => (format!("{lit}.specular"), Ty::V),
                    _ => (format!("dot({lit}.light, vec3<f32>(0.2126, 0.7152, 0.0722))"), Ty::F),
                }
            }
            "thisLight" => match pin {
                "nDotL" => ("light.n_dot_l".to_owned(), Ty::F),
                "falloff" => ("light.falloff".to_owned(), Ty::F),
                "shadow" => ("light.shadow".to_owned(), Ty::F),
                "color" => ("light.color".to_owned(), Ty::V),
                "direction" => ("light.direction".to_owned(), Ty::V),
                _ => ("light.main".to_owned(), Ty::F),
            },
            "viewDirection" => ("s.view".to_owned(), Ty::V),
            "screenPosition" => ("vec3<f32>(s.screen, 0.0)".to_owned(), Ty::V),
            "dot" => {
                let (a, b) = (self.input_as(node, "a", Ty::V)?, self.input_as(node, "b", Ty::V)?);
                (format!("dot({a}, {b})"), Ty::F)
            }
            "normalize" => {
                let v = self.input_as(node, "vector", Ty::V)?;
                (format!("normalize({v} + vec3<f32>(0.0, 1e-9, 0.0))"), Ty::V)
            }
            "step" => {
                let (v, ty) = self.input(node, "value")?;
                let edge = self.input_as(node, "edge", Ty::F)?;
                (format!("step({}, {v})", widen(&edge, ty)), ty)
            }
            "smoothstep" => {
                let (v, ty) = self.input(node, "value")?;
                let (low, high) = (self.input_as(node, "low", Ty::F)?, self.input_as(node, "high", Ty::F)?);
                (format!("smoothstep({}, {}, {v})", widen(&low, ty), widen(&high, ty)), ty)
            }
            "posterize" => {
                let (v, ty) = self.input(node, "value")?;
                let steps = self.input_as(node, "steps", Ty::F)?;
                let bands = format!("max(floor({steps}), 2.0)");
                let (zero, one) = (widen("0.0", ty), widen("1.0", ty));
                (format!("clamp(floor({v} * {bands}) / ({bands} - 1.0), {zero}, {one})"), ty)
            }
            "remap" => {
                let (v, ty) = self.input(node, "value")?;
                let [from_low, from_high, to_low, to_high] = [
                    self.input_as(node, "fromLow", Ty::F)?,
                    self.input_as(node, "fromHigh", Ty::F)?,
                    self.input_as(node, "toLow", Ty::F)?,
                    self.input_as(node, "toHigh", Ty::F)?,
                ];
                // A zero-wide range divides by a tiny number instead of zero.
                let span = format!("select({from_high} - {from_low}, 1e-6, abs({from_high} - {from_low}) < 1e-6)");
                (format!("({to_low} + ({v} - {from_low}) / {span} * ({to_high} - {to_low}))"), ty)
            }
            other => match registered::value(self, node, other, pin) {
                Some(code) => code?,
                None => return Err(problem(node, &format!("{other} nodes do not belong in a material"))),
            },
        };
        let variable = name(pin_def.name);
        self.lines.push(format!("let {variable} = {code};"));
        self.done.insert((node, pin_def.name), (variable.clone(), ty));
        Ok((variable, ty))
    }

    /// A Property node's output: its number, vector or colour from its slot of the values (one
    /// slot for the property, whichever nodes read it), or its image read like an Image node's
    /// from texture slots of its own, whose image each object may choose.
    fn property(&mut self, node: u32, pin: &str) -> Result<Code, Problem> {
        let graph = self.graph;
        let name = graph.value(node, "name").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
        if name.is_empty() {
            return Err(problem(node, "choose the property this node reads, or declare one in the material's Properties"));
        }
        let Some(index) = self.properties.iter().position(|p| p.name == name) else {
            return Err(problem(node, &format!("the material declares no property {name}: add it under Properties")));
        };
        let ty = self.properties[index].ty;
        let held = graph.nodes.iter().find(|n| n.id == node).map_or(VariableType::Number, property_item);
        if held != ty {
            return Err(problem(node, &format!("{name} is a {} property, but this node reads a {}: choose it again", ty.label(), held.label())));
        }
        if ty != VariableType::Image {
            let slot = match self.properties[index].slot {
                Some(slot) => slot,
                None if self.values.len() < MAX_VALUES => {
                    let default = self.properties[index].default.clone();
                    let packed = self.properties[index].packed(&default).unwrap_or_default();
                    self.values.push(packed);
                    self.properties[index].slot = Some(self.values.len() - 1);
                    self.values.len() - 1
                }
                None => {
                    return Err(problem(node, &format!("a material holds at most {MAX_VALUES} numbers and colours: use fewer, or fewer properties")));
                }
            };
            return Ok(if ty == VariableType::Number {
                (format!("material_values[{slot}].x"), Ty::F)
            } else {
                (format!("material_values[{slot}].xyz"), Ty::V)
            });
        }
        if let Some(why) = refused_in(self.part, "propertyImage", "") {
            return Err(problem(node, &why));
        }
        let sample = format!("n{node}_sample");
        if self.sampled.insert(node) {
            let mode = self.choice(node, "wrap", IMAGE_WRAPS) * IMAGE_FILTERS.len() + self.choice(node, "filter", IMAGE_FILTERS);
            let owner = Some(name.clone());
            let slot = match (0..self.textures.len()).find(|&i| self.owners[i] == owner && self.modes[i] == mode) {
                Some(slot) => slot,
                None if self.textures.len() < MAX_TEXTURES => {
                    let default = self.properties[index].default.as_str().unwrap_or_default().trim().to_owned();
                    self.textures.push(default);
                    self.modes.push(mode);
                    self.owners.push(owner);
                    self.properties[index].textures.push(self.textures.len() - 1);
                    self.textures.len() - 1
                }
                None => {
                    return Err(problem(
                        node,
                        &format!(
                            "a material may use at most {MAX_TEXTURES} images, image properties included (one read with two Wrap or Filter settings counts twice)"
                        ),
                    ));
                }
            };
            // A model's map, its coordinates left as they are, reads the set the model gives it,
            // moved by the model's texture transform (bl_model_uv); the drawing says which.
            let uv = if self.properties[index].from_model.is_some() && self.own_coordinates(node) {
                format!("vec3<f32>(bl_model_uv(s, {slot}u), 0.0)")
            } else {
                self.input_as(node, "uv", Ty::V)?
            };
            let sampler = if mode == 0 { "material_sampler".to_owned() } else { format!("bl_sampler_{mode}") };
            self.lines.push(format!("let {sample} = textureSample(t{slot}, {sampler}, ({uv}).xy);"));
        }
        Ok(if pin == "alpha" { (format!("{sample}.a"), Ty::F) } else { (format!("{sample}.rgb"), Ty::V) })
    }

    /// Two inputs brought to the same type: a number next to a vector becomes a vector.
    fn pair(&mut self, node: u32, a: &str, b: &str) -> Result<(Code, Code), Problem> {
        let a = self.input(node, a)?;
        let b = self.input(node, b)?;
        if a.1 == b.1 {
            return Ok((a, b));
        }
        let widen = |(code, ty): Code| if ty == Ty::F { (format!("vec3<f32>({code})"), Ty::V) } else { (code, ty) };
        Ok((widen(a), widen(b)))
    }
}

/// A light-mapped copy of a mesh and the baked light it was made from.
type LightMappedEntry = (Arc<bayleaf_scene::baked::BakedLight>, Arc<bayleaf_assets::MeshData>);

/// A material, and the copy of it with one object's values (kept beside it so its address stays
/// the cache's key).
type WithValues = (Arc<CompiledMaterial>, Arc<CompiledMaterial>);

/// Material files, compiled once and again when the file changes.
#[derive(Default)]
pub struct MaterialLibrary {
    entries: HashMap<PathBuf, Entry>,
    /// Graphs being edited, used instead of their files so changes show before they are saved:
    /// by file, the graph and what it compiled to (an unchanged graph is not compiled again).
    live: HashMap<PathBuf, (Graph, Result<Arc<CompiledMaterial>, String>)>,
    /// Lighting files, read once and again when the file changes.
    lightings: HashMap<PathBuf, LightingEntry>,
    /// Post-processing files, read once and again when the file changes.
    posts: HashMap<PathBuf, PostEntry>,
    /// Tile sets, read once and again when the file changes.
    tile_sets: HashMap<PathBuf, TileSetEntry>,
    /// Baked light files, read once and again when the file changes.
    baked: HashMap<PathBuf, BakedEntry>,
    /// Meshes with their places in a light map, by mesh, its version and object: each with the
    /// baked light it was made from.
    light_mapped: HashMap<(u64, u64, bayleaf_core::StableId), LightMappedEntry>,
    /// Shapes draw without light maps (for a bake, which lays out the shapes' own meshes).
    no_light_maps: bool,
    /// Materials with one object's own values, by the material they were made from (its address
    /// and values) and their values' key: each with that material, kept while it lasts.
    with_values: HashMap<(usize, u64, u64), WithValues>,
}

/// A baked light file as last read: when it changed, and what it held or why it did not read.
type BakedEntry = (Option<SystemTime>, Result<Arc<bayleaf_scene::baked::BakedLight>, String>);

/// A tile set file as last read: when it changed, and what it held or why it did not read.
type TileSetEntry = (Option<SystemTime>, Result<Arc<bayleaf_scene::tiles::TileSet>, String>);

/// A post-processing file as last read: when it changed, and what it held or why it did not read.
type PostEntry = (Option<SystemTime>, Result<Arc<bayleaf_scene::post::PostProcessing>, String>);

/// A lighting file as last read: when it changed, and what it held or why it did not read.
type LightingEntry = (Option<SystemTime>, Result<Arc<bayleaf_scene::lighting::Lighting>, String>);

struct Entry {
    modified: Option<SystemTime>,
    result: Result<Arc<CompiledMaterial>, String>,
    /// For a variant: its base's file and the base as it was when the variant was made from it
    /// (made again when that changes).
    base: Option<(PathBuf, Arc<CompiledMaterial>)>,
}

impl MaterialLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shapes in frames made with this library draw without light maps, with their own meshes.
    pub fn set_no_light_maps(&mut self) {
        self.no_light_maps = true;
    }

    /// A lighting file (`.blight`), read again when it changes on disk.
    pub fn lighting(&mut self, path: &Path) -> Result<Arc<bayleaf_scene::lighting::Lighting>, String> {
        let key = normalize(path);
        let modified = bayleaf_core::files::modified(&key);
        if let Some((seen, result)) = self.lightings.get(&key)
            && *seen == modified
            && modified.is_some()
        {
            return result.clone();
        }
        let result = bayleaf_scene::lighting::Lighting::load(&key).map(Arc::new).map_err(|e| e.to_string());
        self.lightings.insert(key, (modified, result.clone()));
        result
    }

    /// A baked light file (`.bbake`), read again when it changes on disk.
    /// `mesh` of `object` with its place in `area`'s light map (its shape `index` there) as its
    /// second texture coordinates, made once for each bake.
    pub fn light_mapped(
        &mut self,
        mesh: &Arc<bayleaf_assets::MeshData>,
        object: bayleaf_core::StableId,
        area: &Arc<bayleaf_scene::baked::BakedLight>,
        index: usize,
    ) -> Option<Arc<bayleaf_assets::MeshData>> {
        if self.no_light_maps {
            return None;
        }
        let key = (mesh.id, mesh.version, object);
        if let Some((from, made)) = self.light_mapped.get(&key)
            && Arc::ptr_eq(from, area)
        {
            return Some(made.clone());
        }
        // Copies no longer drawn are let go now and then, not kept for good.
        if self.light_mapped.len() >= 4096 {
            self.light_mapped.clear();
        }
        let shape = area.light_map.as_ref()?.objects.get(index)?;
        let made = Arc::new(crate::light_map::copy_for(mesh, object, shape)?);
        self.light_mapped.insert(key, (area.clone(), made.clone()));
        Some(made)
    }

    pub fn baked_light(&mut self, path: &Path) -> Result<Arc<bayleaf_scene::baked::BakedLight>, String> {
        let key = normalize(path);
        let modified = bayleaf_core::files::modified(&key);
        if let Some((seen, result)) = self.baked.get(&key)
            && *seen == modified
            && modified.is_some()
        {
            return result.clone();
        }
        let result = bayleaf_scene::baked::BakedLight::load(&key).map(Arc::new).map_err(|e| e.to_string());
        self.baked.insert(key, (modified, result.clone()));
        result
    }

    /// A post-processing file (`.bpost`), read again when it changes on disk.
    pub fn post(&mut self, path: &Path) -> Result<Arc<bayleaf_scene::post::PostProcessing>, String> {
        let key = normalize(path);
        let modified = bayleaf_core::files::modified(&key);
        if let Some((seen, result)) = self.posts.get(&key)
            && *seen == modified
            && modified.is_some()
        {
            return result.clone();
        }
        let result = bayleaf_scene::post::PostProcessing::load(&key).map(Arc::new).map_err(|e| e.to_string());
        self.posts.insert(key, (modified, result.clone()));
        result
    }

    /// A tile set (`.btileset`), read again when it changes on disk.
    pub fn tile_set(&mut self, path: &Path) -> Result<Arc<bayleaf_scene::tiles::TileSet>, String> {
        let key = normalize(path);
        let modified = bayleaf_core::files::modified(&key);
        if let Some((seen, result)) = self.tile_sets.get(&key)
            && *seen == modified
            && modified.is_some()
        {
            return result.clone();
        }
        let result = bayleaf_scene::tiles::TileSet::load(&key).map(Arc::new).map_err(|e| e.to_string());
        self.tile_sets.insert(key, (modified, result.clone()));
        result
    }

    /// `material` reading `values` (one object's own), made once while they stay the same.
    pub fn with_values(&mut self, material: &Arc<CompiledMaterial>, values: Vec<[f32; 4]>) -> Arc<CompiledMaterial> {
        let key = (Arc::as_ptr(material) as usize, material.values_key, values_key(&values));
        if let Some((from, made)) = self.with_values.get(&key)
            && Arc::ptr_eq(from, material)
        {
            return made.clone();
        }
        // Values no longer drawn (a value dragged through many) are let go now and then.
        if self.with_values.len() >= 4096 {
            self.with_values.clear();
        }
        let made = Arc::new(material.with_slot_values(values));
        self.with_values.insert(key, (material.clone(), made.clone()));
        made
    }

    /// Uses `graph` for `path` instead of the file, or stops with `None`.
    pub fn set_live(&mut self, live: Option<(&Path, &Graph)>) {
        self.set_lives(live.into_iter().collect());
    }

    /// Uses each graph for its file instead of the file; files not named here are read again.
    pub fn set_lives(&mut self, lives: Vec<(&Path, &Graph)>) {
        let keys: Vec<PathBuf> = lives.iter().map(|(p, _)| normalize(p)).collect();
        self.live.retain(|k, _| keys.contains(k));
        for (key, (_, graph)) in keys.into_iter().zip(lives) {
            if self.live.get(&key).is_some_and(|(seen, _)| seen == graph) {
                continue;
            }
            let compiled = compile(graph).map(Arc::new).map_err(|p| summary(&p));
            self.live.insert(key, (graph.clone(), compiled));
        }
    }

    /// The compiled material at `path`, reading and compiling the file if it is new or changed. A
    /// variant's base is found from the variant's folder; [`MaterialLibrary::get_in`] names the
    /// project folder its base is relative to.
    pub fn get(&mut self, path: &Path) -> Result<Arc<CompiledMaterial>, String> {
        let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        self.get_in(path, &root)
    }

    /// The compiled material at `path`, as [`MaterialLibrary::get`]; a material variant is its base
    /// (found relative to `root`, the project folder) with the variant's values set.
    pub fn get_in(&mut self, path: &Path, root: &Path) -> Result<Arc<CompiledMaterial>, String> {
        self.resolve(path, root, 0)
    }

    fn resolve(&mut self, path: &Path, root: &Path, depth: usize) -> Result<Arc<CompiledMaterial>, String> {
        let key = normalize(path);
        if let Some((_, result)) = self.live.get(&key) {
            return result.clone();
        }
        let modified = bayleaf_core::files::modified(path);
        let cached = self.entries.get(&key).filter(|entry| entry.modified == modified && modified.is_some());
        if let Some(entry) = cached {
            let Some((base_path, was)) = entry.base.clone() else { return entry.result.clone() };
            let kept = entry.result.clone();
            // A variant stays as made while its base does.
            if depth < variant::MAX_DEPTH && self.resolve(&base_path, root, depth + 1).is_ok_and(|now| Arc::ptr_eq(&now, &was)) {
                return kept;
            }
        }
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()));
        let (result, base) = match text {
            Ok(text) if variant::MaterialVariant::is_variant(&text) => match self.variant_base(path, root, depth) {
                Ok((made, base)) => (Ok(Arc::new(made)), Some(base)),
                Err(e) => (Err(e), None),
            },
            Ok(text) => (
                Graph::from_json(&text, catalog())
                    .map_err(|e| format!("{}: {e}", path.display()))
                    .and_then(|graph| compile(&graph).map(Arc::new).map_err(|p| format!("{}: {}", path.display(), summary(&p)))),
                None,
            ),
            Err(e) => (Err(e), None),
        };
        self.entries.insert(key, Entry { modified, result: result.clone(), base });
        result
    }

    /// The variant at `path` made from its base: the base's compiled material with the variant's
    /// values set, and the base as it is now.
    fn variant_base(&mut self, path: &Path, root: &Path, depth: usize) -> Result<(CompiledMaterial, (PathBuf, Arc<CompiledMaterial>)), String> {
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let read = variant::MaterialVariant::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if depth >= variant::MAX_DEPTH {
            return Err(format!("{} is made from itself, or variants are made one from another more than {} deep", path.display(), variant::MAX_DEPTH));
        }
        let base_path = root.join(&read.base);
        let base = self.resolve(&base_path, root, depth + 1).map_err(|e| format!("{}: its base {}: {e}", path.display(), read.base))?;
        let mut made = (*base).clone();
        made.set_values(&read.values);
        Ok((made, (base_path, base)))
    }
}

/// One spelling per file, so a live graph matches the path a mesh uses for it.
fn normalize(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.components().collect())
}

/// A number as the type `ty` wants: itself, or three of it.
fn widen(code: &str, ty: Ty) -> String {
    if ty == Ty::V { format!("vec3<f32>({code})") } else { code.to_owned() }
}

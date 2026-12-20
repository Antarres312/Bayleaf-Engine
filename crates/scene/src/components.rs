//! Built-in scene components.
//!
//! Axis convention: right-handed, +Y up. Cameras and lights look along their local −Z axis.

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use bayleaf_core::math::{DMat4, DQuat, DVec3, EulerRot};
use bayleaf_ecs::Component;

/// A component type the scene can store, show in the inspector and write to scene files.
pub trait SceneComponent: Component + Serialize + DeserializeOwned + Default {
    /// Key in scene files and command params.
    const NAME: &'static str;
    /// English label, used as the translation key.
    const LABEL: &'static str;
    /// False for components every object always has.
    const REMOVABLE: bool;
    /// False for components the inspector shows in its own way and the generic Add Component
    /// list leaves out.
    const LISTED: bool = true;
    /// Where Add Component lists it: folders, then its name (`Light/Point Light`); empty for
    /// the top level.
    const MENU: &'static str = "";

    /// Checks a value that came from a file or a command.
    fn validate(&self) -> Result<(), String> {
        Ok(())
    }

    /// Allowed values of a text field, for fields that take one of a fixed set.
    fn options(_field: &str) -> &'static [&'static str] {
        &[]
    }
}

/// Display name of an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Name(pub String);

impl Default for Name {
    fn default() -> Self {
        Self("Object".to_owned())
    }
}

impl SceneComponent for Name {
    const NAME: &'static str = "name";
    const LABEL: &'static str = "Name";
    const REMOVABLE: bool = false;
}

/// Position, rotation (Euler angles in degrees, applied X then Y then Z) and scale relative to the parent.
/// The position is double precision, so objects far from the origin keep millimetre accuracy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub position: [f64; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self { position: [0.0; 3], rotation: [0.0; 3], scale: [1.0; 3] }
    }
}

impl Transform {
    /// Local-to-parent matrix, in double precision.
    pub fn matrix(&self) -> DMat4 {
        let [rx, ry, rz] = self.rotation.map(|d| f64::from(d).to_radians());
        DMat4::from_scale_rotation_translation(DVec3::from(self.scale.map(f64::from)), DQuat::from_euler(EulerRot::XYZ, rx, ry, rz), DVec3::from(self.position))
    }

    /// True when every value is a finite number.
    pub fn is_finite(&self) -> bool {
        self.position.iter().all(|v| v.is_finite()) && self.rotation.iter().chain(&self.scale).all(|v| v.is_finite())
    }

    /// The transform a local-to-parent matrix stands for. Values come out as the matrix holds them,
    /// with -0 made 0.
    pub fn from_matrix(matrix: DMat4) -> Self {
        let (scale, rotation, position) = matrix.to_scale_rotation_translation();
        let (rx, ry, rz) = rotation.to_euler(EulerRot::XYZ);
        let zero = |v: f64| if v == 0.0 { 0.0 } else { v };
        Self {
            position: position.to_array().map(zero),
            rotation: [rx, ry, rz].map(|a| zero(a.to_degrees()) as f32),
            scale: scale.to_array().map(|s| zero(s) as f32),
        }
    }
}

impl SceneComponent for Transform {
    const NAME: &'static str = "transform";
    const LABEL: &'static str = "Transform";
    const REMOVABLE: bool = false;

    fn validate(&self) -> Result<(), String> {
        if !self.position.iter().all(|v| v.is_finite()) {
            return Err("transform values must be finite numbers".to_owned());
        }
        finite("transform", self.rotation.iter().chain(&self.scale))
    }
}

/// Free-form labels for finding and grouping objects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tags(pub Vec<String>);

impl SceneComponent for Tags {
    const NAME: &'static str = "tags";
    const LABEL: &'static str = "Tags";
    const REMOVABLE: bool = true;
}

/// How many layers a project has.
pub const LAYERS: u8 = 32;

/// The layers every project has, by number: what objects are on by default, the player's, and
/// triggers'.
pub const BUILT_IN_LAYERS: [&str; 3] = ["Default", "Player", "Triggers"];

/// The layer an object is on, 0 to 31: physics meets only the layers the project says it meets,
/// and queries look on the layers they are given. An object without one is on layer 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Layer(pub u8);

impl Layer {
    /// The layer of the object `id`: 0 without a Layer.
    pub fn of(scene: &crate::Scene, id: bayleaf_core::StableId) -> u8 {
        scene.get::<Layer>(id).map_or(0, |l| l.0)
    }
}

impl SceneComponent for Layer {
    const NAME: &'static str = "layer";
    const LABEL: &'static str = "Layer";
    const REMOVABLE: bool = true;
    /// The Inspector shows it under the name.
    const LISTED: bool = false;

    fn validate(&self) -> Result<(), String> {
        if self.0 < LAYERS { Ok(()) } else { Err(format!("a layer is 0 to {}", LAYERS - 1)) }
    }
}

/// Whether an object is switched on. An object switched off, and everything under it, is left out
/// of the game: it is not drawn or heard, has no physics body, is not found by rays and areas, and
/// its scripts and behaviour tree do not run. An object without the component is on: switching an
/// object on takes the component away ([`crate::Scene::set_active`]), so files keep it only on
/// objects switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Active(pub bool);

impl Default for Active {
    fn default() -> Self {
        Self(true)
    }
}

impl SceneComponent for Active {
    const NAME: &'static str = "active";
    const LABEL: &'static str = "Active";
    const REMOVABLE: bool = true;
    /// The Inspector shows it as the switch before the name.
    const LISTED: bool = false;
}

/// The basic shapes, all one unit across and centred on the origin. A project holds each as a
/// model file in its `shapes` folder ([`Shape::model`]), which a Mesh names like any other model;
/// the engine also makes each in code, for where that file is not there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    #[default]
    Cube,
    Sphere,
    /// Flat square in the XZ plane, facing +Y.
    Plane,
    /// Flat square in the XY plane, facing +Z.
    Quad,
}

/// The folder of a project the shapes' model files are in.
pub const SHAPES_FOLDER: &str = "shapes";

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::Cube, Shape::Sphere, Shape::Plane, Shape::Quad];
    pub(crate) const NAMES: &'static [&'static str] = &["cube", "sphere", "plane", "quad"];

    /// Its name as its file is called: `Cube`, `Sphere`, `Plane` or `Quad`.
    pub fn label(self) -> &'static str {
        match self {
            Shape::Cube => "Cube",
            Shape::Sphere => "Sphere",
            Shape::Plane => "Plane",
            Shape::Quad => "Quad",
        }
    }

    /// Its model file in a project, as a Mesh names it: `shapes/Cube.glb`.
    pub fn model(self) -> String {
        format!("{SHAPES_FOLDER}/{}.glb", self.label())
    }

    /// The shape whose file a model path names (`shapes/Cube.glb`; letter case and `\` for `/`
    /// aside), else `None`.
    pub fn of_model(path: &str) -> Option<Shape> {
        let path = path.replace('\\', "/");
        let path = path.strip_prefix("./").unwrap_or(&path);
        Shape::ALL.into_iter().find(|shape| path.eq_ignore_ascii_case(&shape.model()))
    }

    /// The shape a name as scene files wrote it (`cube`, `sphere`, `plane`, `quad`) gives.
    pub fn named(name: &str) -> Option<Shape> {
        Shape::NAMES.iter().position(|n| *n == name).and_then(|i| Shape::ALL.get(i).copied())
    }
}

/// How light falls across a mesh's triangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shading {
    /// As the model was made: its own normals.
    #[default]
    AsMade,
    /// Rounded: where triangles meet at a corner, they share one normal, so light passes smoothly
    /// from one to the next.
    Smooth,
    /// Faceted: each triangle is lit as one flat face.
    Flat,
}

impl Shading {
    const NAMES: &'static [&'static str] = &["asMade", "smooth", "flat"];
}

/// A lit model with a simple physically based material.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    /// Linear RGBA, each 0 to 1. Alpha below 1 draws the mesh as transparent.
    pub color: [f32; 4],
    /// 0 for dielectrics such as plastic or wood, 1 for bare metal.
    pub metallic: f32,
    /// 0 for a mirror finish, 1 for fully rough.
    pub roughness: f32,
    /// Material graph file (`.bmaterial`), relative to the project folder (or the scene's folder outside a project). Empty: colour, metallic
    /// and roughness above. With a material, its Object Color node reads `color`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// The model it draws: glTF 2.0 (`.glb`, or `.gltf` with its buffers beside it), OBJ or FBX,
    /// relative to the project folder. The basic shapes are models too, in the project's `shapes`
    /// folder ([`Shape::model`]); where that file is not there, the engine's own copy of the shape
    /// stands in. Empty, or a model that cannot be read, draws a cube.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// With `model`: the one node of it this mesh draws, by its name in the file (a model placed as
    /// objects, one per node); empty draws the whole model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node: String,
    /// Smooth or flat light across the triangles, or the model's own normals.
    #[serde(default)]
    pub shading: Shading,
    /// With `model`: weights of its morph targets by name, which hold them there over what its
    /// animations and the file give (0 leaves a morph's vertices as made, 1 moves them all the way).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub morphs: std::collections::BTreeMap<String, f32>,
    /// Never moves: drawn merged with the other still shapes near it that look the same, in one
    /// call. Moving it still works, but makes their merged mesh again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// With `material`: this object's own values of the material's properties, by name, over the
    /// material's defaults (a number, three numbers for a vector or colour, or an image's path, `""`
    /// for none). A name the material does not declare, or a value of another type, is kept and
    /// left out when drawing.
    #[serde(default, rename = "materialValues", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub material_values: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Most material property values one Mesh (or one material variant) holds.
pub const MAX_MATERIAL_VALUES: usize = 256;

/// Checks values set for a material's properties, by name (a Mesh's `materialValues`, a material
/// variant's `values`): at most [`MAX_MATERIAL_VALUES`], each name 1 to 64 letters, digits or `_`,
/// each value a finite number, three finite numbers, or an image's path (`.png`, `.jpg`, `.jpeg`,
/// at most 512 bytes; `""` for none).
pub fn check_material_values(field: &str, values: &std::collections::BTreeMap<String, serde_json::Value>) -> Result<(), String> {
    if values.len() > MAX_MATERIAL_VALUES {
        return Err(format!("{field} holds at most {MAX_MATERIAL_VALUES} values"));
    }
    let number = |v: &serde_json::Value| v.as_f64().is_some_and(|f| f.is_finite() && f.abs() < f64::from(f32::MAX));
    for (name, value) in values {
        if name.is_empty() || name.chars().count() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("{field}: {name:?} is not a property name (1 to 64 letters, digits or _)"));
        }
        let fits = match value {
            serde_json::Value::Number(_) => number(value),
            serde_json::Value::Array(parts) => parts.len() == 3 && parts.iter().all(number),
            serde_json::Value::String(path) => file_field(name, path, &["png", "jpg", "jpeg"]).is_ok(),
            _ => false,
        };
        if !fits {
            return Err(format!("{field}: {name} must be a number, three numbers, or the path of a .png or .jpg image (\"\" for none)"));
        }
    }
    Ok(())
}

impl Mesh {
    /// The basic shape the engine draws itself where the model cannot be read (a shape's file the
    /// project lacks, for one): the shape whose file the model is, else a cube.
    pub fn stand_in(&self) -> Shape {
        Shape::of_model(&self.model).unwrap_or_default()
    }
}

/// Most morph weights a Mesh holds.
pub const MAX_MORPH_WEIGHTS: usize = 256;

impl Default for Mesh {
    fn default() -> Self {
        Self {
            color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            material: String::new(),
            model: Shape::Cube.model(),
            node: String::new(),
            shading: Shading::AsMade,
            morphs: std::collections::BTreeMap::new(),
            still: false,
            material_values: std::collections::BTreeMap::new(),
        }
    }
}

impl SceneComponent for Mesh {
    const NAME: &'static str = "mesh";
    const LABEL: &'static str = "Mesh";
    const MENU: &'static str = "Rendering/Mesh";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        unit_range("metallic", &[self.metallic])?;
        unit_range("roughness", &[self.roughness])?;
        file_field("material", &self.material, &["bmaterial"])?;
        file_field("model", &self.model, MODEL_FILES)?;
        if self.node.chars().count() > MAX_NODE_NAME {
            return Err(format!("node is a name of at most {MAX_NODE_NAME} characters"));
        }
        if self.morphs.len() > MAX_MORPH_WEIGHTS
            || self.morphs.iter().any(|(name, w)| name.is_empty() || name.chars().count() > MAX_NODE_NAME || !w.is_finite() || w.abs() > 100.0)
        {
            return Err(format!("morphs are at most {MAX_MORPH_WEIGHTS} names of at most {MAX_NODE_NAME} characters, each with a weight from -100 to 100"));
        }
        check_material_values("materialValues", &self.material_values)?;
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "shading" => Shading::NAMES,
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    #[default]
    Perspective,
    Orthographic,
}

/// A viewpoint the scene can be rendered from. It looks along its local −Z axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub projection: Projection,
    /// Vertical field of view in degrees, for perspective cameras.
    pub fov: f32,
    /// Half the visible height in scene units, for orthographic cameras.
    pub size: f32,
    pub near: f32,
    pub far: f32,
    /// A post-processing asset (`.bpost`) for what this camera shows; empty for the scene's.
    #[serde(default, rename = "postProcessing", skip_serializing_if = "String::is_empty")]
    pub post_processing: String,
    /// Pixels of the game's images per scene unit, for pixel art; 0 for none. With it an orthographic
    /// camera shows each image pixel as a whole number of screen pixels (as large as still shows at
    /// least `size`, and at least one, which shows less than `size` in a small picture) and moves by
    /// whole screen pixels, so pixel art stays sharp and does not shimmer.
    #[serde(default, rename = "pixelsPerUnit")]
    pub pixels_per_unit: f32,
}

/// Most image pixels per scene unit a camera takes.
pub const MAX_PIXELS_PER_UNIT: f32 = 10_000.0;

impl Default for Camera {
    fn default() -> Self {
        Self { projection: Projection::Perspective, fov: 60.0, size: 5.0, near: 0.1, far: 1000.0, post_processing: String::new(), pixels_per_unit: 0.0 }
    }
}

impl SceneComponent for Camera {
    const NAME: &'static str = "camera";
    const LABEL: &'static str = "Camera";
    const MENU: &'static str = "Rendering/Camera";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        finite("camera", [self.fov, self.size, self.near, self.far].iter())?;
        if !(1.0..=179.0).contains(&self.fov) {
            return Err("fov must be between 1 and 179 degrees".to_owned());
        }
        if self.size <= 0.0 {
            return Err("size must be greater than 0".to_owned());
        }
        if self.near <= 0.0 || self.far <= self.near {
            return Err("near must be greater than 0 and far greater than near".to_owned());
        }
        if !(self.pixels_per_unit.is_finite() && (0.0..=MAX_PIXELS_PER_UNIT).contains(&self.pixels_per_unit)) {
            return Err(format!("pixelsPerUnit must be between 0 and {MAX_PIXELS_PER_UNIT}"));
        }
        crate::lighting::file_path("postProcessing", &self.post_processing, crate::post::EXTENSION)?;
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "projection" { &["perspective", "orthographic"] } else { &[] }
    }
}

/// Makes the camera on the same object draw into a Camera Picture (`.bpicture`, a file holding the
/// picture's size) instead of the screen: materials' Image nodes, sprites and interface images that
/// name the file show what the camera sees (a monitor, a minimap, a character in a menu). While it
/// is on, the camera is never the one the game shows. The picture is drawn with the camera's own
/// post-processing, before the frame that shows it; up to [`MAX_CAMERA_PICTURES`] are drawn a frame,
/// in hierarchy order. A picture does not show itself: inside it, its own picture shows as it was
/// the last time it was drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraPicture {
    /// Off, the camera draws nothing into the picture and may again be the game's camera.
    pub on: bool,
    /// The Camera Picture it draws into, relative to the project folder; empty for none.
    pub picture: String,
    /// When it draws the picture again.
    pub refresh: PictureRefresh,
    /// With `refresh` Every Few Frames, how many frames apart, 2 to [`MAX_PICTURE_INTERVAL`].
    pub every: u32,
}

impl Default for CameraPicture {
    fn default() -> Self {
        Self { on: true, picture: String::new(), refresh: PictureRefresh::EveryFrame, every: 2 }
    }
}

/// When a Camera Picture is drawn again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureRefresh {
    /// Every frame drawn: moving things move in it.
    #[default]
    EveryFrame,
    /// Every `every` frames: a cheaper picture that moves less smoothly.
    EveryFewFrames,
    /// When it first shows, when the scene is edited (not while the game plays), and when
    /// `picture.refresh` asks.
    WhenAsked,
}

impl PictureRefresh {
    pub const NAMES: &'static [&'static str] = &["everyFrame", "everyFewFrames", "whenAsked"];
}

/// Most Camera Pictures drawn in one frame; the others keep the picture they last had.
pub const MAX_CAMERA_PICTURES: usize = 4;
/// Most frames apart a Camera Picture refreshed Every Few Frames is drawn.
pub const MAX_PICTURE_INTERVAL: u32 = 600;

impl SceneComponent for CameraPicture {
    const NAME: &'static str = "cameraPicture";
    const LABEL: &'static str = "Camera Picture";
    const MENU: &'static str = "Rendering/Camera Picture";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("picture", &self.picture, &[PICTURE_EXTENSION])?;
        if !(2..=MAX_PICTURE_INTERVAL).contains(&self.every) {
            return Err(format!("every must be between 2 and {MAX_PICTURE_INTERVAL} frames"));
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "refresh" { PictureRefresh::NAMES } else { &[] }
    }
}

/// The file extension of Camera Pictures (`bayleaf_assets::picture`).
pub const PICTURE_EXTENSION: &str = "bpicture";

/// The image file extensions a sprite's or an interface's image may name, with Camera Pictures.
pub const SHOWN_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", PICTURE_EXTENSION];

/// Whether the camera on `id` (if it has one) draws into a picture instead of the screen: its
/// Camera Picture is on. Such a camera is never the one the game shows.
pub fn draws_picture(scene: &crate::Scene, id: bayleaf_core::StableId) -> bool {
    scene.get::<CameraPicture>(id).is_some_and(|p| p.on)
}

/// Whether object `id` has a camera that may be the one the game shows: a Camera that does not
/// draw into a picture.
pub fn screen_camera(scene: &crate::Scene, id: bayleaf_core::StableId) -> bool {
    scene.get::<Camera>(id).is_some() && !draws_picture(scene, id)
}

/// Light from a distant source, such as the sun. It shines along the object's local −Z axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionalLight {
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    pub intensity: f32,
    /// Objects block this light and cast shadows. Only the first directional light with shadows on casts them.
    #[serde(default = "yes")]
    pub shadows: bool,
}

fn yes() -> bool {
    true
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self { color: [1.0, 1.0, 1.0], intensity: 3.0, shadows: true }
    }
}

impl SceneComponent for DirectionalLight {
    const NAME: &'static str = "directionalLight";
    const LABEL: &'static str = "Directional Light";
    const MENU: &'static str = "Light/Directional Light";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        if self.intensity.is_finite() && self.intensity >= 0.0 { Ok(()) } else { Err("intensity must be 0 or more".to_owned()) }
    }
}

/// The world around the scene: a sky that fades from the horizon up to the top and down to the
/// ground, and the soft light that sky and ground give to every shape. The first object with one,
/// in hierarchy order, sets it for the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Environment {
    /// Linear RGB straight up, each 0 to 1.
    pub sky_color: [f32; 3],
    /// Linear RGB at the horizon.
    pub horizon_color: [f32; 3],
    /// Linear RGB below the horizon.
    pub ground_color: [f32; 3],
    /// How strongly the sky and ground light shapes, 0 to 4.
    pub ambient: f32,
    /// Draw the sky behind the scene; off, the background is the horizon colour and only the light remains.
    pub show_sky: bool,
    /// Distance in world units at which fog in the horizon colour hides half of what is behind it;
    /// 0 for no fog.
    #[serde(default)]
    pub fog_distance: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            sky_color: [0.18, 0.36, 0.72],
            horizon_color: [0.62, 0.72, 0.82],
            ground_color: [0.22, 0.2, 0.18],
            ambient: 1.0,
            show_sky: true,
            fog_distance: 0.0,
        }
    }
}

impl SceneComponent for Environment {
    const NAME: &'static str = "environment";
    const LABEL: &'static str = "Environment";
    const MENU: &'static str = "Rendering/Environment";
    const REMOVABLE: bool = true;
    // Older scenes only: a lighting asset in the scene's settings holds this now.
    const LISTED: bool = false;

    fn validate(&self) -> Result<(), String> {
        unit_range("skyColor", &self.sky_color)?;
        unit_range("horizonColor", &self.horizon_color)?;
        unit_range("groundColor", &self.ground_color)?;
        if !(0.0..=4.0).contains(&self.ambient) {
            return Err("ambient must be between 0 and 4".to_owned());
        }
        if self.fog_distance == 0.0 || (0.1..=100_000.0).contains(&self.fog_distance) {
            Ok(())
        } else {
            Err("fogDistance must be 0 (no fog) or between 0.1 and 100000".to_owned())
        }
    }
}

/// Light from a point that shines in every direction and fades out by `range`, like a bulb.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointLight {
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    pub intensity: f32,
    /// Distance in world units at which the light has faded out.
    pub range: f32,
    /// Shapes around it cast shadows (see `SpotLight::shadows`).
    #[serde(default)]
    pub shadows: bool,
}

impl Default for PointLight {
    fn default() -> Self {
        Self { color: [1.0, 0.95, 0.85], intensity: 8.0, range: 8.0, shadows: false }
    }
}

impl SceneComponent for PointLight {
    const NAME: &'static str = "pointLight";
    const LABEL: &'static str = "Point Light";
    const MENU: &'static str = "Light/Point Light";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        light_amounts(self.intensity, self.range)
    }
}

/// Light from a point that shines in a cone along the object's local −Z axis, like a torch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpotLight {
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    pub intensity: f32,
    /// Distance in world units at which the light has faded out.
    pub range: f32,
    /// Full width of the cone in degrees.
    pub angle: f32,
    /// How much of the cone's edge fades: 0 for a hard edge, 1 for a fade from the centre.
    pub softness: f32,
    /// Shapes in the cone cast shadows. One light casts shadows at a time: the first directional
    /// light that does, else the spot or point light nearest the camera that does.
    #[serde(default)]
    pub shadows: bool,
}

impl Default for SpotLight {
    fn default() -> Self {
        Self { color: [1.0, 1.0, 1.0], intensity: 12.0, range: 12.0, angle: 45.0, softness: 0.3, shadows: false }
    }
}

impl SceneComponent for SpotLight {
    const NAME: &'static str = "spotLight";
    const LABEL: &'static str = "Spot Light";
    const MENU: &'static str = "Light/Spot Light";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        unit_range("softness", &[self.softness])?;
        light_amounts(self.intensity, self.range)?;
        if self.angle.is_finite() && (1.0..=179.0).contains(&self.angle) { Ok(()) } else { Err("angle must be between 1 and 179 degrees".to_owned()) }
    }
}

/// An optional file path field: empty, or at most 512 characters ending in one of `extensions`.
/// The model files a Mesh or a Collider may name, by extension.
pub const MODEL_FILES: &[&str] = &["glb", "gltf", "obj", "fbx"];

/// Longest name of a model's node a mesh draws (`mesh.node`).
pub const MAX_NODE_NAME: usize = 256;

pub(crate) fn file_field(name: &str, value: &str, extensions: &[&str]) -> Result<(), String> {
    if value.is_empty() || (value.len() <= 512 && extensions.iter().any(|e| value.to_ascii_lowercase().ends_with(&format!(".{e}")))) {
        Ok(())
    } else {
        Err(format!("{name} must be the path of a .{} file (at most 512 characters)", extensions.join(" or .")))
    }
}

fn light_amounts(intensity: f32, range: f32) -> Result<(), String> {
    if !(intensity.is_finite() && intensity >= 0.0) {
        return Err("intensity must be 0 or more".to_owned());
    }
    if range.is_finite() && range > 0.0 && range <= 100_000.0 { Ok(()) } else { Err("range must be more than 0 and at most 100000".to_owned()) }
}

/// A flat rectangle in the object's XY plane, for 2D games and markers. It shows its own colour
/// unless the scene has a Light 2D: then sprites in the world (not overlays) take the light of the
/// scene's 2D lights. Images on sprites come with the asset pipeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sprite {
    /// Linear RGBA, each 0 to 1. With an image, it tints the image.
    pub color: [f32; 4],
    /// Width and height in scene units.
    pub size: [f32; 2],
    /// A PNG image, relative to the project folder (or the scene's folder outside a project).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// A normal map for the image (PNG or JPEG, relative like `image`): which way each pixel's
    /// surface faces, so point and spot 2D lights light the side turned toward them. Empty: flat.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub normal: String,
    /// Sprites draw layer by layer, lowest first, whatever their distance from the camera.
    #[serde(default)]
    pub layer: i32,
    /// Within a layer, lowest first; sprites with the same order draw farthest first.
    #[serde(default)]
    pub order: i32,
    /// Drawn over the 3D scene instead of in it: no 3D object hides it.
    #[serde(default)]
    pub overlay: bool,
    /// Cut in nine (version 57): its image's corners keep their size, its edges and middle
    /// stretch or repeat to fill it, as for frames and panels.
    #[serde(default)]
    pub slices: Slices,
    /// The part of the image it shows (version 57), in the image's pixels from its top left; a
    /// width or height of 0 shows all of it. An exported game's sheets of packed images set it.
    #[serde(default)]
    pub region: Region,
    /// A material graph (`.bmaterial`, version 60) that works out the sprite's colour in place of
    /// its colour times its image; its Object Color node reads those. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
}

/// A rectangle of an image, in its pixels from its top left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Farthest a sprite's region reaches, in image pixels.
pub const MAX_REGION: f32 = 65_536.0;

impl Region {
    /// Whether it is a part of the image rather than all of it.
    pub fn is_part(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// The part of an image `width` by `height` pixels it shows, in texture coordinates: offset x
    /// and y, then width and height. All of it when it is not a part.
    pub fn uv_rect(&self, width: u32, height: u32) -> [f32; 4] {
        if !self.is_part() || width == 0 || height == 0 {
            return [0.0, 0.0, 1.0, 1.0];
        }
        let (w, h) = (width as f32, height as f32);
        [self.x / w, self.y / h, self.width / w, self.height / h]
    }

    fn validate(&self) -> Result<(), String> {
        if [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite() && (0.0..=MAX_REGION).contains(v)) {
            Ok(())
        } else {
            Err(format!("region values must be between 0 and {MAX_REGION} pixels"))
        }
    }
}

/// How a sprite's image is cut in nine: borders of the image that keep their size at each side,
/// and between them edges and a middle that stretch or repeat. Borders that would not fit shrink
/// alike.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Slices {
    /// The borders, in pixels of the image (of the part a sheet's frame shows); all 0: not cut.
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// How many of the image's pixels make one scene unit in the borders.
    pub pixels_per_unit: f32,
    /// The edges and middle repeat at their own size instead of stretching.
    pub tile: bool,
}

/// Widest border of a sprite's cut, in image pixels.
pub const MAX_SLICE: f32 = 16_384.0;

impl Default for Slices {
    fn default() -> Self {
        Self { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0, pixels_per_unit: 100.0, tile: false }
    }
}

impl Slices {
    /// Whether the image is cut: some border is wider than 0.
    pub fn cut(&self) -> bool {
        [self.left, self.right, self.top, self.bottom].iter().any(|b| *b > 0.0)
    }

    fn validate(&self) -> Result<(), String> {
        if ![self.left, self.right, self.top, self.bottom].iter().all(|b| b.is_finite() && (0.0..=MAX_SLICE).contains(b)) {
            return Err(format!("slices must be between 0 and {MAX_SLICE} pixels"));
        }
        if self.pixels_per_unit.is_finite() && self.pixels_per_unit > 0.0 && self.pixels_per_unit <= 100_000.0 {
            Ok(())
        } else {
            Err("slices' pixelsPerUnit must be more than 0 and at most 100000".to_owned())
        }
    }
}

/// Most a sprite's layer and order go from 0, either way.
pub const MAX_SPRITE_ORDER: i32 = 32_767;

impl Default for Sprite {
    fn default() -> Self {
        Self {
            color: [1.0, 1.0, 1.0, 1.0],
            size: [1.0, 1.0],
            image: String::new(),
            normal: String::new(),
            layer: 0,
            order: 0,
            overlay: false,
            slices: Slices::default(),
            region: Region::default(),
            material: String::new(),
        }
    }
}

impl SceneComponent for Sprite {
    const NAME: &'static str = "sprite";
    const LABEL: &'static str = "Sprite";
    const MENU: &'static str = "Rendering/Sprite";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        file_field("image", &self.image, SHOWN_IMAGE_EXTENSIONS)?;
        file_field("normal", &self.normal, &["png", "jpg", "jpeg"])?;
        file_field("material", &self.material, &["bmaterial"])?;
        if ![self.layer, self.order].iter().all(|n| (-MAX_SPRITE_ORDER..=MAX_SPRITE_ORDER).contains(n)) {
            return Err(format!("layer and order must be between -{MAX_SPRITE_ORDER} and {MAX_SPRITE_ORDER}"));
        }
        self.slices.validate()?;
        self.region.validate()?;
        if self.size.iter().all(|s| s.is_finite() && *s > 0.0) { Ok(()) } else { Err("size must be greater than 0".to_owned()) }
    }
}

/// Text standing in the world (version 70), for 2D and 3D scenes: a sign's words, a name over a
/// character, a score that floats up. It draws from its font's atlas, sharp at any size, in the
/// object's XY plane, the text block's middle on the object (its left or right edge, aligned so).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextLabel {
    /// The words shown; `{name}` is filled in from the game's values while it plays, as in
    /// interfaces. A line break starts a new line.
    #[serde(default)]
    pub text: String,
    /// A game text key (`sign.welcome`): its text in the language the game plays in is shown
    /// instead of `text`. Empty: `text`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// A font file of the project (`.ttf`, `.otf`). Empty: the game's font for the language
    /// (Project Settings > Game Text), else the built-in face.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// The height of an em, in scene units.
    pub size: f32,
    /// Linear RGBA, each 0 to 1.
    pub color: [f32; 4],
    /// How far the outline reaches out from the letters, as a share of the size (0 to 0.1); 0 for none.
    #[serde(default)]
    pub outline: f32,
    /// The outline's colour, linear RGBA.
    #[serde(default = "black")]
    pub outline_color: [f32; 4],
    /// Where lines line up: `left`, `center` or `right`.
    #[serde(default)]
    pub align: LabelAlign,
    /// Lines break at spaces before growing wider than this, in scene units; 0 never.
    #[serde(default)]
    pub wrap: f32,
    /// Turns to face the camera, as a sign held up to it; else stays in the object's XY plane.
    #[serde(default)]
    pub face_camera: bool,
}

fn black() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

impl Default for TextLabel {
    fn default() -> Self {
        Self {
            text: "Text".to_owned(),
            key: String::new(),
            font: String::new(),
            size: 1.0,
            color: [1.0, 1.0, 1.0, 1.0],
            outline: 0.0,
            outline_color: black(),
            align: LabelAlign::Center,
            wrap: 0.0,
            face_camera: false,
        }
    }
}

/// Where a Text Label's lines line up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// Longest text of a Text Label, in bytes.
pub const MAX_LABEL_TEXT: usize = 4096;
/// Largest share of the size a Text Label's outline reaches.
pub const MAX_LABEL_OUTLINE: f32 = 0.1;

impl SceneComponent for TextLabel {
    const NAME: &'static str = "textLabel";
    const LABEL: &'static str = "Text Label";
    const MENU: &'static str = "Rendering/Text Label";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        unit_range("outlineColor", &self.outline_color)?;
        file_field("font", &self.font, &["ttf", "otf"])?;
        if self.text.len() > MAX_LABEL_TEXT {
            return Err(format!("text is at most {MAX_LABEL_TEXT} bytes"));
        }
        if !(self.key.is_empty() || crate::text::valid_key(&self.key)) {
            return Err(format!("{:?} is not a game text key: ASCII letters, digits, ., _, - and /", self.key));
        }
        if !(self.size.is_finite() && self.size > 0.0 && self.size <= 10_000.0) {
            return Err("size must be more than 0 and at most 10000".to_owned());
        }
        if !(self.outline.is_finite() && (0.0..=MAX_LABEL_OUTLINE).contains(&self.outline)) {
            return Err(format!("outline must be from 0 to {MAX_LABEL_OUTLINE}"));
        }
        if !(self.wrap.is_finite() && (0.0..=1_000_000.0).contains(&self.wrap)) {
            return Err("wrap must be from 0 (never) to 1000000".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "align" { &["left", "center", "right"] } else { &[] }
    }
}

/// How a Light 2D shines on the XY plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightKind2d {
    /// From the object's place in every direction, fading out by Radius, like a lamp.
    #[default]
    Point,
    /// From the object's place in a cone along its own X, fading out by Radius, like a torch.
    Spot,
    /// Everywhere at once, the same everywhere: the light sprites get outside the others.
    Global,
}

/// Light for sprites. Once a scene has one, sprites in the world take only the light 2D lights
/// give (at any depth, by their place on the XY plane); without one they show their own colours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Light2d {
    pub kind: LightKind2d,
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    /// 1 shows a sprite's own colour where the light is full.
    pub intensity: f32,
    /// How far a point or spot light reaches, in world units.
    pub radius: f32,
    /// How much of the radius the light fades over, toward its edge: 0 for a hard edge, 1 for a
    /// fade from the centre.
    pub falloff: f32,
    /// A spot's full width in degrees.
    pub angle: f32,
    /// How much of a spot's edge fades: 0 for a hard edge, 1 for a fade from its middle.
    pub softness: f32,
    /// Whether Shadow Casters 2D stop a point or spot light's light (version 57).
    #[serde(default)]
    pub shadows: Shadows2d,
    /// How wide the light itself is, in world units, for soft shadows: they blur as from a disc
    /// this wide; 0 for a tenth of its radius (version 63).
    #[serde(default)]
    pub size: f32,
}

/// Widest a Light 2D is, in world units.
pub const MAX_LIGHT_SIZE_2D: f32 = 1000.0;

/// How a point or spot Light 2D's light is stopped by Shadow Casters 2D.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shadows2d {
    /// It shines through them.
    #[default]
    None,
    /// Shadows with sharp edges, as from a light that is a point.
    Hard,
    /// Shadows whose edges blur wider away from the caster, as from a light its Size across (a
    /// tenth of its radius when it has none).
    Soft,
}

impl Default for Light2d {
    fn default() -> Self {
        Self {
            kind: LightKind2d::Point,
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            radius: 5.0,
            falloff: 1.0,
            angle: 60.0,
            softness: 0.3,
            shadows: Shadows2d::None,
            size: 0.0,
        }
    }
}

impl SceneComponent for Light2d {
    const NAME: &'static str = "light2d";
    const LABEL: &'static str = "Light 2D";
    const MENU: &'static str = "Light/Light 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("color", &self.color)?;
        light_amounts(self.intensity, self.radius).map_err(|e| e.replace("range", "radius"))?;
        unit_range("falloff and softness", &[self.falloff, self.softness])?;
        if !(self.size.is_finite() && (0.0..=MAX_LIGHT_SIZE_2D).contains(&self.size)) {
            return Err(format!("size must be 0 to {MAX_LIGHT_SIZE_2D} units"));
        }
        if self.angle.is_finite() && self.angle > 0.0 && self.angle <= 360.0 { Ok(()) } else { Err("angle must be more than 0 and at most 360".to_owned()) }
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "kind" => &["point", "spot", "global"],
            "shadows" => &["none", "hard", "soft"],
            _ => &[],
        }
    }
}

/// Makes the object's 2D shape stop the light of point and spot 2D lights that cast shadows: its
/// Collider 2D's shape, else its Sprite's rectangle; on a Tile Map, the outline of its solid
/// tiles. Its own sprite stays lit; what lies behind it, seen from the light, is in shadow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowCaster2d {
    /// How much of the light it stops, 0 to 1: below 1 some light comes through, as through
    /// coloured glass or leaves (version 63).
    #[serde(default = "one")]
    pub opacity: f32,
}

impl Default for ShadowCaster2d {
    fn default() -> Self {
        Self { opacity: 1.0 }
    }
}

impl SceneComponent for ShadowCaster2d {
    const NAME: &'static str = "shadowCaster2d";
    const LABEL: &'static str = "Shadow Caster 2D";
    const MENU: &'static str = "Light/Shadow Caster 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        unit_range("opacity", &[self.opacity])
    }
}

/// Tiles of a tile set (`.btileset`, see [`crate::tiles`]) laid on a grid of cells in the object's
/// XY plane, drawn as sprites in the world. On a square grid cell (x, y) covers x to x + 1 and y to
/// y + 1 cell sizes from the object's origin, Y up; isometric and hexagonal grids lie as
/// [`crate::tile_grid`] says. The cells are painted on named layers, drawn first to last. With 2D
/// Physics the tile set's solid tiles collide on the layers that collide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "TileMapFields")]
pub struct TileMap {
    /// The tile set, relative to the project folder.
    pub tile_set: String,
    /// Each cell's width and height in scene units: on isometric and hexagonal grids, the width
    /// and height of the box around its diamond or hexagon.
    pub cell_size: [f32; 2],
    /// Linear RGBA, each 0 to 1: tints every tile.
    pub color: [f32; 4],
    /// Draw order among sprites, as a Sprite's.
    pub layer: i32,
    pub order: i32,
    /// How the cells lie.
    pub grid: TileGrid,
    /// The layers of painted cells, drawn first to last (version 56; older maps held one list of
    /// cells, which reads as one layer).
    pub tile_layers: Vec<TileLayer>,
}

/// How a Tile Map's cells lie: see [`crate::tile_grid`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TileGrid {
    /// Rectangles in rows and columns.
    #[default]
    Square,
    /// Diamonds: the square grid turned an eighth of a turn and squashed to the cell's height.
    Isometric,
    /// Diamonds in rows half a cell apart, each odd row half a cell to the right, so the map
    /// fills a rectangle (scene format 63).
    IsometricStaggered,
    /// Hexagons with a corner up, in rows, each odd row half a cell to the right.
    HexPointyTop,
    /// Hexagons with a side up, in columns, each odd column half a cell up.
    HexFlatTop,
}

/// One layer of a Tile Map's cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileLayer {
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    /// Linear RGBA, each 0 to 1: tints the layer's tiles over the map's colour; alpha fades it.
    #[serde(default = "white")]
    pub color: [f32; 4],
    /// With 2D Physics, its solid tiles collide.
    #[serde(default = "yes")]
    pub collides: bool,
    /// The painted cells as `[x, y, tile]`, by row from the bottom (y) and then by column (x), each
    /// place once. Cells not listed are empty.
    #[serde(default)]
    pub cells: Vec<[i32; 3]>,
    /// Where its tiles draw among sprites, apart from the map's own layer and order: a layer of
    /// treetops over the characters walking under them (version 73). `None` draws at the map's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<TileDepth>,
}

/// A tile layer's own draw depth among sprites, as a Sprite's layer and order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileDepth {
    #[serde(default)]
    pub layer: i32,
    #[serde(default)]
    pub order: i32,
}

fn white() -> [f32; 4] {
    [1.0; 4]
}

/// A Tile Map as files and commands give it: with `tileLayers`, or with the one list of `cells`
/// maps had before layers (scene version 56).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TileMapFields {
    tile_set: String,
    cell_size: [f32; 2],
    color: [f32; 4],
    #[serde(default)]
    layer: i32,
    #[serde(default)]
    order: i32,
    #[serde(default)]
    grid: TileGrid,
    #[serde(default)]
    tile_layers: Option<Vec<TileLayer>>,
    #[serde(default)]
    cells: Option<Vec<[i32; 3]>>,
}

impl TryFrom<TileMapFields> for TileMap {
    type Error = String;

    fn try_from(f: TileMapFields) -> Result<Self, String> {
        let tile_layers = match (f.tile_layers, f.cells) {
            (Some(_), Some(_)) => return Err("give tileLayers, or cells as older maps did, not both".to_owned()),
            (Some(layers), None) => layers,
            (None, cells) => vec![TileLayer::new(FIRST_TILE_LAYER, cells.unwrap_or_default())],
        };
        Ok(Self { tile_set: f.tile_set, cell_size: f.cell_size, color: f.color, layer: f.layer, order: f.order, grid: f.grid, tile_layers })
    }
}

/// Most cells a Tile Map holds, on all its layers together.
pub const MAX_TILE_CELLS: usize = 262_144;
/// Most cells a Tile Map's cells go from its origin, either way.
pub const MAX_TILE_REACH: i32 = 100_000;
/// Most layers a Tile Map has.
pub const MAX_TILE_LAYERS: usize = 32;
/// Longest name of a Tile Map's layer, in bytes.
pub const MAX_TILE_LAYER_NAME: usize = 64;
/// The name of a new map's layer, and of an older map's cells.
pub const FIRST_TILE_LAYER: &str = "Layer 1";

impl Default for TileMap {
    fn default() -> Self {
        Self {
            tile_set: String::new(),
            cell_size: [1.0, 1.0],
            color: [1.0, 1.0, 1.0, 1.0],
            layer: 0,
            order: 0,
            grid: TileGrid::Square,
            tile_layers: vec![TileLayer::new(FIRST_TILE_LAYER, Vec::new())],
        }
    }
}

impl TileLayer {
    /// A visible layer that collides, holding `cells`.
    pub fn new(name: &str, cells: Vec<[i32; 3]>) -> Self {
        Self { name: name.to_owned(), visible: true, color: white(), collides: true, cells, depth: None }
    }

    /// The layer and order among sprites its tiles draw at, in `map`: its own, else the map's.
    pub fn draw_depth(&self, map: &TileMap) -> TileDepth {
        self.depth.unwrap_or(TileDepth { layer: map.layer, order: map.order })
    }

    fn search(&self, x: i32, y: i32) -> Result<usize, usize> {
        self.cells.binary_search_by(|c| (c[1], c[0]).cmp(&(y, x)))
    }

    /// The tile at cell (x, y), if one is painted there.
    pub fn tile(&self, x: i32, y: i32) -> Option<u32> {
        self.search(x, y).ok().map(|i| self.cells[i][2] as u32)
    }

    /// Puts `tile` at cell (x, y), or empties it with `None`; the map checks reach and room.
    fn put(&mut self, x: i32, y: i32, tile: Option<u32>) {
        match (self.search(x, y), tile) {
            (Ok(i), Some(tile)) => self.cells[i][2] = tile as i32,
            (Ok(i), None) => {
                self.cells.remove(i);
            }
            (Err(i), Some(tile)) => self.cells.insert(i, [x, y, tile as i32]),
            (Err(_), None) => {}
        }
    }
}

impl TileMap {
    /// How many cells are painted, on all layers.
    pub fn cell_count(&self) -> usize {
        self.tile_layers.iter().map(|l| l.cells.len()).sum()
    }

    /// The tile at cell (x, y) of layer `layer`, if one is painted there.
    pub fn tile(&self, layer: usize, x: i32, y: i32) -> Option<u32> {
        self.tile_layers.get(layer)?.tile(x, y)
    }

    /// Paints `tile` at cell (x, y) of layer `layer`, or empties it with `None`. False for a layer
    /// the map does not have, a cell out of reach or a map already full.
    pub fn paint(&mut self, layer: usize, x: i32, y: i32, tile: Option<u32>) -> bool {
        if x.abs() > MAX_TILE_REACH || y.abs() > MAX_TILE_REACH || layer >= self.tile_layers.len() {
            return false;
        }
        let adds = tile.is_some() && self.tile_layers[layer].tile(x, y).is_none();
        if adds && self.cell_count() >= MAX_TILE_CELLS {
            return false;
        }
        self.tile_layers[layer].put(x, y, tile);
        true
    }

    /// The cell a point in the object's own space falls in.
    pub fn cell_at(&self, x: f32, y: f32) -> (i32, i32) {
        crate::tile_grid::cell_at(self.grid, self.cell_size, [x, y])
    }

    /// The middle of cell (x, y) in the object's own space.
    pub fn cell_centre(&self, x: i32, y: i32) -> [f32; 2] {
        crate::tile_grid::centre(self.grid, self.cell_size, x, y)
    }

    /// The corners of cell (x, y) in the object's own space, counter-clockwise.
    pub fn cell_outline(&self, x: i32, y: i32) -> Vec<[f32; 2]> {
        crate::tile_grid::outline(self.grid, self.cell_size, x, y)
    }
}

impl SceneComponent for TileMap {
    const NAME: &'static str = "tileMap";
    const LABEL: &'static str = "Tile Map";
    const MENU: &'static str = "Rendering/Tile Map";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("tileSet", &self.tile_set, &[crate::tiles::EXTENSION])?;
        unit_range("color", &self.color)?;
        if !self.cell_size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 10_000.0) {
            return Err("cellSize must be more than 0 and at most 10000".to_owned());
        }
        if ![self.layer, self.order].iter().all(|n| (-MAX_SPRITE_ORDER..=MAX_SPRITE_ORDER).contains(n)) {
            return Err(format!("layer and order must be between -{MAX_SPRITE_ORDER} and {MAX_SPRITE_ORDER}"));
        }
        if !(1..=MAX_TILE_LAYERS).contains(&self.tile_layers.len()) {
            return Err(format!("a tile map has 1 to {MAX_TILE_LAYERS} tileLayers"));
        }
        if self.cell_count() > MAX_TILE_CELLS {
            return Err(format!("a tile map holds at most {MAX_TILE_CELLS} cells"));
        }
        let max_tile = (crate::tiles::MAX_TILES_ACROSS * crate::tiles::MAX_TILES_ACROSS) as i32;
        for (i, layer) in self.tile_layers.iter().enumerate() {
            if layer.name.trim().is_empty() || layer.name.len() > MAX_TILE_LAYER_NAME || layer.name.chars().any(char::is_control) {
                return Err(format!("each of tileLayers needs a name of 1 to {MAX_TILE_LAYER_NAME} bytes"));
            }
            if self.tile_layers[..i].iter().any(|other| other.name == layer.name) {
                return Err(format!("two tileLayers are named \"{}\"", layer.name));
            }
            unit_range("a tile layer's color", &layer.color)?;
            if let Some(depth) = layer.depth
                && ![depth.layer, depth.order].iter().all(|n| (-MAX_SPRITE_ORDER..=MAX_SPRITE_ORDER).contains(n))
            {
                return Err(format!("a tile layer's depth needs a layer and order between -{MAX_SPRITE_ORDER} and {MAX_SPRITE_ORDER}"));
            }
            if layer.cells.iter().any(|[x, y, tile]| x.abs() > MAX_TILE_REACH || y.abs() > MAX_TILE_REACH || !(0..max_tile).contains(tile)) {
                return Err(format!("cells must be [x, y, tile] with x and y at most {MAX_TILE_REACH} either way and tile from 0"));
            }
            if !layer.cells.windows(2).all(|w| (w[0][1], w[0][0]) < (w[1][1], w[1][0])) {
                return Err("cells must list each place once, by y and then x".to_owned());
            }
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "grid" { &["square", "isometric", "isometricStaggered", "hexPointyTop", "hexFlatTop"] } else { &[] }
    }
}

/// Shows its object's Sprite as frames of a sprite sheet: the tiles of a tile set (`.btileset`),
/// played as named clips at a rate of frames a second. Outside play mode it plays `clip` by the
/// view's clock; in play mode the object gets an animation player, which plays it or runs the
/// animation states named (the clips are played by name, like a model's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpriteAnimation {
    /// The tile set whose tiles are the frames, relative to the project folder; empty for none.
    pub sheet: String,
    pub clips: Vec<SpriteClip>,
    /// The clip it plays, by name; empty for the first.
    pub clip: String,
    pub playing: bool,
    /// Starts over at its end; otherwise it stays on its last frame.
    pub looping: bool,
    /// 1 as made; 0.5 half as fast.
    pub speed: f32,
    /// Animation states (`.banim`, relative to the project folder) the object runs in play mode in
    /// place of playing `clip` alone; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub states: String,
}

/// One clip of a Sprite Animation: tiles of the sheet in the order they show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpriteClip {
    pub name: String,
    /// Tiles of the sheet, by number, in the order shown.
    pub frames: Vec<u32>,
    /// Frames a second.
    pub rate: f32,
    /// Frames that become script events when they show (a footstep).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<FrameEvent>,
}

/// A frame of a clip that becomes a script event on the object when it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameEvent {
    /// The frame's place in the clip, from 0.
    pub frame: u32,
    /// The event the object's scripts get, with the object as its value.
    pub event: String,
}

/// The clip of `clips` called `name`, or the first for an empty name.
fn clip_in<'a>(clips: &'a [SpriteClip], name: &str) -> Option<&'a SpriteClip> {
    if name.is_empty() { clips.first() } else { clips.iter().find(|c| c.name == name) }
}

/// Most clips a Sprite Animation holds.
pub const MAX_SPRITE_CLIPS: usize = 256;
/// Most frames a clip holds.
pub const MAX_CLIP_FRAMES: usize = 4096;
/// Fastest a clip plays, in frames a second.
pub const MAX_FRAME_RATE: f32 = 1000.0;

impl Default for SpriteAnimation {
    fn default() -> Self {
        Self { sheet: String::new(), clips: Vec::new(), clip: String::new(), playing: true, looping: true, speed: 1.0, states: String::new() }
    }
}

impl SpriteClip {
    /// Seconds from its first frame showing to its end.
    pub fn duration(&self) -> f32 {
        if self.rate > 0.0 { self.frames.len() as f32 / self.rate } else { 0.0 }
    }

    /// The frame's place in the clip `time` seconds in (0 to its duration; past it, the last).
    pub fn frame_index(&self, time: f32) -> usize {
        let at = (time * self.rate).floor();
        if at.is_finite() && at > 0.0 { (at as usize).min(self.frames.len().saturating_sub(1)) } else { 0 }
    }

    /// The tile shown `time` seconds in; `None` for a clip without frames.
    pub fn frame_at(&self, time: f32) -> Option<u32> {
        self.frames.get(self.frame_index(time)).copied()
    }
}

impl SpriteAnimation {
    /// The clip called `name`, or the first for an empty name.
    pub fn clip_named(&self, name: &str) -> Option<&SpriteClip> {
        clip_in(&self.clips, name)
    }

    /// The clips it plays: its own, or its sheet's (`sheet_clips`) when it has none.
    pub fn clips_with<'a>(&'a self, sheet_clips: &'a [SpriteClip]) -> &'a [SpriteClip] {
        if self.clips.is_empty() { sheet_clips } else { &self.clips }
    }

    /// The tile it shows `time` seconds after its clip started, on its own (no player): its clip,
    /// at its speed, looping or holding the last frame; the first frame while it is not playing.
    pub fn frame_at(&self, time: f32) -> Option<u32> {
        self.frame_in(&self.clips, time)
    }

    /// Its clip among the clips it plays (see [`Self::clips_with`]).
    pub fn frame_clip<'a>(&'a self, sheet_clips: &'a [SpriteClip]) -> Option<&'a SpriteClip> {
        clip_in(self.clips_with(sheet_clips), &self.clip)
    }

    /// [`Self::frame_at`] playing `clips` (see [`Self::clips_with`]).
    pub fn frame_in(&self, clips: &[SpriteClip], time: f32) -> Option<u32> {
        let clip = clip_in(clips, &self.clip)?;
        if !self.playing {
            return clip.frames.first().copied();
        }
        let (t, d) = (time * self.speed, clip.duration());
        let t = if !t.is_finite() || d <= 0.0 {
            0.0
        } else if self.looping {
            t.rem_euclid(d)
        } else {
            t.clamp(0.0, d)
        };
        clip.frame_at(t)
    }
}

impl SceneComponent for SpriteAnimation {
    const NAME: &'static str = "spriteAnimation";
    const LABEL: &'static str = "Sprite Animation";
    const MENU: &'static str = "Rendering/Sprite Animation";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("sheet", &self.sheet, &[crate::tiles::EXTENSION])?;
        if self.states.len() > 1024 || !(self.states.is_empty() || self.states.ends_with(".banim")) {
            return Err("states must be a .banim file of at most 1024 bytes, or empty".to_owned());
        }
        if self.clip.len() > 256 {
            return Err("clip is longer than 256 bytes".to_owned());
        }
        if !(self.speed.is_finite() && (0.0..=10.0).contains(&self.speed)) {
            return Err("speed must be between 0 and 10".to_owned());
        }
        if self.clips.len() > MAX_SPRITE_CLIPS {
            return Err(format!("at most {MAX_SPRITE_CLIPS} clips"));
        }
        let max_tile = crate::tiles::MAX_TILES_ACROSS * crate::tiles::MAX_TILES_ACROSS;
        for (i, clip) in self.clips.iter().enumerate() {
            if clip.name.is_empty() || clip.name.len() > 256 || clip.name.chars().any(char::is_control) {
                return Err("each clip needs a name of 1 to 256 bytes".to_owned());
            }
            if self.clips[..i].iter().any(|c| c.name == clip.name) {
                return Err(format!("two clips are named \"{}\"", clip.name));
            }
            if clip.frames.len() > MAX_CLIP_FRAMES || clip.frames.iter().any(|f| *f >= max_tile) {
                return Err(format!("a clip holds at most {MAX_CLIP_FRAMES} frames, each a tile from 0"));
            }
            if !(clip.rate.is_finite() && clip.rate > 0.0 && clip.rate <= MAX_FRAME_RATE) {
                return Err(format!("each clip's rate must be more than 0 and at most {MAX_FRAME_RATE} frames a second"));
            }
            if clip.events.len() > MAX_CLIP_FRAMES {
                return Err(format!("a clip marks at most {MAX_CLIP_FRAMES} events"));
            }
            for mark in &clip.events {
                if mark.frame as usize >= clip.frames.len().max(1) || mark.event.is_empty() || mark.event.len() > 64 || mark.event.chars().any(char::is_control)
                {
                    return Err("each event needs a frame of its clip and a name of 1 to 64 bytes".to_owned());
                }
            }
        }
        Ok(())
    }
}

/// What kind of value a script property holds: what the Inspector edits it with and how the script
/// reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PropertyType {
    #[default]
    Number,
    /// A 32-bit whole number.
    WholeNumber,
    TrueFalse,
    Vector,
    Color,
    /// Text up to [`MAX_PROPERTY_TEXT`] bytes.
    Text,
    /// An object of the scene, by its name; empty for none.
    Object,
    /// A prefab file (`.bprefab`), by its path in the project; empty for none.
    Prefab,
    /// A sound file ([`SOUND_EXTENSIONS`]), by its path in the project; empty for none.
    Sound,
    /// A material graph (`.bmaterial`), by its path in the project; empty for none.
    Material,
    /// A data file (`.bdata`, see [`crate::data`]), by its path in the project; empty for none.
    Data,
}

/// Longest text (and object name) a script property holds, in bytes.
pub const MAX_PROPERTY_TEXT: usize = 1024;

/// Longest path a file property holds, in bytes.
pub const MAX_PROPERTY_PATH: usize = 512;

impl PropertyType {
    pub const ALL: [PropertyType; 11] = [
        PropertyType::Number,
        PropertyType::WholeNumber,
        PropertyType::TrueFalse,
        PropertyType::Vector,
        PropertyType::Color,
        PropertyType::Text,
        PropertyType::Object,
        PropertyType::Prefab,
        PropertyType::Sound,
        PropertyType::Material,
        PropertyType::Data,
    ];

    /// The file extensions a file type's paths end in; empty for the other types.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            PropertyType::Prefab => &["bprefab"],
            PropertyType::Sound => SOUND_EXTENSIONS,
            PropertyType::Material => &["bmaterial"],
            PropertyType::Data => &[crate::data::DATA_EXTENSION],
            _ => &[],
        }
    }

    /// Whether values of this type name a file of the project (a path, empty for none).
    pub fn is_file(self) -> bool {
        !self.extensions().is_empty()
    }

    /// Whether the type's values are text: text, an object's name or a file's path.
    pub fn is_text(self) -> bool {
        matches!(self, PropertyType::Text | PropertyType::Object) || self.is_file()
    }

    /// English name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            PropertyType::Number => "Number",
            PropertyType::WholeNumber => "Whole Number",
            PropertyType::TrueFalse => "True/False",
            PropertyType::Vector => "Vector",
            PropertyType::Color => "Color",
            PropertyType::Text => "Text",
            PropertyType::Object => "Object",
            PropertyType::Prefab => "Prefab",
            PropertyType::Sound => "Sound",
            PropertyType::Material => "Material",
            PropertyType::Data => "Data File",
        }
    }

    /// The word scripts declare it with (`bayleaf_describe`): `number`, `whole`, `bool`, `vector`,
    /// `color`, `text`, `object`, `prefab`, `sound`, `material` or `data`.
    pub fn code(self) -> &'static str {
        match self {
            PropertyType::Number => "number",
            PropertyType::WholeNumber => "whole",
            PropertyType::TrueFalse => "bool",
            PropertyType::Vector => "vector",
            PropertyType::Color => "color",
            PropertyType::Text => "text",
            PropertyType::Object => "object",
            PropertyType::Prefab => "prefab",
            PropertyType::Sound => "sound",
            PropertyType::Material => "material",
            PropertyType::Data => "data",
        }
    }

    pub fn from_code(code: &str) -> Option<PropertyType> {
        PropertyType::ALL.into_iter().find(|t| t.code() == code)
    }

    /// Whether `key`, a map key as the scene keeps it (always text), is a key of this type: text (or
    /// an object's name) of at most [`MAX_PROPERTY_TEXT`] bytes, a finite number, a whole number,
    /// `true` or `false`, or three numbers `x,y,z`.
    pub fn fits_key(self, key: &str) -> bool {
        let number = |t: &str| t.trim().parse::<f32>().is_ok_and(f32::is_finite);
        match self {
            PropertyType::Text | PropertyType::Object => key.len() <= MAX_PROPERTY_TEXT && !key.contains('\0'),
            PropertyType::Number => number(key),
            PropertyType::WholeNumber => key.trim().parse::<i32>().is_ok(),
            PropertyType::TrueFalse => matches!(key, "true" | "false"),
            PropertyType::Vector | PropertyType::Color => {
                let parts: Vec<&str> = key.split(',').collect();
                parts.len() == 3 && parts.iter().all(|p| number(p))
            }
            PropertyType::Prefab | PropertyType::Sound | PropertyType::Material | PropertyType::Data => {
                !key.is_empty() && PropertyValue::Text(key.to_owned()).fits(self)
            }
        }
    }

    /// A map key of this type that no entry has yet (`taken` says which are): `key`, `key2`… for
    /// text and objects, `0`, `1`… for numbers, `false` then `true`, `0,0,0`, `1,0,0`… for vectors.
    pub fn fresh_key(self, taken: impl Fn(&str) -> bool) -> Option<String> {
        let candidates: Vec<String> = match self {
            // A file's path names one file; there is no path to make up.
            PropertyType::Prefab | PropertyType::Sound | PropertyType::Material | PropertyType::Data => Vec::new(),
            PropertyType::Text | PropertyType::Object => {
                (1..=MAX_PROPERTY_ITEMS + 1).map(|n| if n == 1 { "key".to_owned() } else { format!("key{n}") }).collect()
            }
            PropertyType::Number | PropertyType::WholeNumber => (0..=MAX_PROPERTY_ITEMS).map(|n| n.to_string()).collect(),
            PropertyType::TrueFalse => vec!["false".to_owned(), "true".to_owned()],
            PropertyType::Vector | PropertyType::Color => (0..=MAX_PROPERTY_ITEMS).map(|n| format!("{n},0,0")).collect(),
        };
        candidates.into_iter().find(|k| !taken(k))
    }

    /// The value a property of this type has when nothing sets it.
    pub fn zero(self) -> PropertyValue {
        match self {
            PropertyType::Number | PropertyType::WholeNumber => PropertyValue::Number(0.0),
            PropertyType::TrueFalse => PropertyValue::Flag(false),
            PropertyType::Vector => PropertyValue::Triple([0.0; 3]),
            PropertyType::Color => PropertyValue::Triple([1.0; 3]),
            PropertyType::Text | PropertyType::Object | PropertyType::Prefab | PropertyType::Sound | PropertyType::Material | PropertyType::Data => {
                PropertyValue::Text(String::new())
            }
        }
    }

    /// The value a property of this type and shape has when nothing sets it: the type's zero, or
    /// an empty list or map.
    pub fn zero_of(self, shape: PropertyShape) -> PropertyValue {
        match shape {
            PropertyShape::Single => self.zero(),
            PropertyShape::List => PropertyValue::List { list: Vec::new() },
            PropertyShape::Map(_) => PropertyValue::Map { map: std::collections::BTreeMap::new() },
        }
    }
}

/// Whether a script property holds one value, a list of them, or a map of them under keys of one
/// type (its keys' type).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PropertyShape {
    #[default]
    Single,
    List,
    Map(PropertyType),
}

impl PropertyShape {
    /// The word a description puts before the type code (`list:number`); `single` for one value.
    pub fn code(self) -> &'static str {
        match self {
            PropertyShape::Single => "single",
            PropertyShape::List => "list",
            PropertyShape::Map(_) => "map",
        }
    }

    /// The type and shape a description's type code names: `number`, `list:number`, `map:number`
    /// (text keys) or `map:whole:number` (the keys' type first).
    pub fn parse(code: &str) -> Option<(PropertyType, PropertyShape)> {
        let ty = PropertyType::from_code;
        match code.split(':').collect::<Vec<_>>().as_slice() {
            [one] => Some((ty(one)?, PropertyShape::Single)),
            ["list", item] => Some((ty(item)?, PropertyShape::List)),
            ["map", item] => Some((ty(item)?, PropertyShape::Map(PropertyType::Text))),
            ["map", key, item] => Some((ty(item)?, PropertyShape::Map(ty(key)?))),
            _ => None,
        }
    }

    /// Every shape: one value, a list, and a map with keys of each type.
    pub fn all() -> impl Iterator<Item = PropertyShape> {
        [PropertyShape::Single, PropertyShape::List].into_iter().chain(PropertyType::ALL.into_iter().map(PropertyShape::Map))
    }
}

/// Most items a list or map property holds in the scene.
pub const MAX_PROPERTY_ITEMS: usize = 1024;

/// A script property's value, stored in the scene as plain JSON: a number, `true`/`false`, three
/// numbers (a vector or a colour) or text (text, or an object's name), or the items of a list or
/// map property. Read from JSON, anything else is refused with what a value can be.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PropertyValue {
    Flag(bool),
    Number(f64),
    Triple([f32; 3]),
    Text(String),
    /// A list property's items, saved as `{"list": [...]}`.
    List {
        list: Vec<PropertyValue>,
    },
    /// A map property's values by key, saved as `{"map": {...}}`.
    Map {
        map: std::collections::BTreeMap<String, PropertyValue>,
    },
}

/// What a value read from JSON can be, said when one is not.
const VALUE_FORMS: &str = "a value is a number, true or false, three numbers [x, y, z], text, a list {\"list\": [values]} or a map {\"map\": {key: value}}";

impl<'de> Deserialize<'de> for PropertyValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        PropertyValue::from_json(&value).map_err(serde::de::Error::custom)
    }
}

impl PropertyValue {
    /// The value a JSON value is as the scene keeps it (as [`PropertyValue`]'s variants are
    /// written); what a value can be when it is none.
    pub fn from_json(value: &serde_json::Value) -> Result<PropertyValue, String> {
        use serde_json::Value;
        let triple = |items: &[Value]| -> Option<[f32; 3]> {
            match items {
                [x, y, z] => Some([x.as_f64()? as f32, y.as_f64()? as f32, z.as_f64()? as f32]),
                _ => None,
            }
        };
        match value {
            Value::Bool(b) => Ok(PropertyValue::Flag(*b)),
            Value::Number(n) => n.as_f64().map(PropertyValue::Number).ok_or_else(|| format!("{n} is not a number a value holds")),
            Value::String(t) => Ok(PropertyValue::Text(t.clone())),
            Value::Array(items) => {
                triple(items).map(PropertyValue::Triple).ok_or_else(|| format!("a list of {} items is not a value: {VALUE_FORMS}", items.len()))
            }
            Value::Object(fields) => {
                if let Some(Value::Array(items)) = fields.get("list") {
                    let list = items.iter().map(PropertyValue::from_json).collect::<Result<_, _>>()?;
                    return Ok(PropertyValue::List { list });
                }
                if let Some(Value::Object(entries)) = fields.get("map") {
                    let map = entries.iter().map(|(k, v)| Ok((k.clone(), PropertyValue::from_json(v)?))).collect::<Result<_, String>>()?;
                    return Ok(PropertyValue::Map { map });
                }
                Err(format!("an object without \"list\" or \"map\" is not a value: {VALUE_FORMS}"))
            }
            Value::Null => Err(format!("null is not a value: {VALUE_FORMS}")),
        }
    }

    /// A value of type `ty` in `shape` from JSON, as the scene keeps it (`{"list": [...]}`,
    /// `{"map": {...}}`) or as a script's description lists it (a plain array or object), with its
    /// text at most `text` bytes; else why not.
    pub fn read_as(value: &serde_json::Value, ty: PropertyType, shape: PropertyShape, text: usize) -> Result<PropertyValue, String> {
        let kept = PropertyValue::from_json(value);
        if let Ok(kept) = &kept
            && kept.fits_shape_within(ty, shape, text)
        {
            return Ok(kept.clone());
        }
        if let Some(described) = PropertyValue::from_described_within(value, ty, shape, text) {
            return Ok(described);
        }
        // Why not: of the value as kept when it reads so, else as a plain array or object.
        let plain = match shape {
            PropertyShape::Single => None,
            PropertyShape::List => value
                .as_array()
                .and_then(|items| Some(PropertyValue::List { list: items.iter().map(|v| PropertyValue::from_json(v).ok()).collect::<Option<_>>()? })),
            PropertyShape::Map(_) => value.as_object().and_then(|entries| {
                Some(PropertyValue::Map { map: entries.iter().map(|(k, v)| Some((k.clone(), PropertyValue::from_json(v).ok()?))).collect::<Option<_>>()? })
            }),
        };
        let why = |v: &PropertyValue| v.misfit(ty, shape, text).unwrap_or_else(|| "it does not fit".to_owned());
        Err(match (kept, plain) {
            (Ok(kept), _) => why(&kept),
            (Err(_), Some(plain)) => why(&plain),
            (Err(error), None) => error,
        })
    }

    /// Whether the value can be a property of type `ty`: the right shape, finite numbers, a whole
    /// number in 32 bits, colours from 0 to 1, text not too long.
    pub fn fits(&self, ty: PropertyType) -> bool {
        self.fits_within(ty, MAX_PROPERTY_TEXT)
    }

    /// As [`fits`](Self::fits), with text (not an object's name) of at most `text` bytes.
    pub fn fits_within(&self, ty: PropertyType, text: usize) -> bool {
        self.why_not(ty, text).is_none()
    }

    /// Why the value cannot be a property of type `ty` (with text of at most `text` bytes); `None`
    /// when it can.
    fn why_not(&self, ty: PropertyType, text: usize) -> Option<String> {
        let bytes = |t: &str, most: usize| (t.len() > most).then(|| format!("the text is {} bytes; the limit is {most}", t.len()));
        match (ty, self) {
            (PropertyType::Number, PropertyValue::Number(v)) => {
                (!(v.is_finite() && v.abs() <= f64::from(f32::MAX))).then(|| format!("{v} is not a finite number of 32 bits"))
            }
            (PropertyType::WholeNumber, PropertyValue::Number(v)) => (!(v.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(v)))
                .then(|| format!("{v} is not a whole number from {} to {}", i32::MIN, i32::MAX)),
            (PropertyType::TrueFalse, PropertyValue::Flag(_)) => None,
            (PropertyType::Vector, PropertyValue::Triple(v)) => (!v.iter().all(|n| n.is_finite())).then(|| "a vector's numbers are finite".to_owned()),
            (PropertyType::Color, PropertyValue::Triple(v)) => {
                (!v.iter().all(|n| (0.0..=1.0).contains(n))).then(|| "a colour's numbers are from 0 to 1".to_owned())
            }
            (PropertyType::Text | PropertyType::Object, PropertyValue::Text(t)) if t.contains('\0') => Some("the text holds a null character".to_owned()),
            (PropertyType::Text, PropertyValue::Text(t)) => bytes(t, text),
            (PropertyType::Object, PropertyValue::Text(t)) => bytes(t, MAX_PROPERTY_TEXT),
            (file, PropertyValue::Text(t)) if file.is_file() => {
                let lower = t.to_ascii_lowercase();
                let fits =
                    t.is_empty() || (t.len() <= MAX_PROPERTY_PATH && !t.contains('\0') && file.extensions().iter().any(|e| lower.ends_with(&format!(".{e}"))));
                (!fits).then(|| {
                    format!(
                        "a {} is the path of a .{} file of at most {MAX_PROPERTY_PATH} bytes, or empty for none",
                        file.label(),
                        file.extensions().join(" or .")
                    )
                })
            }
            (ty, PropertyValue::List { .. } | PropertyValue::Map { .. }) => Some(format!("a {} is one value, not a list or map", ty.label())),
            (ty, value) => Some(format!("{} is not a {}", value.kind_word(), ty.label())),
        }
    }

    /// What kind of value this is, in a word or two.
    fn kind_word(&self) -> &'static str {
        match self {
            PropertyValue::Flag(_) => "true/false",
            PropertyValue::Number(_) => "a number",
            PropertyValue::Triple(_) => "three numbers",
            PropertyValue::Text(_) => "text",
            PropertyValue::List { .. } => "a list",
            PropertyValue::Map { .. } => "a map",
        }
    }

    /// A value of type `ty` in `shape` as a script's description lists it: one value, or a list
    /// (a plain array) or map (a plain object) of them. `None` when it does not fit.
    pub fn from_described(value: &serde_json::Value, ty: PropertyType, shape: PropertyShape) -> Option<PropertyValue> {
        Self::from_described_within(value, ty, shape, MAX_PROPERTY_TEXT)
    }

    /// As [`from_described`](Self::from_described), with text of at most `text` bytes.
    pub fn from_described_within(value: &serde_json::Value, ty: PropertyType, shape: PropertyShape, text: usize) -> Option<PropertyValue> {
        let one = |v: &serde_json::Value| PropertyValue::from_json(v).ok().filter(|v| v.fits_within(ty, text));
        let made = match shape {
            PropertyShape::Single => one(value)?,
            PropertyShape::List => PropertyValue::List { list: value.as_array()?.iter().map(one).collect::<Option<_>>()? },
            PropertyShape::Map(_) => PropertyValue::Map { map: value.as_object()?.iter().map(|(k, v)| Some((k.clone(), one(v)?))).collect::<Option<_>>()? },
        };
        made.fits_shape_within(ty, shape, text).then_some(made)
    }

    /// Whether the value can be a property of type `ty` in `shape`: one value that
    /// [`fits`](Self::fits), or a list or map of at most [`MAX_PROPERTY_ITEMS`] of them (keys of at
    /// most [`MAX_PROPERTY_TEXT`] bytes).
    pub fn fits_shape(&self, ty: PropertyType, shape: PropertyShape) -> bool {
        self.fits_shape_within(ty, shape, MAX_PROPERTY_TEXT)
    }

    /// As [`fits_shape`](Self::fits_shape), with text (not keys or objects' names) of at most `text` bytes.
    pub fn fits_shape_within(&self, ty: PropertyType, shape: PropertyShape, text: usize) -> bool {
        self.misfit(ty, shape, text).is_none()
    }

    /// Why the value cannot be a property of type `ty` in `shape` (with text of at most `text`
    /// bytes), naming the item or key that does not fit; `None` when it can.
    pub fn misfit(&self, ty: PropertyType, shape: PropertyShape, text: usize) -> Option<String> {
        let many = |n: usize| (n > MAX_PROPERTY_ITEMS).then(|| format!("it holds {n} items; the most is {MAX_PROPERTY_ITEMS}"));
        match (shape, self) {
            (PropertyShape::Single, value) => value.why_not(ty, text),
            (PropertyShape::List, PropertyValue::List { list }) => {
                many(list.len()).or_else(|| list.iter().enumerate().find_map(|(i, v)| Some(format!("item {i}: {}", v.why_not(ty, text)?))))
            }
            (PropertyShape::Map(key), PropertyValue::Map { map }) => many(map.len()).or_else(|| {
                // A long key is shown by its start.
                let shown = |k: &str| k.chars().take(40).collect::<String>();
                map.iter().find_map(|(k, v)| {
                    if !key.fits_key(k) {
                        return Some(format!("the key {:?} is not a key of type {}", shown(k), key.label()));
                    }
                    Some(format!("the value under {:?}: {}", shown(k), v.why_not(ty, text)?))
                })
            }),
            (PropertyShape::List, _) => Some(format!("{} is not a list: a list is written {{\"list\": [values]}}", self.kind_word())),
            (PropertyShape::Map(_), _) => Some(format!("{} is not a map: a map is written {{\"map\": {{key: value}}}}", self.kind_word())),
        }
    }

    /// The type a value of this shape has when no script declares it: a number, true/false, a
    /// vector or text.
    pub fn shape_type(&self) -> PropertyType {
        match self {
            PropertyValue::Flag(_) => PropertyType::TrueFalse,
            PropertyValue::Number(_) => PropertyType::Number,
            PropertyValue::Triple(_) => PropertyType::Vector,
            PropertyValue::Text(_) => PropertyType::Text,
            PropertyValue::List { list } => list.first().map_or(PropertyType::Number, PropertyValue::shape_type),
            PropertyValue::Map { map } => map.values().next().map_or(PropertyType::Number, PropertyValue::shape_type),
        }
    }

    /// The value as one number: a number, a whole number, or 1 and 0 for true and false.
    pub fn number(&self) -> Option<f32> {
        match self {
            PropertyValue::Number(v) => Some(*v as f32),
            PropertyValue::Flag(b) => Some(f32::from(u8::from(*b))),
            _ => None,
        }
    }

    /// The value as three numbers, as Get Component reads fields: one number in the first place,
    /// or a vector or colour.
    pub fn numbers(&self) -> Option<[f32; 3]> {
        match self {
            PropertyValue::Triple(v) => Some(*v),
            other => other.number().map(|n| [n, 0.0, 0.0]),
        }
    }

    pub fn text(&self) -> Option<&str> {
        if let PropertyValue::Text(t) = self { Some(t) } else { None }
    }

    /// A value of type `ty` from three numbers, as Set Component writes fields; `None` for text.
    pub fn from_numbers(ty: PropertyType, [x, y, z]: [f32; 3]) -> Option<PropertyValue> {
        let value = match ty {
            PropertyType::Number => PropertyValue::Number(f64::from(x)),
            PropertyType::WholeNumber => PropertyValue::Number(f64::from(x).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX))),
            PropertyType::TrueFalse => PropertyValue::Flag(x != 0.0),
            PropertyType::Vector => PropertyValue::Triple([x, y, z]),
            PropertyType::Color => PropertyValue::Triple([x, y, z].map(|c| c.clamp(0.0, 1.0))),
            PropertyType::Text | PropertyType::Object | PropertyType::Prefab | PropertyType::Sound | PropertyType::Material | PropertyType::Data => {
                return None;
            }
        };
        value.fits(ty).then_some(value)
    }
}

/// A property a script declares: its name, type and default (a list or map is one of its type's values in that shape).
#[derive(Clone, Debug, PartialEq)]
pub struct DeclaredProperty {
    pub name: String,
    pub ty: PropertyType,
    pub shape: PropertyShape,
    pub default: PropertyValue,
}

impl DeclaredProperty {
    /// Whether `value` can be this property's: its type, in its shape.
    pub fn accepts(&self, value: &PropertyValue) -> bool {
        value.fits_shape(self.ty, self.shape)
    }
}

/// One WebAssembly script on an object; see `docs/script-abi.md`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptRef {
    /// Path to the `.wasm` module or `.bscript` visual script, relative to the project folder (or the scene file's folder outside a project).
    pub module: String,
    /// Property values changed from the script's declared defaults. Each must fit the type the script
    /// declares; one that does not is ignored when the script runs.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, PropertyValue>,
}

impl ScriptRef {
    /// Display name: the module's file name without `.wasm`, in title case (`spinner.wasm` -> `Spinner`).
    pub fn display_name(&self) -> String {
        let file = self.module.rsplit(['/', '\\']).next().unwrap_or(&self.module);
        // Any script file: `.wasm` modules and `.bscript` visual scripts.
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        stem.split(['_', '-', ' '])
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut chars = w.chars();
                chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The scripts on an object, in the order they run. The inspector shows each one as its own
/// component, named after its module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Scripts(pub Vec<ScriptRef>);

/// Most scripts one object may carry.
pub const MAX_SCRIPTS: usize = 64;

impl SceneComponent for Scripts {
    const NAME: &'static str = "scripts";
    const LABEL: &'static str = "Scripts";
    const REMOVABLE: bool = true;
    const LISTED: bool = false;

    fn validate(&self) -> Result<(), String> {
        if self.0.len() > MAX_SCRIPTS {
            return Err(format!("an object may carry at most {MAX_SCRIPTS} scripts"));
        }
        for script in &self.0 {
            if script.module.is_empty() || script.module.contains('\0') {
                return Err("a script needs a module path without NUL characters".to_owned());
            }
            if !script.properties.values().all(fits_some_property) {
                return Err(format!(
                    "a script property must be a finite number, true or false, three finite numbers, text up to 1024 bytes, or a list or map of at most {MAX_PROPERTY_ITEMS} of one of them"
                ));
            }
        }
        Ok(())
    }
}

/// Whether a script property's value fits some type and shape a script may declare.
pub fn fits_some_property(value: &PropertyValue) -> bool {
    PropertyType::ALL.iter().any(|ty| PropertyShape::all().any(|shape| value.fits_shape(*ty, shape)))
}

fn finite<'a>(what: &str, mut values: impl Iterator<Item = &'a f32>) -> Result<(), String> {
    if values.all(|v| v.is_finite()) { Ok(()) } else { Err(format!("{what} values must be finite numbers")) }
}

fn unit_range(what: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| (0.0..=1.0).contains(v)) { Ok(()) } else { Err(format!("{what} values must be between 0 and 1")) }
}

/// Marks an object as a placed copy of a prefab file. The object and its children came from
/// the file; Apply writes them back to it, Revert reads them again. A model file placed as objects
/// is linked the same way, one object for each of its nodes, but is only read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prefab {
    /// The `.bprefab` file, or the model (`.glb`, `.gltf`) placed as objects, relative to the
    /// project folder (or the scene's folder outside a project).
    pub source: String,
    /// What this copy changed and keeps when it is updated from the file: `"<index>/<component>"`,
    /// where index counts the copy's objects in hierarchy order (the copy itself is 0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<String>,
}

/// Most overrides one prefab copy keeps.
pub const MAX_PREFAB_OVERRIDES: usize = 1000;

impl Prefab {
    /// A link to `source` with no overrides.
    pub fn new(source: impl Into<String>) -> Self {
        Self { source: source.into(), overrides: Vec::new() }
    }

    /// The object index and component name of each override.
    pub fn parsed_overrides(&self) -> impl Iterator<Item = (usize, &str)> {
        self.overrides.iter().filter_map(|o| o.split_once('/')).filter_map(|(i, c)| Some((i.parse().ok()?, c)))
    }
}

impl SceneComponent for Prefab {
    const NAME: &'static str = "prefab";
    const LABEL: &'static str = "Prefab";
    const REMOVABLE: bool = true;
    const LISTED: bool = false;

    fn validate(&self) -> Result<(), String> {
        // A prefab file, or a model file placed as objects.
        let kind = std::path::Path::new(&self.source).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        if self.source.is_empty() || self.source.len() > 512 || !matches!(kind.as_deref(), Some("bprefab" | "glb" | "gltf")) {
            return Err("source must be the path of a .bprefab, .glb or .gltf file (at most 512 characters)".to_owned());
        }
        let well_formed = |o: &String| {
            o.len() <= 80
                && o.split_once('/').is_some_and(|(i, c)| i.parse::<usize>().is_ok() && !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric()))
        };
        if self.overrides.len() > MAX_PREFAB_OVERRIDES || !self.overrides.iter().all(well_formed) {
            return Err(format!("overrides must be at most {MAX_PREFAB_OVERRIDES} entries like \"2/mesh\""));
        }
        Ok(())
    }
}

/// How a body moves in play mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    /// Moved by gravity, collisions and impulses.
    #[default]
    Dynamic,
    /// Moved only by its transform (scripts, animation); pushes dynamic bodies.
    Kinematic,
    /// Never moves.
    Static,
}

/// Makes the object a physics body in play mode. Its Collider gives it a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RigidBody {
    pub kind: BodyKind,
    /// Kilograms, more than 0.
    pub mass: f32,
    /// How strongly gravity pulls it: 1 normal, 0 floating, negative upwards.
    pub gravity_scale: f32,
    /// Keeps it upright: collisions move it but do not turn it.
    pub lock_rotation: bool,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self { kind: BodyKind::Dynamic, mass: 1.0, gravity_scale: 1.0, lock_rotation: false }
    }
}

impl SceneComponent for RigidBody {
    const NAME: &'static str = "rigidBody";
    const LABEL: &'static str = "Rigid Body";
    const MENU: &'static str = "Physics 3D/Rigid Body";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !(self.mass.is_finite() && self.mass > 0.0 && self.mass <= 1.0e6) {
            return Err("mass must be more than 0 and at most 1000000".to_owned());
        }
        if !(self.gravity_scale.is_finite() && (-100.0..=100.0).contains(&self.gravity_scale)) {
            return Err("gravityScale must be between -100 and 100".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "kind" { &["dynamic", "kinematic", "static"] } else { &[] }
    }
}

/// A collider's shape, in the object's own space before its scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColliderShape {
    /// `size` is the box's width, height and depth.
    #[default]
    Box,
    /// `size[0]` is the diameter.
    Sphere,
    /// Upright: `size[0]` is the diameter, `size[1]` the whole height.
    Capsule,
    /// A model's triangles as they are (`model`, else the object's own Mesh's model); `size` is not
    /// used. For things that stay still: a moving body is better with `Convex`.
    Mesh,
    /// The smallest convex shape around a model's points, which a moving body can have.
    Convex,
    /// A flat rectangle without thickness, across the object's own axes that `plane` names (`size`
    /// along those two; the third is not used). It turns with the object.
    Plane,
}

/// Which of the object's own planes a Plane collider lies in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaneAxes {
    /// Across X and Z, facing up its Y: a floor.
    #[default]
    Xz,
    /// Across X and Y, facing along its Z: a wall seen from the front.
    Xy,
    /// Across Y and Z, facing along its X: a wall seen from the side.
    Yz,
}

impl PlaneAxes {
    /// The axis the plane faces along (0 X, 1 Y, 2 Z), which it has no size along.
    pub fn normal(self) -> usize {
        match self {
            Self::Xz => 1,
            Self::Xy => 2,
            Self::Yz => 0,
        }
    }
}

impl ColliderShape {
    /// Whether the shape is a model's rather than one `size` gives.
    pub fn from_model(self) -> bool {
        matches!(self, Self::Mesh | Self::Convex)
    }
}

impl Collider {
    /// The box the shape fills, in the object's own space before its scale: `size`, but none
    /// along a plane's facing axis.
    pub fn extent(&self) -> [f32; 3] {
        let mut size = self.size;
        if self.shape == ColliderShape::Plane {
            size[self.plane.normal()] = 0.0;
        }
        size
    }

    /// The model file a Mesh or Convex collider takes its shape from: its own `model`, else the
    /// object's Mesh's; `None` for the other shapes or when there is no model.
    pub fn model_path<'a>(&'a self, mesh: Option<&'a Mesh>) -> Option<&'a str> {
        if !self.shape.from_model() {
            return None;
        }
        let path = if self.model.is_empty() { mesh.map_or("", |m| m.model.as_str()) } else { self.model.as_str() };
        (!path.is_empty()).then_some(path)
    }

    /// The node of [`model_path`](Self::model_path)'s model the shape comes from: its own `node`
    /// with its own model, the Mesh's node when it takes the Mesh's model (a model placed as
    /// objects), else none (the whole model).
    pub fn model_node<'a>(&'a self, mesh: Option<&'a Mesh>) -> &'a str {
        if !self.shape.from_model() {
            return "";
        }
        match mesh {
            _ if !self.model.is_empty() => &self.node,
            Some(mesh) => &mesh.node,
            None => "",
        }
    }

    /// The key a model shape is kept under: its kind and file ("convex:…" or "mesh:…", and
    /// "#node" for one node), as physics and scripts look shapes up; `None` as for
    /// [`model_path`](Self::model_path).
    pub fn model_key(&self, mesh: Option<&Mesh>) -> Option<String> {
        let kind = if self.shape == ColliderShape::Convex { "convex" } else { "mesh" };
        let node = self.model_node(mesh);
        self.model_path(mesh).map(|path| if node.is_empty() { format!("{kind}:{path}") } else { format!("{kind}:{path}#{node}") })
    }
}

/// The shape physics uses for the object: what it collides with, or, as a trigger, what it notices
/// entering and leaving it. Without a Rigid Body the object is a static obstacle.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Collider {
    pub shape: ColliderShape,
    pub size: [f32; 3],
    /// Where the shape's centre is, in the object's own space before its scale.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Which of the object's planes a Plane collider lies in; written only for that shape.
    #[serde(default)]
    pub plane: PlaneAxes,
    /// 0 slippery to 1 grippy (up to 10).
    pub friction: f32,
    /// Bounciness: 0 none, 1 keeps all its speed.
    pub restitution: f32,
    /// Notices other colliders passing through instead of blocking them.
    pub trigger: bool,
    /// The model (`.glb`, `.gltf`, `.obj`, relative to the project folder) the `mesh` and `convex`
    /// shapes take their triangles from; empty for the object's own Mesh's model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// With `model`: the one node of it the shape comes from, by its name in the file (a collider
    /// node of a model placed as objects); empty for the whole model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node: String,
}

impl Default for Collider {
    fn default() -> Self {
        Self {
            shape: ColliderShape::Box,
            size: [1.0, 1.0, 1.0],
            offset: [0.0; 3],
            plane: PlaneAxes::Xz,
            friction: 0.5,
            restitution: 0.0,
            trigger: false,
            model: String::new(),
            node: String::new(),
        }
    }
}

/// A collider is written with the fields its shape uses: `plane` only for a Plane, `model` only
/// when one is named.
impl Serialize for Collider {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Written<'a> {
            shape: ColliderShape,
            size: [f32; 3],
            offset: [f32; 3],
            #[serde(skip_serializing_if = "Option::is_none")]
            plane: Option<PlaneAxes>,
            friction: f32,
            restitution: f32,
            trigger: bool,
            #[serde(skip_serializing_if = "str::is_empty")]
            model: &'a str,
            #[serde(skip_serializing_if = "str::is_empty")]
            node: &'a str,
        }
        Written {
            shape: self.shape,
            size: self.size,
            offset: self.offset,
            plane: (self.shape == ColliderShape::Plane).then_some(self.plane),
            friction: self.friction,
            restitution: self.restitution,
            trigger: self.trigger,
            model: &self.model,
            node: &self.node,
        }
        .serialize(serializer)
    }
}

impl SceneComponent for Collider {
    const NAME: &'static str = "collider";
    const LABEL: &'static str = "Collider";
    const MENU: &'static str = "Physics 3D/Collider";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("model", &self.model, MODEL_FILES)?;
        if self.node.chars().count() > MAX_NODE_NAME {
            return Err(format!("node is a name of at most {MAX_NODE_NAME} characters"));
        }
        collider_values(&self.size, &self.offset, self.friction, self.restitution)
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "shape" => &["box", "sphere", "capsule", "mesh", "convex", "plane"],
            "plane" => &["xz", "xy", "yz"],
            _ => &[],
        }
    }
}

/// Checks what every collider has: its size, where its centre is, its friction and bounciness.
fn collider_values(size: &[f32], offset: &[f32], friction: f32, restitution: f32) -> Result<(), String> {
    if !size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= MAX_COLLIDER_SIZE) {
        return Err("size values must be more than 0 and at most 10000".to_owned());
    }
    if !offset.iter().all(|o| o.is_finite() && o.abs() <= MAX_COLLIDER_SIZE) {
        return Err("offset values must be between -10000 and 10000".to_owned());
    }
    if !(friction.is_finite() && (0.0..=10.0).contains(&friction)) {
        return Err("friction must be between 0 and 10".to_owned());
    }
    unit_range("restitution", &[restitution])
}

/// Largest size, and farthest offset either way, a collider may have.
pub const MAX_COLLIDER_SIZE: f32 = 10_000.0;

/// Makes the object a 2D physics body in play mode: it moves along X and Y and turns about Z, and
/// meets only other 2D bodies, whatever their Z (Z only orders the drawing). Its Collider 2D gives
/// it a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RigidBody2d {
    pub kind: BodyKind,
    /// Kilograms, more than 0.
    pub mass: f32,
    /// How strongly gravity pulls it: 1 normal, 0 floating, negative upwards.
    pub gravity_scale: f32,
    /// Keeps it upright: collisions move it but do not turn it.
    pub lock_rotation: bool,
}

impl Default for RigidBody2d {
    fn default() -> Self {
        Self { kind: BodyKind::Dynamic, mass: 1.0, gravity_scale: 1.0, lock_rotation: false }
    }
}

impl SceneComponent for RigidBody2d {
    const NAME: &'static str = "rigidBody2d";
    const LABEL: &'static str = "Rigid Body 2D";
    const MENU: &'static str = "Physics 2D/Rigid Body 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        RigidBody { kind: self.kind, mass: self.mass, gravity_scale: self.gravity_scale, lock_rotation: self.lock_rotation }.validate()
    }

    fn options(field: &str) -> &'static [&'static str] {
        RigidBody::options(field)
    }
}

/// A 2D collider's shape, in the object's X and Y before its scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColliderShape2d {
    /// `size` is the box's width and height.
    #[default]
    Box,
    /// `size[0]` is the diameter.
    Circle,
    /// Upright: `size[0]` is the width, `size[1]` the whole height.
    Capsule,
    /// The outline `points` give, in order; it may not bend inward.
    Polygon,
}

/// Most points a polygon collider has.
pub const MAX_POLYGON_POINTS: usize = 16;

/// The 2D shape physics uses for the object: what it collides with, or, as a trigger, what it
/// notices entering and leaving it. Without a Rigid Body 2D the object is a static obstacle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Collider2d {
    pub shape: ColliderShape2d,
    pub size: [f32; 2],
    /// Where the shape's centre is, in the object's own X and Y before its scale.
    pub offset: [f32; 2],
    /// The polygon's corners, in the object's own X and Y around the offset; other shapes leave
    /// them out.
    pub points: Vec<[f32; 2]>,
    /// 0 slippery to 1 grippy (up to 10).
    pub friction: f32,
    /// Bounciness: 0 none, 1 keeps all its speed.
    pub restitution: f32,
    /// Notices other colliders passing through instead of blocking them.
    pub trigger: bool,
    /// Solid from one side only (version 57): bodies and characters coming from the other side pass
    /// through it, and land on it from the solid side, as on a ledge jumped onto from below.
    #[serde(default)]
    pub one_way: bool,
    /// With One Way, which way the solid side faces: degrees turned counter-clockwise from the
    /// object's own up (its Y); 0 is its top.
    #[serde(default)]
    pub one_way_angle: f32,
}

impl Default for Collider2d {
    fn default() -> Self {
        Self {
            shape: ColliderShape2d::Box,
            size: [1.0, 1.0],
            offset: [0.0; 2],
            points: vec![[-0.5, -0.5], [0.5, -0.5], [0.0, 0.5]],
            friction: 0.5,
            restitution: 0.0,
            trigger: false,
            one_way: false,
            one_way_angle: 0.0,
        }
    }
}

/// Corners a circle's outline has, and each round end of a capsule's.
const ROUND_CORNERS: usize = 16;

impl Collider2d {
    /// The shape's outline in the object's own X and Y before its scale (its offset included),
    /// counter-clockwise: a circle and a capsule's ends are many-sided.
    pub fn outline(&self) -> Vec<[f64; 2]> {
        let [w, h] = self.size.map(f64::from);
        let [ox, oy] = self.offset.map(f64::from);
        let arc = |cx: f64, cy: f64, radius: f64, from: f64, corners: usize| -> Vec<[f64; 2]> {
            (0..=corners)
                .map(|i| {
                    let angle = from + std::f64::consts::PI * i as f64 / corners as f64;
                    [cx + radius * angle.cos(), cy + radius * angle.sin()]
                })
                .collect()
        };
        let local = match self.shape {
            ColliderShape2d::Box => vec![[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]],
            ColliderShape2d::Circle => {
                let mut round = arc(0.0, 0.0, w / 2.0, 0.0, ROUND_CORNERS / 2);
                round.pop();
                round.extend(arc(0.0, 0.0, w / 2.0, std::f64::consts::PI, ROUND_CORNERS / 2));
                round.pop();
                round
            }
            ColliderShape2d::Capsule => {
                let radius = w / 2.0;
                let half = (h / 2.0 - radius).max(0.0);
                let mut round = arc(0.0, half, radius, 0.0, ROUND_CORNERS / 2);
                round.extend(arc(0.0, -half, radius, std::f64::consts::PI, ROUND_CORNERS / 2));
                round
            }
            ColliderShape2d::Polygon => convex_outline(&self.points).unwrap_or_default(),
        };
        local.into_iter().map(|[x, y]| [x + ox, y + oy]).collect()
    }

    /// The way a one-way collider's solid side faces, in the object's own X and Y, at unit length.
    pub fn solid_side(&self) -> [f64; 2] {
        let (sin, cos) = f64::from(self.one_way_angle).to_radians().sin_cos();
        [-sin, cos]
    }
}

impl SceneComponent for Collider2d {
    const NAME: &'static str = "collider2d";
    const LABEL: &'static str = "Collider 2D";
    const MENU: &'static str = "Physics 2D/Collider 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        collider_values(&self.size, &self.offset, self.friction, self.restitution)?;
        if self.points.len() > MAX_POLYGON_POINTS || !self.points.iter().flatten().all(|v| v.is_finite() && v.abs() <= MAX_COLLIDER_SIZE) {
            return Err(format!("points must be at most {MAX_POLYGON_POINTS} corners, each between -10000 and 10000"));
        }
        if self.shape == ColliderShape2d::Polygon && convex_outline(&self.points).is_none() {
            return Err("a polygon's points must be at least 3 corners in order around an outline that does not bend inward".to_owned());
        }
        if !(self.one_way_angle.is_finite() && self.one_way_angle.abs() <= 360.0) {
            return Err("oneWayAngle must be between -360 and 360 degrees".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "shape" { &["box", "circle", "capsule", "polygon"] } else { &[] }
    }
}

/// The corners of an outline that does not bend inward, counter-clockwise, without corners that lie
/// on a straight edge or repeat; `None` when there are fewer than 3, it bends inward, crosses
/// itself or has no area.
pub fn convex_outline(points: &[[f32; 2]]) -> Option<Vec<[f64; 2]>> {
    let mut corners: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for p in points {
        let p = [f64::from(p[0]), f64::from(p[1])];
        if corners.last() != Some(&p) {
            corners.push(p);
        }
    }
    while corners.len() > 1 && corners.first() == corners.last() {
        corners.pop();
    }
    let n = corners.len();
    if n < 3 {
        return None;
    }
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    let area: f64 = (0..n).map(|i| corners[i][0] * corners[(i + 1) % n][1] - corners[(i + 1) % n][0] * corners[i][1]).sum::<f64>() * 0.5;
    if area.abs() < 1e-9 {
        return None;
    }
    if area < 0.0 {
        corners.reverse();
    }
    // Every turn goes the same way (straight runs are dropped), and the outline goes round once.
    let mut kept = Vec::with_capacity(n);
    let mut turned = 0.0;
    for i in 0..n {
        let (a, b, c) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let turn = cross(a, b, c);
        if turn < -1e-12 {
            return None;
        }
        if turn > 1e-12 {
            kept.push(b);
        }
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        turned += (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
    }
    ((turned - std::f64::consts::TAU).abs() < 1e-6 && kept.len() >= 3).then_some(kept)
}

/// A box in the world whose post-processing blends over the camera's or the scene's own while the
/// camera is inside it, fading in over Fade Distance as the camera comes near. Where areas
/// overlap, the higher priority blends last, over the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectsArea {
    /// A post-processing asset (`.bpost`), relative to the project folder; empty for none.
    pub post_processing: String,
    /// The box's width, height and depth, in the object's own space before its scale.
    pub size: [f32; 3],
    /// How far outside the box, in world units, the effects start to fade in; 0 for a sharp edge.
    pub fade_distance: f32,
    /// How much of the effects applies inside, 0 to 1.
    pub strength: f32,
    /// Higher blends over lower where areas overlap.
    pub priority: i32,
}

impl Default for EffectsArea {
    fn default() -> Self {
        Self { post_processing: String::new(), size: [10.0, 10.0, 10.0], fade_distance: 2.0, strength: 1.0, priority: 0 }
    }
}

/// Farthest an Effects Area's priority goes from 0, either way.
pub const MAX_AREA_PRIORITY: i32 = 1000;

impl SceneComponent for EffectsArea {
    const NAME: &'static str = "effectsArea";
    const LABEL: &'static str = "Effects Area";
    const MENU: &'static str = "Rendering/Effects Area";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        crate::lighting::file_path("postProcessing", &self.post_processing, crate::post::EXTENSION)?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1.0e6) {
            return Err("size values must be more than 0 and at most 1000000".to_owned());
        }
        if !(self.fade_distance.is_finite() && (0.0..=1.0e5).contains(&self.fade_distance)) {
            return Err("fade distance must be between 0 and 100000".to_owned());
        }
        unit_range("strength", &[self.strength])?;
        if self.priority.abs() > MAX_AREA_PRIORITY {
            return Err(format!("priority must be between -{MAX_AREA_PRIORITY} and {MAX_AREA_PRIORITY}"));
        }
        Ok(())
    }
}

/// A box in the world whose light from all around (the sky, and light bounced off the scene's
/// shapes) is worked out ahead by Bake Light and kept in a file: shapes inside it, still or moving,
/// are lit by it in place of the sky's even light, so a room is darker than the open, and a red
/// wall tints what stands beside it. Lights still light and shadow as they do; baking again takes
/// in what moved since.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BakedLightArea {
    /// The box's width, height and depth, in the object's own space before its scale.
    pub size: [f32; 3],
    /// World units between the points the light is baked at; at most 64 along each side.
    pub spacing: f32,
    /// How many times light bounces off shapes, 1 to 4.
    pub bounces: u32,
    /// Directions each point looks in, 16 to 1024: more is smoother and takes longer.
    pub rays: u32,
    /// The baked light (`.bbake`), relative to the project folder; Bake Light writes it. Empty
    /// until baked.
    pub baked: String,
    /// Texels of a light map a world unit along the surfaces of the still shapes inside the box,
    /// 0 to 32: their light is baked a texel at a time too, for sharper shadows of the sky on large
    /// surfaces than the points give. 0 bakes none (and is what areas made before it have).
    #[serde(default)]
    pub light_map_detail: f32,
}

impl Default for BakedLightArea {
    fn default() -> Self {
        Self { size: [10.0, 4.0, 10.0], spacing: 1.0, bounces: 2, rays: 128, baked: String::new(), light_map_detail: 4.0 }
    }
}

impl BakedLightArea {
    /// Points along each side of the box for a box `size` world units big: one every `spacing`, at
    /// most [`crate::baked::MAX_POINTS`] a side and [`crate::baked::MAX_TOTAL`] in all.
    pub fn counts(&self, size: [f32; 3]) -> [u32; 3] {
        let along = |s: f32, spacing: f32| ((s.abs() / spacing.max(1e-3)).ceil().min(1.0e6) as u32).clamp(1, crate::baked::MAX_POINTS);
        let mut counts = size.map(|s| along(s, self.spacing));
        let total = counts.iter().map(|c| f64::from(*c)).product::<f64>();
        if total > crate::baked::MAX_TOTAL as f64 {
            // Fewer along every side alike.
            let shrink = (crate::baked::MAX_TOTAL as f64 / total).cbrt();
            counts = counts.map(|c| ((f64::from(c) * shrink).floor() as u32).max(1));
        }
        counts
    }
}

impl SceneComponent for BakedLightArea {
    const NAME: &'static str = "bakedLightArea";
    const LABEL: &'static str = "Baked Light Area";
    const MENU: &'static str = "Rendering/Baked Light Area";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        crate::lighting::file_path("baked", &self.baked, crate::baked::EXTENSION)?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1.0e5) {
            return Err("size values must be more than 0 and at most 100000".to_owned());
        }
        if !(self.spacing.is_finite() && (0.05..=1000.0).contains(&self.spacing)) {
            return Err("spacing must be between 0.05 and 1000".to_owned());
        }
        if !(1..=4).contains(&self.bounces) {
            return Err("bounces must be between 1 and 4".to_owned());
        }
        if !(16..=1024).contains(&self.rays) {
            return Err("rays must be between 16 and 1024".to_owned());
        }
        if !(self.light_map_detail.is_finite() && (0.0..=32.0).contains(&self.light_map_detail)) {
            return Err("lightMapDetail must be between 0 and 32".to_owned());
        }
        Ok(())
    }
}

/// An image laid onto the surfaces inside a box, as a projector would shine it: marks, dirt, signs.
/// It is cast along the object's forward (-Z) axis, its top toward +Y, onto every still shape the
/// box holds; surfaces turned away from it are left out and those it meets at a slant fade. The
/// image's colour takes the light where it lands, and its alpha lets the surface show through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decal {
    /// A PNG or JPEG image, relative to the project folder; empty for the colour alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// Linear RGBA, each 0 to 1; it tints the image, and its alpha fades the whole decal.
    pub color: [f32; 4],
    /// The image's width and height, and how deep the box reaches along the axis it is cast on, in
    /// the object's own space before its scale.
    pub size: [f32; 3],
    /// How rough the decal's surface is, 0 (glossy) to 1 (matte).
    pub roughness: f32,
}

impl Default for Decal {
    fn default() -> Self {
        Self { image: String::new(), color: [1.0, 1.0, 1.0, 1.0], size: [1.0, 1.0, 1.0], roughness: 0.8 }
    }
}

impl SceneComponent for Decal {
    const NAME: &'static str = "decal";
    const LABEL: &'static str = "Decal";
    const MENU: &'static str = "Rendering/Decal";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("image", &self.image, &["png", "jpg", "jpeg"])?;
        unit_range("color", &self.color)?;
        unit_range("roughness", &[self.roughness])?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1.0e4) {
            return Err("size values must be more than 0 and at most 10000".to_owned());
        }
        Ok(())
    }
}

/// When a Reflection Volume draws the scene around it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReflectionUpdate {
    /// When the scene opens, when it is edited (not while it plays), when the volume changes, and
    /// when `render.reflections.capture` asks.
    #[default]
    Once,
    /// Every frame: moving things show in the reflections, at the cost of drawing the scene six
    /// times more each frame.
    EveryFrame,
}

impl ReflectionUpdate {
    pub const NAMES: &'static [&'static str] = &["once", "everyFrame"];
}

/// A box in the world whose shiny surfaces reflect the shapes around them, not only the sky: from
/// the box's centre the scene is drawn into six pictures, one each way, and surfaces inside the box
/// reflect them, each reflection put where the box's walls say the thing it shows stands. Rougher
/// surfaces reflect blurred copies. Within Blend Distance of the box's sides the reflection fades
/// into what is outside it; where volumes overlap, the smaller one's reflection is in front.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflectionVolume {
    /// The box's width, height and depth, in the object's own space before its scale.
    pub size: [f32; 3],
    /// How far inside the box's sides, in world units, its reflection fades out; 0 for a sharp edge.
    pub blend_distance: f32,
    /// How bright the reflection is, 0 to 4; 1 as drawn.
    pub intensity: f32,
    /// Pixels along each side of the six pictures, 16 to 1024: more is sharper and takes more memory.
    pub resolution: u32,
    /// When the pictures are drawn again.
    pub update: ReflectionUpdate,
}

impl Default for ReflectionVolume {
    fn default() -> Self {
        Self { size: [10.0, 5.0, 10.0], blend_distance: 1.0, intensity: 1.0, resolution: 128, update: ReflectionUpdate::Once }
    }
}

/// Fewest and most pixels along each side of a Reflection Volume's pictures.
pub const REFLECTION_RESOLUTIONS: std::ops::RangeInclusive<u32> = 16..=1024;

impl SceneComponent for ReflectionVolume {
    const NAME: &'static str = "reflectionVolume";
    const LABEL: &'static str = "Reflection Volume";
    const MENU: &'static str = "Rendering/Reflection Volume";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1.0e5) {
            return Err("size values must be more than 0 and at most 100000".to_owned());
        }
        if !(self.blend_distance.is_finite() && (0.0..=1.0e5).contains(&self.blend_distance)) {
            return Err("blend distance must be between 0 and 100000".to_owned());
        }
        if !(self.intensity.is_finite() && (0.0..=4.0).contains(&self.intensity)) {
            return Err("intensity must be between 0 and 4".to_owned());
        }
        if !REFLECTION_RESOLUTIONS.contains(&self.resolution) {
            return Err(format!("resolution must be between {} and {}", REFLECTION_RESOLUTIONS.start(), REFLECTION_RESOLUTIONS.end()));
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "update" { ReflectionUpdate::NAMES } else { &[] }
    }
}

/// Makes the object's own shape a flat mirror (a mirror on a wall, still water, a polished floor):
/// each frame the scene is drawn again, seen from the camera mirrored in the shape's flat side and
/// cut off at it, so nothing behind the mirror shows, into a picture the shape shows as its
/// reflection. For flat shapes only: the mirror lies on the side of the shape's box across its
/// thinnest axis (up for a Plane or a flattened Cube, forward for a Quad), the side facing the
/// camera, and a shape that is not flat reflects as if it were that side. How much the shape shows
/// of it is its material's, as with any reflection: smooth metal all of it, water and polished
/// floors more at grazing angles; rougher shapes show it blurred. Up to [`MAX_FLAT_MIRRORS`] are
/// drawn a frame, those the camera sees nearest it; the mirror's picture shows no other mirror.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FlatMirror {
    /// The mirror's picture's size as a share of the view's along each side, 0.1 to 1: less is
    /// blurrier and quicker.
    pub resolution_scale: f32,
    /// How bright the reflection is, 0 to 4; 1 as drawn.
    pub intensity: f32,
    /// How far the shape's own normals (a normal map's ripples) bend the reflection, 0 to 1.
    pub distortion: f32,
}

impl Default for FlatMirror {
    fn default() -> Self {
        Self { resolution_scale: 0.5, intensity: 1.0, distortion: 0.1 }
    }
}

/// Most Flat Mirrors drawn in one frame.
pub const MAX_FLAT_MIRRORS: usize = 2;

impl SceneComponent for FlatMirror {
    const NAME: &'static str = "flatMirror";
    const LABEL: &'static str = "Flat Mirror";
    const MENU: &'static str = "Rendering/Flat Mirror";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !(self.resolution_scale.is_finite() && (0.1..=1.0).contains(&self.resolution_scale)) {
            return Err("resolution scale must be between 0.1 and 1".to_owned());
        }
        if !(self.intensity.is_finite() && (0.0..=4.0).contains(&self.intensity)) {
            return Err("intensity must be between 0 and 4".to_owned());
        }
        unit_range("distortion", &[self.distortion])
    }
}

/// The file extensions an Audio Source's clip may have.
pub const SOUND_EXTENSIONS: &[&str] = &["wav", "ogg", "flac", "mp3", "aif", "aiff", "opus", "m4a", "aac"];

/// Plays one of the animations of the object's model (its Mesh's glTF model): its parts and skin
/// move as the animation says, from when the view's clock starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelAnimation {
    /// The animation's name in the model; empty for its first.
    pub animation: String,
    pub playing: bool,
    /// Starts over at its end; otherwise it stays at its last moment.
    pub looping: bool,
    /// 1 as made; 0.5 half as fast.
    pub speed: f32,
    /// Animation states (`.banim`, relative to the project folder) the object runs in play mode in
    /// place of playing `animation` alone; empty for none (version 26).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub states: String,
    /// In play mode the root joint's movement along the ground moves the object, and the joint is
    /// drawn in place: root motion (version 26).
    #[serde(default)]
    pub root_motion: bool,
    /// The joint root motion follows, by name; empty for the first joint the clips move.
    #[serde(default)]
    pub root_joint: String,
    /// Moments the clips mark: each becomes a script event on the object when its clip plays past
    /// it (version 26).
    #[serde(default)]
    pub events: Vec<ClipMark>,
    /// Other models (glTF files relative to the project folder) whose clips this model plays too,
    /// by its joints' names: models made on the same skeleton share their clips (version 66). A
    /// clip of a name the model has itself stays its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips_from: Vec<String>,
}

/// Most models one Model Animation takes clips from.
pub const MAX_CLIPS_FROM: usize = 16;

/// A moment of a clip that becomes a script event (a footstep).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipMark {
    /// The clip, by name.
    pub clip: String,
    /// Seconds from the clip's start.
    pub time: f32,
    /// The event the object's scripts get, with the object as its value.
    pub event: String,
}

/// Most marked moments one Model Animation holds.
pub const MAX_CLIP_MARKS: usize = 256;

impl Default for ModelAnimation {
    fn default() -> Self {
        Self {
            animation: String::new(),
            playing: true,
            looping: true,
            speed: 1.0,
            states: String::new(),
            root_motion: false,
            root_joint: String::new(),
            events: Vec::new(),
            clips_from: Vec::new(),
        }
    }
}

impl SceneComponent for ModelAnimation {
    const NAME: &'static str = "modelAnimation";
    const LABEL: &'static str = "Model Animation";
    const MENU: &'static str = "Rendering/Model Animation";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.animation.len() > 256 {
            return Err("animation is longer than 256 bytes".to_owned());
        }
        if self.states.len() > 1024 || !(self.states.is_empty() || self.states.ends_with(".banim")) {
            return Err("states must be a .banim file of at most 1024 bytes, or empty".to_owned());
        }
        if self.root_joint.len() > 256 {
            return Err("rootJoint is longer than 256 bytes".to_owned());
        }
        if self.events.len() > MAX_CLIP_MARKS {
            return Err(format!("at most {MAX_CLIP_MARKS} events"));
        }
        for mark in &self.events {
            if mark.clip.len() > 256 || mark.event.is_empty() || mark.event.len() > 64 || mark.event.chars().any(char::is_control) {
                return Err("each event needs a clip name of at most 256 bytes and an event name of 1 to 64 bytes".to_owned());
            }
            if !(mark.time.is_finite() && (0.0..=100_000.0).contains(&mark.time)) {
                return Err("each event's time must be from 0 to 100000 seconds".to_owned());
            }
        }
        if !(self.speed.is_finite() && (0.0..=10.0).contains(&self.speed)) {
            return Err("speed must be between 0 and 10".to_owned());
        }
        if self.clips_from.len() > MAX_CLIPS_FROM || self.clips_from.iter().any(|m| m.is_empty() || m.len() > 1024 || m.chars().any(char::is_control)) {
            return Err(format!("clipsFrom holds at most {MAX_CLIPS_FROM} model files, each a path of 1 to 1024 bytes"));
        }
        Ok(())
    }
}

/// What a limb of an Inverse Kinematics reaches for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimbGoal {
    /// The ground under it, found by physics: a foot set on uneven ground and laid along it.
    #[default]
    Ground,
    /// An object, by name: a hand on a rail.
    Object,
}

/// One limb of an Inverse Kinematics: its end joint and the two joints above it, which bend so the
/// end reaches its goal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Limb {
    /// The joint at the end of the limb (a foot, a hand), by name.
    pub joint: String,
    pub goal: LimbGoal,
    /// The object the end reaches for when the goal is an object, by name (the first with that name).
    pub target: String,
    /// The way the middle joint (a knee, an elbow) points, in the object's own space.
    pub pole: [f32; 3],
    /// From 0 (as animated) to 1 (reaching).
    pub weight: f32,
}

impl Default for Limb {
    fn default() -> Self {
        Self { joint: String::new(), goal: LimbGoal::Ground, target: String::new(), pole: [0.0, 0.0, 1.0], weight: 1.0 }
    }
}

/// Most limbs one Inverse Kinematics bends.
pub const MAX_LIMBS: usize = 8;

/// Bends limbs of the object's animated model after its animation poses it, in play mode (version
/// 66): feet onto uneven ground below them (laid along it, the hips lowered so the lower foot
/// reaches), hands onto objects. Each limb's weight blends it in and out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct InverseKinematics {
    pub limbs: Vec<Limb>,
    /// The joint lowered so each foot on the ground reaches it (the hips), by name; empty for none.
    pub hips: String,
    /// How far above and below a foot the ground is looked for, in world units.
    pub ground_search: f32,
}

impl Default for InverseKinematics {
    fn default() -> Self {
        Self { limbs: Vec::new(), hips: String::new(), ground_search: 0.5 }
    }
}

impl SceneComponent for InverseKinematics {
    const NAME: &'static str = "inverseKinematics";
    const LABEL: &'static str = "Inverse Kinematics";
    const MENU: &'static str = "Rendering/Inverse Kinematics";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.limbs.len() > MAX_LIMBS {
            return Err(format!("at most {MAX_LIMBS} limbs"));
        }
        if self.hips.len() > 256 {
            return Err("hips is longer than 256 bytes".to_owned());
        }
        if !(self.ground_search.is_finite() && (0.0..=100.0).contains(&self.ground_search)) {
            return Err("groundSearch must be from 0 to 100".to_owned());
        }
        for limb in &self.limbs {
            if limb.joint.len() > 256 || limb.target.chars().count() > 256 {
                return Err("each limb's joint and target are at most 256 bytes".to_owned());
            }
            if !limb.pole.iter().all(|p| p.is_finite() && p.abs() <= 1.0e6) {
                return Err("each limb's pole must be finite numbers of at most a million".to_owned());
            }
            if !(limb.weight.is_finite() && (0.0..=1.0).contains(&limb.weight)) {
                return Err("each limb's weight must be from 0 to 1".to_owned());
            }
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "goal" { &["ground", "object"] } else { &[] }
    }
}

/// Bodies for the skeleton of the object's model (version 66): each a child object with a Bone
/// Body, a Rigid Body, a capsule Collider and a Joint to its parent bone's body, as
/// `skeleton.bodies.make` makes them. In play mode, while not limp they are kinematic and follow
/// the animation, pushing what they meet; limp, they fall and swing on their joints, and the model
/// follows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkeletonBodies {
    pub limp: bool,
}

impl SceneComponent for SkeletonBodies {
    const NAME: &'static str = "skeletonBodies";
    const LABEL: &'static str = "Skeleton Bodies";
    const MENU: &'static str = "Physics 3D/Skeleton Bodies";
    const REMOVABLE: bool = true;
}

/// Marks the object as the body of a joint of its parent's model, for the parent's Skeleton
/// Bodies (version 66).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneBody {
    /// The joint, by its name in the parent's model.
    pub joint: String,
}

impl SceneComponent for BoneBody {
    const NAME: &'static str = "boneBody";
    const LABEL: &'static str = "Bone Body";
    const MENU: &'static str = "Physics 3D/Bone Body";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.joint.len() > 256 {
            return Err("joint is longer than 256 bytes".to_owned());
        }
        Ok(())
    }
}

/// Plays a keyframe animation (`.btimeline`) on the parts of the prefab this object is the root
/// of, in play mode: from the start, or when a script says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyframeAnimation {
    /// The `.btimeline` file, relative to the project folder; empty for none.
    pub animation: String,
    /// Starts when play mode starts, or when the object is spawned; otherwise when a script says.
    pub play_on_start: bool,
    /// 1 as made; 0.5 half as fast.
    pub speed: f32,
}

impl Default for KeyframeAnimation {
    fn default() -> Self {
        Self { animation: String::new(), play_on_start: true, speed: 1.0 }
    }
}

impl SceneComponent for KeyframeAnimation {
    const NAME: &'static str = "keyframeAnimation";
    const LABEL: &'static str = "Keyframe Animation";
    const MENU: &'static str = "Rendering/Keyframe Animation";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.animation.len() > 1024 || self.animation.contains('\0') {
            return Err("animation is a path of at most 1024 bytes, without NUL".to_owned());
        }
        if !(self.animation.is_empty() || self.animation.ends_with(&format!(".{}", crate::timeline::EXTENSION))) {
            return Err(format!("animation is a .{} file", crate::timeline::EXTENSION));
        }
        if !(self.speed.is_finite() && (0.0..=10.0).contains(&self.speed)) {
            return Err("speed must be between 0 and 10".to_owned());
        }
        Ok(())
    }
}

/// What a Cutscene Player does at the cutscene's end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CutsceneEnd {
    /// It stops, and the scene's own camera shows again.
    #[default]
    Once,
    /// It starts over.
    Loop,
    /// It stays at its last moment, on its last camera, until stopped.
    Hold,
}

impl CutsceneEnd {
    pub const NAMES: &'static [&'static str] = &["once", "loop", "hold"];
}

/// Plays a cutscene (a `.btimeline` file made for a scene) in play mode: from the start, or when a
/// script says. Its camera cuts choose the camera the game shows, its tracks move and turn on and
/// off the scene's objects, play sounds and send messages. The object's scripts hear
/// `cutsceneStarted` and `cutsceneFinished` (value 1 when it was skipped) (version 65).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CutscenePlayer {
    /// The `.btimeline` file, relative to the project folder; empty for none.
    pub cutscene: String,
    /// Starts when play mode starts, or when the object is spawned; otherwise when a script says.
    pub play_on_start: bool,
    /// What happens at its end.
    pub end: CutsceneEnd,
    /// 1 as made; 0.5 half as fast.
    pub speed: f32,
    /// The player may skip it to its end.
    pub skippable: bool,
    /// The input action that skips it, by name (`Skip`, or `Menu/Skip`); empty for none, when only
    /// scripts and `cutscene.skip` skip it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skip_action: String,
}

impl Default for CutscenePlayer {
    fn default() -> Self {
        Self { cutscene: String::new(), play_on_start: true, end: CutsceneEnd::Once, speed: 1.0, skippable: true, skip_action: String::new() }
    }
}

impl SceneComponent for CutscenePlayer {
    const NAME: &'static str = "cutscenePlayer";
    const LABEL: &'static str = "Cutscene Player";
    const MENU: &'static str = "Rendering/Cutscene Player";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.cutscene.len() > 1024 || self.cutscene.contains('\0') {
            return Err("cutscene is a path of at most 1024 bytes, without NUL".to_owned());
        }
        if !(self.cutscene.is_empty() || self.cutscene.ends_with(&format!(".{}", crate::timeline::EXTENSION))) {
            return Err(format!("cutscene is a .{} file", crate::timeline::EXTENSION));
        }
        if !(self.speed.is_finite() && (0.0..=10.0).contains(&self.speed)) {
            return Err("speed must be between 0 and 10".to_owned());
        }
        if self.skip_action.len() > 128 || self.skip_action.chars().any(char::is_control) {
            return Err("skipAction is an action's name of at most 128 bytes".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "end" { CutsceneEnd::NAMES } else { &[] }
    }
}

/// Turns its object (a camera, most often) to keep a target in frame in play mode: it looks along
/// its −Z axis at the target's place plus `offset`, so that a camera shows that point at `framing`
/// on the screen, catching up over `damping` seconds. In a cutscene's pose it turns at once
/// (version 65).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameTarget {
    /// The object it keeps in frame, by name (the first with that name); empty for none.
    pub target: String,
    /// Added to the target's place, in world units: to look at a head rather than the feet.
    pub offset: [f32; 3],
    /// Where on a camera's picture the point shows, from -1 to 1 across and up (0, 0 the middle);
    /// a third of the way in is `[-0.33, 0.33]`.
    pub framing: [f32; 2],
    /// Seconds it takes to catch up most of the way when the target moves; 0 at once.
    pub damping: f32,
}

impl Default for FrameTarget {
    fn default() -> Self {
        Self { target: String::new(), offset: [0.0; 3], framing: [0.0; 2], damping: 0.3 }
    }
}

impl SceneComponent for FrameTarget {
    const NAME: &'static str = "frameTarget";
    const LABEL: &'static str = "Frame Target";
    const MENU: &'static str = "Rendering/Frame Target";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.target.len() > 256 {
            return Err("target is an object's name of at most 256 bytes".to_owned());
        }
        if !self.offset.iter().all(|v| v.is_finite() && v.abs() <= 1.0e6) {
            return Err("offset must be finite and at most 1000000 from 0".to_owned());
        }
        if !self.framing.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)) {
            return Err("framing must be between -1 and 1".to_owned());
        }
        if !(self.damping.is_finite() && (0.0..=10.0).contains(&self.damping)) {
            return Err("damping must be between 0 and 10 seconds".to_owned());
        }
        Ok(())
    }
}

/// Follows a joint of its parent's model (a sword in the hand): the object stands where the joint
/// is, as the parent's animation moves it, and its own Transform is measured from the joint. The
/// parent needs a Mesh whose model has a joint of that name; otherwise the object stays where its
/// Transform puts it. Applies where the scene is drawn (version 26).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowJoint {
    /// The joint, by its name in the parent's model.
    pub joint: String,
}

impl SceneComponent for FollowJoint {
    const NAME: &'static str = "followJoint";
    const LABEL: &'static str = "Follow Joint";
    const MENU: &'static str = "Rendering/Follow Joint";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.joint.len() > 256 {
            return Err("joint is longer than 256 bytes".to_owned());
        }
        Ok(())
    }
}

/// A sound the object plays in play mode: from its own place when spatial, heard from the first
/// camera (quieter with distance, from the side it is on), or the same everywhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSource {
    /// A sound file (WAV, Ogg Vorbis, MP3, Opus, AIFF, AAC), relative to the project folder; empty
    /// for none.
    pub clip: String,
    /// 0 silent, 1 as recorded, up to 4.
    pub volume: f32,
    pub looping: bool,
    /// Starts when play starts, or when the object appears during play.
    pub play_on_start: bool,
    /// Heard from where the object is, rather than the same everywhere.
    pub spatial: bool,
    /// How far a spatial sound is heard, in world units; it fades out toward it.
    pub range: f32,
    /// The sound group it plays into (Project Settings > Sound), by name; empty, or a group the
    /// project does not have, plays into the master group. Older scenes' sources play in Effects.
    #[serde(default = "effects_group")]
    pub group: String,
}

/// The group a sound plays into unless it says otherwise.
pub const EFFECTS_GROUP: &str = "Effects";

fn effects_group() -> String {
    EFFECTS_GROUP.to_owned()
}

/// Most characters in a sound group's name.
pub const MAX_GROUP_NAME: usize = 32;

/// Whether `name` can name a sound group: empty (the master group) or up to
/// [`MAX_GROUP_NAME`] characters with no control characters.
pub fn check_group_name(field: &str, name: &str) -> Result<(), String> {
    if name.chars().count() > MAX_GROUP_NAME || name.chars().any(char::is_control) {
        return Err(format!("{field} must be a sound group's name: at most {MAX_GROUP_NAME} characters, none of them control characters"));
    }
    Ok(())
}

impl Default for AudioSource {
    fn default() -> Self {
        Self { clip: String::new(), volume: 1.0, looping: false, play_on_start: true, spatial: true, range: 30.0, group: effects_group() }
    }
}

/// An echo on a sound group or in a Sound Area: the sound again after Delay seconds, each repeat
/// Feedback as loud as the one before, added in at Mix.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundEcho {
    pub on: bool,
    /// Seconds before each repeat, 0.01 to 2.
    pub delay: f32,
    /// How loud each repeat is from the one before, 0 to 0.9.
    pub feedback: f32,
    /// How loud the repeats are added, 0 to 1.
    pub mix: f32,
}

impl Default for SoundEcho {
    fn default() -> Self {
        Self { on: false, delay: 0.3, feedback: 0.35, mix: 0.3 }
    }
}

impl SoundEcho {
    pub fn check(&self, field: &str) -> Result<(), String> {
        if !(self.delay.is_finite() && (0.01..=2.0).contains(&self.delay)) {
            return Err(format!("{field}.delay must be between 0.01 and 2 seconds"));
        }
        if !(self.feedback.is_finite() && (0.0..=0.9).contains(&self.feedback)) {
            return Err(format!("{field}.feedback must be between 0 and 0.9"));
        }
        unit_range(&format!("{field}.mix"), &[self.mix])
    }
}

/// A low-pass filter (sounds above Cutoff fade, as through a wall) or a high-pass filter (sounds
/// below it fade, as through a small speaker).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundFilter {
    pub on: bool,
    /// In Hz, 20 to 20000.
    pub cutoff: f32,
}

impl SoundFilter {
    /// A low-pass filter, off, at a cutoff that muffles clearly when turned on.
    pub fn low_pass() -> Self {
        Self { on: false, cutoff: 2_000.0 }
    }

    /// A high-pass filter, off, at a cutoff that thins clearly when turned on.
    pub fn high_pass() -> Self {
        Self { on: false, cutoff: 200.0 }
    }

    pub fn check(&self, field: &str) -> Result<(), String> {
        if !(self.cutoff.is_finite() && (20.0..=20_000.0).contains(&self.cutoff)) {
            return Err(format!("{field}.cutoff must be between 20 and 20000 Hz"));
        }
        Ok(())
    }
}

/// A box in the world that changes a sound group while the listener (the first camera) is in it:
/// the group's volume, and filters and an echo in place of its own, as in a cave or under water.
/// It fades in over Fade Distance as the listener comes near; where areas overlap, the one the
/// listener is deeper in counts last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundArea {
    /// The sound group it changes, by name; empty for the master group (every sound).
    pub group: String,
    /// The box's width, height and depth, in the object's own space before its scale.
    pub size: [f32; 3],
    /// How far outside the box, in world units, it starts to fade in; 0 for a sharp edge.
    pub fade_distance: f32,
    /// The group's volume is multiplied by this inside, 0 to 2.
    pub volume: f32,
    /// Each one that is on replaces the group's own inside.
    #[serde(default = "SoundFilter::low_pass")]
    pub low_pass: SoundFilter,
    #[serde(default = "SoundFilter::high_pass")]
    pub high_pass: SoundFilter,
    #[serde(default)]
    pub echo: SoundEcho,
}

impl Default for SoundArea {
    fn default() -> Self {
        Self {
            group: effects_group(),
            size: [10.0, 10.0, 10.0],
            fade_distance: 2.0,
            volume: 1.0,
            low_pass: SoundFilter::low_pass(),
            high_pass: SoundFilter::high_pass(),
            echo: SoundEcho { on: true, ..SoundEcho::default() },
        }
    }
}

impl SceneComponent for SoundArea {
    const NAME: &'static str = "soundArea";
    const LABEL: &'static str = "Sound Area";
    const MENU: &'static str = "Audio/Sound Area";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        check_group_name("group", &self.group)?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1.0e6) {
            return Err("size values must be more than 0 and at most 1000000".to_owned());
        }
        if !(self.fade_distance.is_finite() && (0.0..=1.0e5).contains(&self.fade_distance)) {
            return Err("fade distance must be between 0 and 100000".to_owned());
        }
        if !(self.volume.is_finite() && (0.0..=2.0).contains(&self.volume)) {
            return Err("volume must be between 0 and 2".to_owned());
        }
        self.low_pass.check("lowPass")?;
        self.high_pass.check("highPass")?;
        self.echo.check("echo")
    }
}

impl SceneComponent for AudioSource {
    const NAME: &'static str = "audioSource";
    const LABEL: &'static str = "Audio Source";
    const MENU: &'static str = "Audio/Audio Source";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("clip", &self.clip, SOUND_EXTENSIONS)?;
        if !(self.volume.is_finite() && (0.0..=4.0).contains(&self.volume)) {
            return Err("volume must be between 0 and 4".to_owned());
        }
        if !(self.range.is_finite() && self.range > 0.0 && self.range <= 100_000.0) {
            return Err("range must be more than 0 and at most 100000".to_owned());
        }
        check_group_name("group", &self.group)
    }
}

/// A game interface over the game: a layout file (`.bui`) of panels, text, buttons and other
/// elements. Its buttons, toggles, sliders and text fields send the object's scripts messages
/// (`pressed:<name>`, `changed:<name>`), and scripts change its elements while the game plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Interface {
    /// A layout file (`.bui`), relative to the project folder; empty for none.
    pub layout: String,
    /// Drawn and answering the player; scripts show and hide it.
    pub visible: bool,
    /// Interfaces with a higher order are drawn over those with a lower one.
    pub order: i32,
    /// `screen`: over the game; `world`: a flat panel standing in the scene at the object.
    #[serde(default = "screen_space")]
    pub space: String,
    /// A world panel's width and height, in world units.
    #[serde(default = "panel_size")]
    pub size: [f32; 2],
    /// How many interface points one world unit holds: how sharp a world panel is.
    #[serde(default = "points_per_unit")]
    pub points_per_unit: f32,
    /// A world panel always turns to face the camera (a name tag, a health bar over an enemy).
    #[serde(default)]
    pub face_camera: bool,
}

fn screen_space() -> String {
    "screen".to_owned()
}

fn panel_size() -> [f32; 2] {
    [2.0, 1.0]
}

fn points_per_unit() -> f32 {
    200.0
}

/// Largest side of a world panel's picture, in points.
pub const MAX_PANEL_POINTS: f32 = 2048.0;

impl Default for Interface {
    fn default() -> Self {
        Self {
            layout: String::new(),
            visible: true,
            order: 0,
            space: screen_space(),
            size: panel_size(),
            points_per_unit: points_per_unit(),
            face_camera: false,
        }
    }
}

impl SceneComponent for Interface {
    const NAME: &'static str = "interface";
    const LABEL: &'static str = "Interface";
    const MENU: &'static str = "Interface/Interface";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("layout", &self.layout, &["bui"])?;
        if !(-1000..=1000).contains(&self.order) {
            return Err("order must be between -1000 and 1000".to_owned());
        }
        if !Self::options("space").contains(&self.space.as_str()) {
            return Err("space is screen or world".to_owned());
        }
        if !self.size.iter().all(|v| v.is_finite() && (0.01..=10_000.0).contains(v)) {
            return Err("size is two numbers from 0.01 to 10000 world units".to_owned());
        }
        if !(self.points_per_unit.is_finite() && (1.0..=10_000.0).contains(&self.points_per_unit)) {
            return Err("pointsPerUnit is from 1 to 10000".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "space" { &["screen", "world"] } else { &[] }
    }
}

/// A part of the world kept in its own scene file and added under the object while playing, in
/// the background, when a camera comes within Load Distance; it goes again once every camera is
/// further than Load Distance and Keep Margin. Its objects are placed relative to the object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StreamedArea {
    /// A `.bscene` file, relative to the project folder; empty for none.
    pub scene: String,
    /// How near a camera comes before the scene is added, in world units.
    pub load_distance: f64,
    /// How much further the cameras go before it is removed again, so it does not come and go at the edge.
    pub keep_margin: f64,
}

impl Default for StreamedArea {
    fn default() -> Self {
        Self { scene: String::new(), load_distance: 100.0, keep_margin: 20.0 }
    }
}

impl SceneComponent for StreamedArea {
    const NAME: &'static str = "streamedArea";
    const LABEL: &'static str = "Streamed Area";
    const MENU: &'static str = "World/Streamed Area";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("scene", &self.scene, &["bscene"])?;
        if !(self.load_distance.is_finite() && self.load_distance > 0.0 && self.load_distance <= 1.0e7) {
            return Err("load distance must be more than 0 and at most 10000000".to_owned());
        }
        if !(self.keep_margin.is_finite() && (0.0..=1.0e7).contains(&self.keep_margin)) {
            return Err("keep margin must be between 0 and 10000000".to_owned());
        }
        Ok(())
    }
}

/// Most world units across a Navigation Area along any side.
pub const MAX_NAVIGATION_SIZE: f32 = 10_000.0;

/// A box whose walkable ground Bake Navigation works out from the colliders inside it, for agents
/// of the size and reach it gives. The baked ground is kept in its own file (`.bnav`), which play
/// mode reads; an area not baked yet is baked when play starts. On the ground (3D) it takes 3D
/// colliders and leaves out ground steeper than Max Slope, ledges higher than Step Height and places
/// lower than the agent; flat (2D), it takes the XY plane, where 2D colliders are what is in the way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NavigationArea {
    /// The box's width, height and depth, in the object's own space before its scale; it turns
    /// with the object about the up axis (Y on the ground, Z flat) only.
    pub size: [f32; 3],
    /// Bakes the XY plane from 2D colliders instead of the ground from 3D colliders.
    pub flat: bool,
    /// Flat, sees the XY plane from the side, with Y up (version 59): agents walk along the tops of
    /// 2D colliders (one-way ones too, which they can also jump up through and drop down through)
    /// and jump between ledges, as in a platformer.
    pub side_view: bool,
    /// Seen from the side, how high agents jump, in world units.
    pub jump_height: f32,
    /// Seen from the side, how far across agents jump or drop from a ledge, in world units.
    pub jump_distance: f32,
    /// How far from walls and edges the agents' centres stay, in world units.
    pub agent_radius: f32,
    /// How much room above the ground the agents need, in world units (not used flat).
    pub agent_height: f32,
    /// The steepest ground agents walk on, in degrees (not used flat).
    pub max_slope: f32,
    /// The highest step agents climb or step down, in world units (not used flat).
    pub step_height: f32,
    /// The width of the cells the ground is baked in, in world units: smaller follows shapes
    /// closer and takes longer.
    pub cell_size: f32,
    /// The baked ground (`.bnav`), relative to the project folder; Bake Navigation writes it.
    /// Empty until baked.
    pub baked: String,
}

impl Default for NavigationArea {
    fn default() -> Self {
        Self {
            size: [20.0, 6.0, 20.0],
            flat: false,
            side_view: false,
            jump_height: 2.0,
            jump_distance: 3.0,
            agent_radius: 0.4,
            agent_height: 1.8,
            max_slope: 40.0,
            step_height: 0.35,
            cell_size: 0.2,
            baked: String::new(),
        }
    }
}

impl SceneComponent for NavigationArea {
    const NAME: &'static str = "navigationArea";
    const LABEL: &'static str = "Navigation Area";
    const MENU: &'static str = "Navigation/Navigation Area";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("baked", &self.baked, &["bnav"])?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= MAX_NAVIGATION_SIZE) {
            return Err("size values must be more than 0 and at most 10000".to_owned());
        }
        if !(self.agent_radius.is_finite() && (0.0..=100.0).contains(&self.agent_radius)) {
            return Err("agent radius must be between 0 and 100".to_owned());
        }
        if !(self.agent_height.is_finite() && self.agent_height > 0.0 && self.agent_height <= 100.0) {
            return Err("agent height must be more than 0 and at most 100".to_owned());
        }
        if !(self.max_slope.is_finite() && (0.0..=89.0).contains(&self.max_slope)) {
            return Err("max slope must be between 0 and 89 degrees".to_owned());
        }
        if !(self.step_height.is_finite() && (0.0..=100.0).contains(&self.step_height)) {
            return Err("step height must be between 0 and 100".to_owned());
        }
        if !(self.cell_size.is_finite() && (0.01..=10.0).contains(&self.cell_size)) {
            return Err("cell size must be between 0.01 and 10".to_owned());
        }
        if ![self.jump_height, self.jump_distance].iter().all(|v| v.is_finite() && (0.0..=100.0).contains(v)) {
            return Err("jump height and distance must be between 0 and 100".to_owned());
        }
        Ok(())
    }
}

/// Moves its object along paths over baked Navigation Areas while the game plays, going around
/// other agents: a script, a command or a behaviour asks it to move to a point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NavigationAgent {
    /// Top speed, in world units per second.
    pub speed: f32,
    /// How quickly it gets up to speed and turns, in world units per second squared.
    pub acceleration: f32,
    /// How far other agents keep from its centre, in world units.
    pub radius: f32,
    /// How near the point it has to come to have arrived, in world units.
    pub stopping_distance: f32,
    /// Steps aside for other agents.
    pub avoid_others: bool,
    /// Turns to face where it goes (about Y on the ground; flat agents do not turn).
    pub face_movement: bool,
}

impl Default for NavigationAgent {
    fn default() -> Self {
        Self { speed: 3.5, acceleration: 12.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true, face_movement: true }
    }
}

impl SceneComponent for NavigationAgent {
    const NAME: &'static str = "navigationAgent";
    const LABEL: &'static str = "Navigation Agent";
    const MENU: &'static str = "Navigation/Navigation Agent";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !(self.speed.is_finite() && self.speed > 0.0 && self.speed <= 1000.0) {
            return Err("speed must be more than 0 and at most 1000".to_owned());
        }
        if !(self.acceleration.is_finite() && self.acceleration > 0.0 && self.acceleration <= 10_000.0) {
            return Err("acceleration must be more than 0 and at most 10000".to_owned());
        }
        if !(self.radius.is_finite() && (0.0..=100.0).contains(&self.radius)) {
            return Err("radius must be between 0 and 100".to_owned());
        }
        if !(self.stopping_distance.is_finite() && (0.0..=100.0).contains(&self.stopping_distance)) {
            return Err("stopping distance must be between 0 and 100".to_owned());
        }
        Ok(())
    }
}

/// How agents cross a Navigation Link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// A leap through the air, over a gap or onto a ledge.
    #[default]
    Jump,
    /// A walk through a passage that can be shut: closed, agents go another way.
    Door,
}

/// Joins two places of the walkable ground that baking does not join: a gap to jump, a ledge to
/// drop from, a door. It goes from the object's position to End; agents use it only while it is open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NavigationLink {
    pub kind: LinkKind,
    /// The far end, in the object's own space.
    pub end: [f32; 3],
    /// Agents may also cross from End back to the start.
    pub both_ways: bool,
    /// Agents use it; a closed door or link is left out of paths found while it is closed.
    pub open: bool,
}

impl Default for NavigationLink {
    fn default() -> Self {
        Self { kind: LinkKind::Jump, end: [0.0, 0.0, -2.0], both_ways: true, open: true }
    }
}

impl SceneComponent for NavigationLink {
    const NAME: &'static str = "navigationLink";
    const LABEL: &'static str = "Navigation Link";
    const MENU: &'static str = "Navigation/Navigation Link";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !self.end.iter().all(|v| v.is_finite() && v.abs() <= MAX_NAVIGATION_SIZE) {
            return Err("end values must be between -10000 and 10000".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "kind" { &["jump", "door"] } else { &[] }
    }
}

/// The shape of a Navigation Obstacle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObstacleShape {
    /// A box, turning with the object about the up axis.
    #[default]
    Box,
    /// Round across the ground (a disc flat): Size's width is its diameter.
    Round,
}

/// Something in the agents' way that need not stand still (a cart, a crate pushed about, a closing
/// gate): agents step aside as it comes, and while it cuts paths the ground under it (grown by the
/// agents' radius) is left out of the paths found and walked, wherever it is now, without baking
/// again. Baking leaves its object's colliders out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NavigationObstacle {
    pub shape: ObstacleShape,
    /// Width, height and depth (flat: width and height across the XY plane), in the object's own
    /// space before its scale.
    pub size: [f32; 3],
    /// Paths go round where it is now; off, agents only step aside as it passes.
    pub cut_paths: bool,
}

impl Default for NavigationObstacle {
    fn default() -> Self {
        Self { shape: ObstacleShape::Box, size: [1.0, 1.0, 1.0], cut_paths: true }
    }
}

impl SceneComponent for NavigationObstacle {
    const NAME: &'static str = "navigationObstacle";
    const LABEL: &'static str = "Navigation Obstacle";
    const MENU: &'static str = "Navigation/Navigation Obstacle";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !self.size.iter().all(|s| s.is_finite() && *s >= 0.0 && *s <= MAX_NAVIGATION_SIZE) {
            return Err("size values must be between 0 and 10000".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "shape" { &["box", "round"] } else { &[] }
    }
}

/// How a joint lets its object move against what it holds on to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JointKind {
    /// Held fast, as if glued.
    #[default]
    Fixed,
    /// Turns about the axis only, like a door.
    Hinge,
    /// Turns every way about the anchor, like a shoulder.
    Ball,
    /// Slides along the axis only, like a drawer.
    Slider,
}

/// Holds the object's physics body to another object's, or to the world, at the anchor. Physics
/// makes it when play starts (or when the object or the other one appears) and updates its motor
/// and limits when they change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Joint {
    pub kind: JointKind,
    /// The object it holds on to, by name (the first with that name); empty for the world.
    pub connected: String,
    /// Where it holds, in the object's own space.
    pub anchor: [f32; 3],
    /// The hinge's turning axis or the slider's direction, in the object's own space.
    pub axis: [f32; 3],
    /// Whether movement stops at Lower and Upper: degrees for a hinge, world units for a slider.
    pub limited: bool,
    pub lower: f32,
    pub upper: f32,
    /// A hinge or slider driven at this speed: degrees or units per second, the object's own turning
    /// or sliding along the axis (0 holds it still, as a brake).
    pub motor_speed: f32,
    /// The most force (or turning force) the motor uses; 0 for no motor.
    pub motor_force: f32,
}

impl Default for Joint {
    fn default() -> Self {
        Self {
            kind: JointKind::Hinge,
            connected: String::new(),
            anchor: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            limited: false,
            lower: -45.0,
            upper: 45.0,
            motor_speed: 0.0,
            motor_force: 0.0,
        }
    }
}

impl SceneComponent for Joint {
    const NAME: &'static str = "joint";
    const LABEL: &'static str = "Joint";
    const MENU: &'static str = "Physics 3D/Joint";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite() && x.abs() <= 1.0e6);
        if !finite(&self.anchor) || !finite(&self.axis) || !finite(&[self.lower, self.upper, self.motor_speed, self.motor_force]) {
            return Err("joint values must be finite numbers of at most a million".to_owned());
        }
        if self.axis.iter().map(|a| a * a).sum::<f32>() < 1.0e-6 {
            return Err("the axis must not be zero".to_owned());
        }
        if self.lower > self.upper {
            return Err("lower must not be more than upper".to_owned());
        }
        if self.motor_force < 0.0 {
            return Err("motorForce must be 0 or more".to_owned());
        }
        if self.connected.chars().count() > 256 {
            return Err("connected must be a name of at most 256 characters".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "kind" { &["fixed", "hinge", "ball", "slider"] } else { &[] }
    }
}

/// How a Joint 2D lets its object move against what it holds on to, on the XY plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JointKind2d {
    /// Held fast, as if glued.
    #[default]
    Fixed,
    /// Turns about the anchor only, like a wheel on its axle.
    Hinge,
    /// Slides along the direction Angle gives only, like a lift in its shaft.
    Slider,
}

/// The Joint for 2D bodies: holds the object's Rigid Body 2D to another object's 2D body, or to
/// the world, at the anchor on the XY plane. Physics makes it when play starts (or when the object
/// or the other one appears) and updates its motor and limits when they change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Joint2d {
    pub kind: JointKind2d,
    /// The object it holds on to, by name (the first with that name); empty for the world.
    pub connected: String,
    /// Where it holds, in the object's own X and Y.
    pub anchor: [f32; 2],
    /// The slider's direction, in degrees from the object's own X toward its Y.
    pub angle: f32,
    /// Whether movement stops at Lower and Upper: degrees for a hinge, world units for a slider.
    pub limited: bool,
    pub lower: f32,
    pub upper: f32,
    /// A hinge or slider driven at this speed: degrees (counter-clockwise) or units per second (0
    /// holds it still, as a brake).
    pub motor_speed: f32,
    /// The most force (or turning force) the motor uses; 0 for no motor.
    pub motor_force: f32,
}

impl Default for Joint2d {
    fn default() -> Self {
        Self {
            kind: JointKind2d::Hinge,
            connected: String::new(),
            anchor: [0.0; 2],
            angle: 0.0,
            limited: false,
            lower: -45.0,
            upper: 45.0,
            motor_speed: 0.0,
            motor_force: 0.0,
        }
    }
}

impl Joint2d {
    /// The same joint as a Joint in the plane: anchored at Z 0, a hinge turning about Z, a slider
    /// along its angle.
    pub fn to_joint(&self) -> Joint {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (kind, axis) = match self.kind {
            JointKind2d::Fixed => (JointKind::Fixed, [0.0, 0.0, 1.0]),
            JointKind2d::Hinge => (JointKind::Hinge, [0.0, 0.0, 1.0]),
            JointKind2d::Slider => (JointKind::Slider, [cos, sin, 0.0]),
        };
        Joint {
            kind,
            connected: self.connected.clone(),
            anchor: [self.anchor[0], self.anchor[1], 0.0],
            axis,
            limited: self.limited,
            lower: self.lower,
            upper: self.upper,
            motor_speed: self.motor_speed,
            motor_force: self.motor_force,
        }
    }
}

impl SceneComponent for Joint2d {
    const NAME: &'static str = "joint2d";
    const LABEL: &'static str = "Joint 2D";
    const MENU: &'static str = "Physics 2D/Joint 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if !self.angle.is_finite() || self.angle.abs() > 1.0e6 {
            return Err("joint values must be finite numbers of at most a million".to_owned());
        }
        self.to_joint().validate()
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "kind" { &["fixed", "hinge", "slider"] } else { &[] }
    }
}

/// A walking character for play mode: an upright capsule that scripts steer and jump, which
/// climbs steps and gentle slopes, slides along walls and falls under gravity. It needs no Rigid
/// Body or Collider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharacterBody {
    /// Whole height of the capsule, feet to head.
    pub height: f32,
    pub radius: f32,
    /// Steepest slope it walks up, in degrees.
    pub max_slope: f32,
    /// Highest step it climbs without jumping.
    pub step_height: f32,
    /// How strongly gravity pulls it: 1 as the world's gravity, 2 twice as hard, 0 not at all.
    #[serde(default = "one")]
    pub gravity_scale: f32,
    /// Fastest it falls, in world units per second; 0 for no limit.
    #[serde(default)]
    pub max_fall_speed: f32,
}

impl Default for CharacterBody {
    fn default() -> Self {
        Self { height: 1.8, radius: 0.4, max_slope: 45.0, step_height: 0.3, gravity_scale: 1.0, max_fall_speed: 0.0 }
    }
}

impl SceneComponent for CharacterBody {
    const NAME: &'static str = "characterBody";
    const LABEL: &'static str = "Character";
    const MENU: &'static str = "Physics 3D/Character";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        check_character(self.height, self.radius, self.max_slope, self.step_height)?;
        check_fall(self.gravity_scale, self.max_fall_speed)
    }
}

/// A character's gravity: a scale from -100 to 100, and a fall speed limit of 0 (none) or more.
fn check_fall(gravity_scale: f32, max_fall_speed: f32) -> Result<(), String> {
    if !(gravity_scale.is_finite() && (-100.0..=100.0).contains(&gravity_scale)) {
        return Err("gravityScale must be between -100 and 100".to_owned());
    }
    if !(max_fall_speed.is_finite() && (0.0..=10_000.0).contains(&max_fall_speed)) {
        return Err("maxFallSpeed must be between 0 (no limit) and 10000".to_owned());
    }
    Ok(())
}

fn one() -> f32 {
    1.0
}

/// A character's capsule and limits: a radius, a height at least twice it, a slope and a step.
fn check_character(height: f32, radius: f32, max_slope: f32, step_height: f32) -> Result<(), String> {
    let ok = |v: f32| v.is_finite();
    if !(ok(radius) && radius > 0.0 && radius <= 100.0 && ok(height) && height >= radius * 2.0 && height <= 1000.0) {
        return Err("radius must be more than 0 (at most 100) and height at least twice the radius (at most 1000)".to_owned());
    }
    if !(ok(max_slope) && (0.0..=89.0).contains(&max_slope)) {
        return Err("maxSlope must be between 0 and 89 degrees".to_owned());
    }
    if !(ok(step_height) && step_height >= 0.0 && step_height <= height) {
        return Err("stepHeight must be between 0 and the height".to_owned());
    }
    Ok(())
}

/// A walking character in the 2D world: an upright capsule on the XY plane that Player Control and
/// scripts walk along X and jump, which climbs steps and gentle slopes, stops at walls and falls
/// under gravity. It needs no Rigid Body 2D or Collider 2D.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharacterBody2d {
    /// Whole height of the capsule, feet to head.
    pub height: f32,
    pub radius: f32,
    /// Steepest slope it walks up, in degrees.
    pub max_slope: f32,
    /// Highest step it climbs without jumping.
    pub step_height: f32,
    /// How strongly gravity pulls it: 1 as the world's gravity, 2 twice as hard, 0 not at all.
    #[serde(default = "one")]
    pub gravity_scale: f32,
    /// Fastest it falls, in world units per second; 0 for no limit.
    #[serde(default)]
    pub max_fall_speed: f32,
}

impl Default for CharacterBody2d {
    fn default() -> Self {
        Self { height: 1.0, radius: 0.25, max_slope: 45.0, step_height: 0.2, gravity_scale: 1.0, max_fall_speed: 0.0 }
    }
}

impl SceneComponent for CharacterBody2d {
    const NAME: &'static str = "characterBody2d";
    const LABEL: &'static str = "Character 2D";
    const MENU: &'static str = "Physics 2D/Character 2D";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        check_character(self.height, self.radius, self.max_slope, self.step_height)?;
        check_fall(self.gravity_scale, self.max_fall_speed)
    }
}

/// How a Player Control places the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CameraFollow {
    /// The camera stays where the scene puts it.
    #[default]
    None,
    /// The scene's first camera trails the object at a distance and height, looking at it.
    Follow,
}

/// Lets the player steer this object's Character with the project's input actions (MoveForward,
/// MoveBack, MoveLeft, MoveRight, Jump), relative to where the camera looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayerControl {
    /// Walking speed, world units per second.
    pub speed: f32,
    /// Upward speed of a jump.
    pub jump_speed: f32,
    /// Turns the object to face where it walks.
    pub turn_to_move: bool,
    pub camera: CameraFollow,
    pub camera_distance: f32,
    pub camera_height: f32,
}

impl Default for PlayerControl {
    fn default() -> Self {
        Self { speed: 5.0, jump_speed: 5.0, turn_to_move: true, camera: CameraFollow::Follow, camera_distance: 6.0, camera_height: 3.0 }
    }
}

impl SceneComponent for PlayerControl {
    const NAME: &'static str = "playerControl";
    const LABEL: &'static str = "Player Control";
    const MENU: &'static str = "Gameplay/Player Control";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        let ranged = |v: f32, max: f32| v.is_finite() && (0.0..=max).contains(&v);
        if !(ranged(self.speed, 1000.0) && ranged(self.jump_speed, 1000.0)) {
            return Err("speed and jumpSpeed must be between 0 and 1000".to_owned());
        }
        if !(ranged(self.camera_distance, 10_000.0) && self.camera_height.is_finite() && self.camera_height.abs() <= 10_000.0) {
            return Err("cameraDistance must be between 0 and 10000 and cameraHeight at most 10000 either way".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "camera" { &["none", "follow"] } else { &[] }
    }
}

/// What happens when the time limit runs out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeUp {
    /// The game is lost.
    #[default]
    Lose,
    /// The game is won (survive until the time is up).
    Win,
}

/// The rules of the game in this scene: who the player is, where it starts, when it starts over,
/// and how long the game lasts. Put it on one object; the first one in the hierarchy counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameRules {
    /// A `.bprefab` placed at the Player Start when play begins, if the scene has no object with
    /// Player Control yet; empty for none.
    pub player_prefab: String,
    /// Players that fall below this height go back to the Player Start.
    pub respawn: bool,
    pub respawn_height: f32,
    /// Seconds until the game ends; 0 for no limit.
    pub time_limit: f32,
    pub time_up: TimeUp,
}

impl Default for GameRules {
    fn default() -> Self {
        Self { player_prefab: String::new(), respawn: true, respawn_height: -20.0, time_limit: 0.0, time_up: TimeUp::Lose }
    }
}

impl SceneComponent for GameRules {
    const NAME: &'static str = "gameRules";
    const LABEL: &'static str = "Game Rules";
    const MENU: &'static str = "Gameplay/Game Rules";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("playerPrefab", &self.player_prefab, &["bprefab"])?;
        if !self.respawn_height.is_finite() {
            return Err("respawnHeight must be a finite number".to_owned());
        }
        if !(self.time_limit.is_finite() && (0.0..=1.0e7).contains(&self.time_limit)) {
            return Err("timeLimit must be 0 (none) or a number of seconds up to 10000000".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        if field == "timeUp" { &["lose", "win"] } else { &[] }
    }
}

/// Where the player appears when play begins and when it starts over: this object's place and
/// turn. The first one in the hierarchy counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerStart {}

impl SceneComponent for PlayerStart {
    const NAME: &'static str = "playerStart";
    const LABEL: &'static str = "Player Start";
    const MENU: &'static str = "Gameplay/Player Start";
    const REMOVABLE: bool = true;
}

/// Runs a behaviour tree (`.bbehaviour`) in play mode: it decides what the object does, a few times
/// a second or every step (version 50).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BehaviourTree {
    /// The `.bbehaviour` file, relative to the project folder; empty for none.
    pub tree: String,
    /// Ticks a second; 0 ticks every step.
    pub rate: f32,
}

impl Default for BehaviourTree {
    fn default() -> Self {
        Self { tree: String::new(), rate: 10.0 }
    }
}

/// Most ticks a second a Behaviour Tree asks for.
pub const MAX_TREE_RATE: f32 = 240.0;

impl SceneComponent for BehaviourTree {
    const NAME: &'static str = "behaviourTree";
    const LABEL: &'static str = "Behaviour Tree";
    const MENU: &'static str = "Gameplay/Behaviour Tree";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("tree", &self.tree, &["bbehaviour"])?;
        if !(self.rate.is_finite() && (0.0..=MAX_TREE_RATE).contains(&self.rate)) {
            return Err(format!("rate must be from 0 (every step) to {MAX_TREE_RATE} ticks a second"));
        }
        Ok(())
    }
}

/// Most components and script properties a Saved Object names.
pub const MAX_SAVED_NAMES: usize = 256;

/// Marks an object whose state save games keep (version 64): its components and its scripts'
/// properties, all of them or those named, matched by the object's id when a save is loaded. A
/// copy of a prefab placed while playing (spawned) that carries one is saved and placed again; one
/// from the scene that was removed while playing stays removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedObject {
    /// Every component is kept (but this one and the list of scripts); else only `components`.
    pub all_components: bool,
    /// The components kept when not all are, by name (`transform`, `rigidBody`).
    pub components: Vec<String>,
    /// Every property of the object's scripts is kept; else only `properties`.
    pub all_properties: bool,
    /// The script properties kept when not all are, by name, on whichever script has them.
    pub properties: Vec<String>,
    /// A copy of a prefab placed while playing is saved, and placed again when the save is loaded.
    pub spawned: bool,
    /// Removed while playing, it is removed again when the save is loaded.
    pub stays_removed: bool,
}

impl Default for SavedObject {
    fn default() -> Self {
        Self { all_components: true, components: Vec::new(), all_properties: true, properties: Vec::new(), spawned: true, stays_removed: true }
    }
}

impl SavedObject {
    /// Whether a save keeps the component `name`: never this one or the list of scripts (whose
    /// properties are kept on their own).
    pub fn keeps_component(&self, name: &str) -> bool {
        !matches!(name, SavedObject::NAME | Scripts::NAME) && (self.all_components || self.components.iter().any(|c| c == name))
    }

    /// Whether a save keeps a script property of this name.
    pub fn keeps_property(&self, name: &str) -> bool {
        self.all_properties || self.properties.iter().any(|p| p == name)
    }
}

/// Whether `name` may name a script property: 1 to 64 bytes, without `:` or control characters.
pub fn valid_property_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.contains(':') && !name.chars().any(char::is_control)
}

impl SceneComponent for SavedObject {
    const NAME: &'static str = "savedObject";
    const LABEL: &'static str = "Saved Object";
    const MENU: &'static str = "Gameplay/Saved Object";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.components.len() > MAX_SAVED_NAMES || self.properties.len() > MAX_SAVED_NAMES {
            return Err(format!("a Saved Object names at most {MAX_SAVED_NAMES} components and {MAX_SAVED_NAMES} properties"));
        }
        let registry = crate::registry::ComponentRegistry::builtin();
        for (i, name) in self.components.iter().enumerate() {
            if registry.find(name).is_none() || matches!(name.as_str(), SavedObject::NAME | Scripts::NAME) {
                return Err(format!("{name:?} is not a component a save keeps"));
            }
            if self.components[..i].contains(name) {
                return Err(format!("{name} is listed twice"));
            }
        }
        for (i, name) in self.properties.iter().enumerate() {
            if !valid_property_name(name) {
                return Err(format!("{name:?} is not a property name: 1 to 64 bytes without : or control characters"));
            }
            if self.properties[..i].contains(name) {
                return Err(format!("{name} is listed twice"));
            }
        }
        Ok(())
    }
}

/// This object's own Input Map: its scripts and Player Control read their actions from this
/// asset instead of the project's (Project Settings), with its own active map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputMap {
    /// A `.binput` file, relative to the project folder.
    pub asset: String,
    /// The map active when play starts; empty for the asset's own starting map.
    #[serde(default)]
    pub start: String,
}

impl SceneComponent for InputMap {
    const NAME: &'static str = "inputMap";
    const LABEL: &'static str = "Input Map";
    const MENU: &'static str = "Input/Input Map";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("asset", &self.asset, &["binput"])?;
        if self.start.len() > 64 || !self.start.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("start must be a map name: up to 64 letters, digits or _".to_owned());
        }
        Ok(())
    }
}

/// Particles: many small images (or shapes) that start from the object, move, change size and
/// colour over their life, and go. The engine simulates them while the game plays, and the Scene
/// view plays the selected emitter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParticleEmitter {
    /// Starts emitting when the game starts; scripts start and stop it otherwise.
    pub playing: bool,
    /// Starts again at the end of each cycle; off, it emits for one cycle.
    pub looping: bool,
    /// Seconds in a cycle.
    pub duration: f32,
    /// Particles a second.
    pub rate: f32,
    /// Particles at once at the start of each cycle.
    pub burst: u32,
    /// Most particles alive at once.
    pub max_particles: u32,
    /// Where particles start: `point`, `sphere`, `cone`, `box`, or `surface` (on the surface of
    /// the object's own Mesh, its model or its shape, moving out along it).
    pub shape: String,
    /// The sphere's radius, or the cone's at its base.
    pub radius: f32,
    /// How wide the cone opens, degrees from its axis (the object's +Y).
    pub angle: f32,
    /// The box's size.
    pub box_size: [f32; 3],
    /// Shortest and longest life, seconds.
    pub lifetime: [f32; 2],
    /// Slowest and fastest start, units a second.
    pub speed: [f32; 2],
    /// How much gravity pulls them: 1 as falling things do, 0 not at all, less than 0 up.
    pub gravity: f32,
    /// How fast air slows them, 0 for not at all.
    pub drag: f32,
    pub start_size: f32,
    pub middle_size: f32,
    pub end_size: f32,
    pub start_color: [f32; 4],
    pub middle_color: [f32; 4],
    pub end_color: [f32; 4],
    /// Size over life as points (`at` 0 to 1 through the life); when there are any, they are used
    /// instead of the start, middle and end size.
    #[serde(default)]
    pub size_keys: Vec<SizeKey>,
    /// Colour over life as points, used instead of the start, middle and end colour when there are any.
    #[serde(default)]
    pub color_keys: Vec<ColorKey>,
    /// Slowest and fastest spin, degrees a second.
    pub spin: [f32; 2],
    /// How they draw: `sprite` (facing the camera), `stretched` (along their motion) or `mesh`.
    pub render: String,
    /// The image of a sprite, relative to the project folder; empty for a soft dot.
    pub image: String,
    /// The image as a grid of frames shown one after another over each particle's life.
    pub flipbook_columns: u32,
    pub flipbook_rows: u32,
    /// The shape a `mesh` particle is.
    pub mesh_shape: Shape,
    /// A material graph (`.bmaterial`) for the particles; empty for their colour and image.
    pub material: String,
    /// `alpha` blends them over what is behind; `additive` adds their light (fire, sparks).
    pub blend: String,
    /// `world`: particles stay where they started as the object moves; `local`: they move with it.
    pub space: String,
    /// Where the particles draw among sprites, as a Sprite's layer and order do, in a game that
    /// draws them as sprites (one without 3D Drawing).
    #[serde(default)]
    pub layer: i32,
    #[serde(default)]
    pub order: i32,
    /// Moves and draws the particles on the GPU, so an emitter can keep up to
    /// [`MAX_GPU_PARTICLES`] alive: the CPU only starts them. Particles drawn as shapes, with a
    /// material graph, or as sprites in a game without 3D Drawing stay on the CPU.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_gpu: bool,
}

impl ParticleEmitter {
    /// Whether its particles move and draw on the GPU (see [`ParticleEmitter::on_gpu`]).
    pub fn runs_on_gpu(&self) -> bool {
        self.on_gpu && self.render != "mesh" && self.material.is_empty()
    }
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            playing: true,
            looping: true,
            duration: 5.0,
            rate: 10.0,
            burst: 0,
            max_particles: 500,
            shape: "cone".to_owned(),
            radius: 0.2,
            angle: 25.0,
            box_size: [1.0, 1.0, 1.0],
            lifetime: [1.5, 2.5],
            speed: [1.0, 2.0],
            gravity: 0.0,
            drag: 0.0,
            start_size: 0.2,
            middle_size: 0.25,
            end_size: 0.1,
            start_color: [1.0, 1.0, 1.0, 1.0],
            middle_color: [1.0, 1.0, 1.0, 0.8],
            end_color: [1.0, 1.0, 1.0, 0.0],
            size_keys: Vec::new(),
            color_keys: Vec::new(),
            spin: [0.0, 0.0],
            render: "sprite".to_owned(),
            image: String::new(),
            flipbook_columns: 1,
            flipbook_rows: 1,
            mesh_shape: Shape::Cube,
            material: String::new(),
            blend: "alpha".to_owned(),
            space: "world".to_owned(),
            layer: 0,
            order: 0,
            on_gpu: false,
        }
    }
}

/// A point of a particle's size over its life.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeKey {
    /// 0 at the start of the life, 1 at its end.
    pub at: f32,
    pub size: f32,
}

/// A point of a particle's colour over its life.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorKey {
    pub at: f32,
    /// Linear RGBA, each 0 to 1.
    pub color: [f32; 4],
}

/// Most points in a size or colour curve.
pub const MAX_KEYS: usize = 16;

/// Most particles one emitter may keep alive.
pub const MAX_PARTICLES: u32 = 10_000;

/// Most particles one emitter on the GPU may keep alive.
pub const MAX_GPU_PARTICLES: u32 = 1_000_000;

impl SceneComponent for ParticleEmitter {
    const NAME: &'static str = "particleEmitter";
    const LABEL: &'static str = "Particle Emitter";
    const MENU: &'static str = "Effects/Particle Emitter";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        let range = |name: &str, v: f32, low: f32, high: f32| {
            if v.is_finite() && (low..=high).contains(&v) { Ok(()) } else { Err(format!("{name} must be between {low} and {high}")) }
        };
        range("duration", self.duration, 0.01, 3600.0)?;
        let (most, fastest) = if self.on_gpu { (MAX_GPU_PARTICLES, 1_000_000.0) } else { (MAX_PARTICLES, 10_000.0) };
        range("rate", self.rate, 0.0, fastest)?;
        if self.burst > most || self.max_particles > most {
            return Err(format!("burst and maxParticles are at most {most}{}", if self.on_gpu { "" } else { " (more on the GPU)" }));
        }
        range("radius", self.radius, 0.0, 10_000.0)?;
        range("angle", self.angle, 0.0, 180.0)?;
        for v in self.box_size {
            range("boxSize", v, 0.0, 10_000.0)?;
        }
        for (name, [low, high], top) in [("lifetime", self.lifetime, 3600.0), ("speed", self.speed, 10_000.0), ("spin", self.spin, 100_000.0)] {
            let bottom = if name == "spin" { -top } else { 0.0 };
            range(name, low, bottom, top)?;
            range(name, high, bottom, top)?;
            if high < low {
                return Err(format!("{name}: the second number is the larger"));
            }
        }
        if self.lifetime[1] <= 0.0 {
            return Err("lifetime must be more than 0".to_owned());
        }
        range("gravity", self.gravity, -100.0, 100.0)?;
        range("drag", self.drag, 0.0, 100.0)?;
        for v in [self.start_size, self.middle_size, self.end_size] {
            range("size", v, 0.0, 10_000.0)?;
        }
        for c in [self.start_color, self.middle_color, self.end_color] {
            for v in c {
                range("color", v, 0.0, 1.0)?;
            }
        }
        if self.size_keys.len() > MAX_KEYS || self.color_keys.len() > MAX_KEYS {
            return Err(format!("sizeKeys and colorKeys hold at most {MAX_KEYS} points each"));
        }
        for key in &self.size_keys {
            range("sizeKeys at", key.at, 0.0, 1.0)?;
            range("sizeKeys size", key.size, 0.0, 10_000.0)?;
        }
        for key in &self.color_keys {
            range("colorKeys at", key.at, 0.0, 1.0)?;
            for v in key.color {
                range("colorKeys color", v, 0.0, 1.0)?;
            }
        }
        if !(1..=64).contains(&self.flipbook_columns) || !(1..=64).contains(&self.flipbook_rows) {
            return Err("flipbookColumns and flipbookRows are 1 to 64".to_owned());
        }
        if ![self.layer, self.order].iter().all(|n| (-MAX_SPRITE_ORDER..=MAX_SPRITE_ORDER).contains(n)) {
            return Err(format!("layer and order must be between -{MAX_SPRITE_ORDER} and {MAX_SPRITE_ORDER}"));
        }
        for (field, value) in [("shape", &self.shape), ("render", &self.render), ("blend", &self.blend), ("space", &self.space)] {
            if !Self::options(field).contains(&value.as_str()) {
                return Err(format!("{field} is one of {}", Self::options(field).join(", ")));
            }
        }
        file_field("image", &self.image, &["png", "jpg", "jpeg"])?;
        file_field("material", &self.material, &["bmaterial"])
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "shape" => &["point", "sphere", "cone", "box", "surface"],
            "render" => &["sprite", "stretched", "mesh"],
            "blend" => &["alpha", "additive"],
            "space" => &["world", "local"],
            _ => &[],
        }
    }
}

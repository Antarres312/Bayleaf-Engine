//! Terrain and Scattering (`docs/roadmap.md`, M15): the components a scene stores. The height map
//! itself is a file of its own next to the scene (`.bterrain`, see `bayleaf-terrain`); drawing,
//! sculpting, painting, scattering and collision are the terrain module's (the engine's `terrain`
//! feature). Without the module the components stay as written and draw nothing.

use serde::{Deserialize, Serialize};

use crate::components::{SceneComponent, Shape, file_field};

/// Extension of height map files.
pub const EXTENSION: &str = "bterrain";

/// Most material layers a Terrain blends (the shader reads four images).
pub const MAX_LAYERS: usize = 4;
/// Most kinds a Scatter places.
pub const MAX_SCATTER_LAYERS: usize = 16;
/// Most painted instances one Scatter keeps.
pub const MAX_PAINTED: usize = 200_000;

/// One material a Terrain is painted with: an image repeated across the ground, tinted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainLayer {
    /// What the painting brush calls it.
    pub name: String,
    /// A PNG or JPEG, relative to the project folder; empty for the colour alone.
    #[serde(default)]
    pub image: String,
    /// Linear RGBA the image is multiplied by.
    pub color: [f32; 4],
    /// World units one copy of the image covers.
    pub tiling: f32,
    /// 0 for a mirror finish, 1 for fully rough.
    #[serde(default = "rough")]
    pub roughness: f32,
    /// A normal map (PNG or JPEG, relative to the project folder) giving the layer's surface its
    /// small bumps, repeated as the image is; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub normal: String,
}

fn rough() -> f32 {
    0.9
}

impl TerrainLayer {
    pub fn new(name: &str, color: [f32; 4]) -> Self {
        Self { name: name.to_owned(), image: String::new(), color, tiling: 4.0, roughness: rough(), normal: String::new() }
    }
}

/// Ground shaped by a height map and painted with up to four material layers. The map is a file of
/// its own next to the scene (`heights`, made by `terrain.create`), sculpted and painted in the
/// Scene view or by `terrain.sculpt` and `terrain.paint`. It lies on the object's XZ plane,
/// centred on it, from height 0 (a map value of 0) up to `height`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Terrain {
    /// The height map (`.bterrain`), relative to the project folder; empty until one is made, and
    /// then the terrain is flat. A field left out of a scene file takes its default.
    pub heights: String,
    /// Width along X and depth along Z, in world units.
    pub size: [f32; 2],
    /// How high a map value of 1 stands, in world units.
    pub height: f32,
    /// Height map cells along each side of a drawn chunk: the terrain is drawn, culled and made
    /// simpler with distance chunk by chunk.
    pub chunk_cells: u32,
    /// The materials it is painted with, blended by the map's weights (the first covers all of a
    /// new map).
    pub layers: Vec<TerrainLayer>,
    /// Physics collides with it (a height field) when the 3D Physics module is on.
    pub collision: bool,
}

/// Fewest and most height map cells along a chunk's side.
pub const CHUNK_CELLS: (u32, u32) = (4, 256);
/// Widest terrain side, in world units.
pub const MAX_SIZE: f32 = 100_000.0;

impl Default for Terrain {
    fn default() -> Self {
        Self {
            heights: String::new(),
            size: [64.0, 64.0],
            height: 16.0,
            chunk_cells: 32,
            layers: vec![TerrainLayer::new("Grass", [0.28, 0.45, 0.18, 1.0]), TerrainLayer::new("Rock", [0.42, 0.4, 0.37, 1.0])],
            collision: true,
        }
    }
}

impl SceneComponent for Terrain {
    const NAME: &'static str = "terrain";
    const LABEL: &'static str = "Terrain";
    const MENU: &'static str = "World/Terrain";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        file_field("heights", &self.heights, &[EXTENSION])?;
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= MAX_SIZE) {
            return Err(format!("size must be more than 0 and at most {MAX_SIZE} each way"));
        }
        if !(self.height.is_finite() && (0.0..=MAX_SIZE).contains(&self.height)) {
            return Err(format!("height must be between 0 and {MAX_SIZE}"));
        }
        if !(CHUNK_CELLS.0..=CHUNK_CELLS.1).contains(&self.chunk_cells) {
            return Err(format!("chunk cells must be between {} and {}", CHUNK_CELLS.0, CHUNK_CELLS.1));
        }
        if self.layers.is_empty() || self.layers.len() > MAX_LAYERS {
            return Err(format!("a terrain has 1 to {MAX_LAYERS} layers"));
        }
        for layer in &self.layers {
            if layer.name.len() > 128 {
                return Err("a layer's name is at most 128 bytes".to_owned());
            }
            file_field("image", &layer.image, &["png", "jpg", "jpeg"])?;
            file_field("normal", &layer.normal, &["png", "jpg", "jpeg"])?;
            if !layer.color.iter().all(|c| (0.0..=1.0).contains(c)) {
                return Err("a layer's colour values must be between 0 and 1".to_owned());
            }
            if !(layer.tiling.is_finite() && (0.01..=10_000.0).contains(&layer.tiling)) {
                return Err("a layer's tiling must be between 0.01 and 10000".to_owned());
            }
            if !(0.0..=1.0).contains(&layer.roughness) {
                return Err("a layer's roughness must be between 0 and 1".to_owned());
            }
        }
        Ok(())
    }
}

/// One kind of thing a Scatter places: trees, grass or rocks, say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScatterLayer {
    /// What the painting brush calls it.
    pub name: String,
    /// A model (`.glb`, `.gltf`, `.obj`, `.fbx`), relative to the project folder: one of the basic
    /// shapes' files in its `shapes` folder ([`Shape::model`], standing on the ground rather than
    /// half in it) or any other. Empty, or a model that cannot be read, draws a cube.
    #[serde(default)]
    pub model: String,
    /// Linear RGBA; with a model, it tints the model's own colour.
    pub color: [f32; 4],
    /// How many are scattered over each 100 square units of the object's ground (its Terrain, or
    /// its `area`); 0 places only painted ones.
    pub density: f32,
    /// Smallest and largest size, picked at random for each.
    pub scale: [f32; 2],
    /// From how far away they start to fade, and where they are gone, in world units.
    pub fade: [f32; 2],
    /// Steepest ground (degrees from flat) density scattering places them on.
    pub max_slope: f32,
    /// Lean with the ground instead of standing upright.
    #[serde(default)]
    pub follow_slope: bool,
    /// Scattered only where this layer of the object's Terrain is painted (more where more of it);
    /// empty for anywhere.
    #[serde(default)]
    pub on_layer: String,
    /// How far the wind sways them: their tops move about this share of their height (0 to 1);
    /// 0 keeps them still. Still pictures (time 0) show them at rest.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wind: f32,
    /// From how far away (world units) each is drawn as a flat card standing upright and turned
    /// to the camera, cheaper than its model; 0 never.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub card_distance: f32,
    /// A picture (PNG or JPEG, relative to the project folder) the card shows, its see-through
    /// parts left out; empty for a card of the layer's colour.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub card_image: String,
    /// With 3D physics, each stands as a fixed upright cylinder of this radius at size 1 (world
    /// units), as tall as its model; 0 for none. Built when physics starts, like a Terrain's ground.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub collision_radius: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

impl ScatterLayer {
    /// A layer of `model`, as a Mesh names it.
    pub fn new(name: &str, model: &str, color: [f32; 4]) -> Self {
        Self {
            name: name.to_owned(),
            model: model.to_owned(),
            color,
            density: 0.0,
            scale: [0.8, 1.2],
            fade: [60.0, 80.0],
            max_slope: 35.0,
            follow_slope: false,
            on_layer: String::new(),
            wind: 0.0,
            card_distance: 0.0,
            card_image: String::new(),
            collision_radius: 0.0,
        }
    }
}

/// Trees, grass and rocks spread over the object: scattered by each layer's density over its
/// Terrain (or, without one, over `area` on its XZ plane), and painted by hand in the Scene view or
/// by `scatter.paint`. They are drawn instanced, and fade out with distance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Scatter {
    pub layers: Vec<ScatterLayer>,
    /// Without a Terrain on the object: the width (X) and depth (Z) density scattering covers,
    /// centred on the object.
    pub area: [f32; 2],
    /// Picks where density scattering places things; another number, other places.
    pub seed: u32,
    /// Painted ones, each `[layer, x, y, z, turn, scale]`: its layer's index, where it stands in
    /// the object's space, its turn about the up axis in degrees, and its size.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub painted: Vec<[f32; 6]>,
    /// Which way the surface faced under each painted one that was dropped onto a surface (scene
    /// format 62): `painted`'s order, a direction in the object's space, `[0, 0, 0]` where none
    /// was kept (on a Terrain, which gives its own). It may be shorter than `painted`: those past
    /// its end have none. A layer that follows the slope leans with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub painted_up: Vec<[f32; 3]>,
}

impl Default for Scatter {
    fn default() -> Self {
        Self {
            layers: vec![ScatterLayer::new("Rocks", &Shape::Sphere.model(), [0.45, 0.43, 0.4, 1.0])],
            area: [20.0, 20.0],
            seed: 1,
            painted: Vec::new(),
            painted_up: Vec::new(),
        }
    }
}

impl Scatter {
    /// The up kept for painted one `i` (see [`Scatter::painted_up`]), when one was.
    pub fn painted_up_of(&self, i: usize) -> Option<[f32; 3]> {
        self.painted_up.get(i).copied().filter(|u| u.iter().any(|v| *v != 0.0))
    }
}

impl SceneComponent for Scatter {
    const NAME: &'static str = "scatter";
    const LABEL: &'static str = "Scatter";
    const MENU: &'static str = "World/Scatter";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.layers.len() > MAX_SCATTER_LAYERS {
            return Err(format!("a scatter has at most {MAX_SCATTER_LAYERS} layers"));
        }
        if !self.area.iter().all(|s| s.is_finite() && (0.0..=MAX_SIZE).contains(s)) {
            return Err(format!("area must be between 0 and {MAX_SIZE} each way"));
        }
        for layer in &self.layers {
            if layer.name.len() > 128 || layer.on_layer.len() > 128 {
                return Err("a layer's name is at most 128 bytes".to_owned());
            }
            file_field("model", &layer.model, &["glb", "gltf", "obj", "fbx"])?;
            if !layer.color.iter().all(|c| (0.0..=1.0).contains(c)) {
                return Err("a layer's colour values must be between 0 and 1".to_owned());
            }
            if !(layer.density.is_finite() && (0.0..=10_000.0).contains(&layer.density)) {
                return Err("a layer's density must be between 0 and 10000".to_owned());
            }
            let [small, large] = layer.scale;
            if !(small.is_finite() && large.is_finite() && small > 0.0 && small <= large && large <= 1000.0) {
                return Err("a layer's scale is a smallest and a largest size, more than 0 and at most 1000".to_owned());
            }
            let [start, end] = layer.fade;
            if !(start.is_finite() && end.is_finite() && start >= 0.0 && start <= end && end <= 100_000.0) {
                return Err("a layer's fade is a start and an end distance, the end no nearer than the start".to_owned());
            }
            if !(layer.max_slope.is_finite() && (0.0..=90.0).contains(&layer.max_slope)) {
                return Err("a layer's steepest slope must be between 0 and 90 degrees".to_owned());
            }
            if !(0.0..=1.0).contains(&layer.wind) {
                return Err("a layer's wind must be between 0 and 1".to_owned());
            }
            if !(0.0..=100_000.0).contains(&layer.card_distance) {
                return Err("a layer's card distance must be between 0 and 100000".to_owned());
            }
            file_field("cardImage", &layer.card_image, &["png", "jpg", "jpeg"])?;
            if !(0.0..=1000.0).contains(&layer.collision_radius) {
                return Err("a layer's collision radius must be between 0 and 1000".to_owned());
            }
        }
        if self.painted.len() > MAX_PAINTED {
            return Err(format!("a scatter keeps at most {MAX_PAINTED} painted ones"));
        }
        for p in &self.painted {
            if !p.iter().all(|v| v.is_finite()) || p[0] < 0.0 || p[0].fract() != 0.0 || p[5] <= 0.0 {
                return Err("a painted one is [layer, x, y, z, turn, scale]: finite, a whole layer number and a size more than 0".to_owned());
            }
        }
        if self.painted_up.len() > self.painted.len() {
            return Err("paintedUp has at most one direction for each painted one".to_owned());
        }
        if !self.painted_up.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0e6) {
            return Err("paintedUp's directions must be finite numbers".to_owned());
        }
        Ok(())
    }
}

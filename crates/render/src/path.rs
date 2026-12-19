//! What a drawing path is: the part of the renderer that draws one kind of thing (3D shapes, or
//! sprites) on the base the renderer gives every path: the frame's values, the instances of every
//! drawn item, the meshes, the images and the targets.
//!
//! A frame draws in stages, and each path draws its items of a stage in the order it gives them.
//! The instances follow the same order, so each run of a path's items is one span of instances.
//! The paths are crates of their own (`bayleaf-render3d`, `bayleaf-render2d`); this module is what
//! they draw with.

use std::collections::HashMap;

use crate::extract::{DrawItem, Frame};
use crate::material::CompiledMaterial;

pub use crate::extract::item_bounds;
pub use crate::gpu::{
    DEPTH_FORMAT, Globals, GpuMesh, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, Light2dRaw, LightRaw, MAX_SHADOW_LAYERS, MAX_SHADOW_LIGHTS,
    OUTLINE_NORMAL_ATTRIBUTES, OUTLINE_VERTEX_ATTRIBUTES, OutlineBuffers, SHADOW_FORMAT, TextureKey, VERTEX_ATTRIBUTES, indices, mesh_key,
    shadow_compare_in_shader, shadow_map, shadow_sampler, texture_key, with_common,
};
pub use crate::mesh::Vertex;
pub use crate::post::SURFACE_FORMATS;

/// Makes a drawing path for a renderer: [`crate::Renderer::new`] takes the paths it draws with.
pub type PathMaker = fn(&wgpu::Device, &Layouts<'_>) -> Box<dyn DrawPath>;

/// The stages of the scene pass, in the order they draw. The editor's ground grid draws between
/// [`Stage::Opaque`] and [`Stage::World`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Behind everything, before any shape: the sky.
    Background,
    /// Shapes that hide what is behind them, writing depth.
    Opaque,
    /// Flat things in the world, hidden by the opaque shapes in front of them.
    World,
    /// Shapes blended over what is behind them, back to front.
    Transparent,
    /// Over the whole scene.
    Overlay,
}

impl Stage {
    pub const ALL: [Stage; 5] = [Stage::Background, Stage::Opaque, Stage::World, Stage::Transparent, Stage::Overlay];
}

/// Draw calls and triangles.
pub type Drawn = (u32, u64);

/// The layouts a path makes its pipelines with, and the samples per pixel they draw with.
pub struct Layouts<'a> {
    /// Group 0 the frame's values, group 1 [`Self::light`], group 2 an item's images.
    pub scene: &'a wgpu::PipelineLayout,
    pub globals: &'a wgpu::BindGroupLayout,
    /// The scene's light group (group 1): a depth-array image and a comparison sampler.
    pub light: &'a wgpu::BindGroupLayout,
    pub samples: u32,
}

/// What the base keeps on the GPU for every path while a frame draws.
pub struct Shared<'a> {
    pub frame: &'a Frame,
    pub globals: &'a wgpu::BindGroup,
    pub instances: &'a wgpu::Buffer,
    pub meshes: &'a Meshes,
    pub images: &'a HashMap<TextureKey, wgpu::BindGroup>,
}

impl Shared<'_> {
    /// The GPU mesh an item draws.
    pub fn mesh(&self, item: &DrawItem) -> Option<&GpuMesh> {
        self.meshes.of(item)
    }

    /// The image group an item draws with.
    pub fn images(&self, item: &DrawItem) -> Option<&wgpu::BindGroup> {
        self.images.get(&texture_key(item))
    }
}

/// The built-in shapes and the uploaded models.
pub struct Meshes {
    pub(crate) shapes: Vec<(bayleaf_scene::components::Shape, GpuMesh)>,
    pub(crate) models: HashMap<u64, GpuMesh>,
}

impl Meshes {
    pub fn of(&self, item: &DrawItem) -> Option<&GpuMesh> {
        match &item.mesh {
            Some(mesh) => self.models.get(&mesh.id),
            None => self.shapes.iter().find(|(s, _)| *s == item.shape).map(|(_, m)| m),
        }
    }
}

/// A path's items of one stage, in the order they draw, and the first of their instances.
pub struct Placed<'a> {
    pub stage: Stage,
    pub items: Vec<&'a DrawItem>,
    pub first: u32,
}

/// One drawing path.
pub trait DrawPath {
    /// Before anything is drawn: makes what this frame needs (pipelines of new materials, a shadow
    /// map of the asked size) and writes what changed to the GPU.
    fn prepare(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, _layouts: &Layouts<'_>, _frame: &Frame) {}

    /// After [`Self::prepare`]: which of the frame's items are hidden behind others, by their place
    /// in its items (empty when none are, or hiding is off). A path leaves them out of what the
    /// camera sees; they still cast shadows.
    fn hide(&mut self, _hidden: &[bool]) {}

    /// Writes this path's part of the frame's values.
    fn globals(&self, _frame: &Frame, _globals: &mut Globals) {}

    /// This path's items of `stage`, in the order they draw.
    fn items<'a>(&self, _stage: Stage, _frame: &'a Frame) -> Vec<&'a DrawItem> {
        Vec::new()
    }

    /// Passes before the scene pass (shadow maps), given where this path's items were placed.
    fn before_scene(&self, _queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _shared: &Shared<'_>, _placed: &[Placed<'_>]) {}

    /// After the scene pass, before post-processing (in pictures that fill their shapes): passes
    /// that read the scene's depth and draw over its colour (`target`'s
    /// [`crate::RenderTarget::scene_color`]), such as material outlines drawn as a band round a
    /// mask of their shapes. The scene pass's bind groups are not kept: a pass sets its own.
    fn after_scene(
        &self,
        _device: &wgpu::Device,
        _encoder: &mut wgpu::CommandEncoder,
        _shared: &Shared<'_>,
        _placed: &[Placed<'_>],
        _target: &crate::RenderTarget,
        _drawn: &mut Drawn,
    ) {
    }

    /// The scene's light group, when this path makes one.
    fn light_group(&self) -> Option<&wgpu::BindGroup> {
        None
    }

    /// Draws `items` of `stage`, whose instances start at `first`. Called at every stage, also
    /// with no items.
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, items: &[&DrawItem], first: u32, drawn: &mut Drawn);

    /// For screen reflections, after the scene pass: draws its opaque `items` (whose instances
    /// start at `first`) the camera sees into the surface buffers, with pipelines whose fragment
    /// stage writes [`SURFACE_FORMATS`] and depth (single-sampled). Paths whose shapes reflect
    /// nothing draw none.
    fn draw_surfaces(&self, _pass: &mut wgpu::RenderPass<'_>, _shared: &Shared<'_>, _items: &[&DrawItem], _first: u32) {}

    /// Why the GPU refused the last material shader it was given, if it refused one.
    fn material_error(&self) -> Option<&str> {
        None
    }

    /// Whether the GPU refused `material`'s shader.
    fn refused(&self, _material: &CompiledMaterial) -> bool {
        false
    }
}

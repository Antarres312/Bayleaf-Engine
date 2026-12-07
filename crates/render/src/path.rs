//! What a drawing path is: the part of the renderer that draws one kind of thing (3D shapes, or
//! sprites) on the base the renderer gives every path: the frame's values, the instances of every
//! drawn item, the meshes, the images and the targets.
//!
//! A frame draws in stages, and each path draws its items of a stage in the order it gives them.
//! The instances follow the same order, so each run of a path's items is one span of instances.

use std::collections::HashMap;

use crate::extract::{DrawItem, Frame};
use crate::gpu::{Globals, GpuMesh, TextureKey, texture_key};
use crate::material::CompiledMaterial;

/// The stages of the scene pass, in the order they draw. The editor's ground grid draws between
/// [`Stage::Opaque`] and [`Stage::World`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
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
    pub(crate) const ALL: [Stage; 5] = [Stage::Background, Stage::Opaque, Stage::World, Stage::Transparent, Stage::Overlay];
}

/// Draw calls and triangles.
pub(crate) type Drawn = (u32, u64);

/// The layouts a path makes its pipelines with, and the samples per pixel they draw with.
pub(crate) struct Layouts<'a> {
    /// Group 0 the frame's values, group 1 [`Self::light`], group 2 an item's images.
    pub(crate) scene: &'a wgpu::PipelineLayout,
    pub(crate) globals: &'a wgpu::BindGroupLayout,
    /// The scene's light group (group 1): a depth-array image and a comparison sampler.
    pub(crate) light: &'a wgpu::BindGroupLayout,
    pub(crate) samples: u32,
}

/// What the base keeps on the GPU for every path while a frame draws.
pub(crate) struct Shared<'a> {
    pub(crate) frame: &'a Frame,
    pub(crate) globals: &'a wgpu::BindGroup,
    pub(crate) instances: &'a wgpu::Buffer,
    pub(crate) meshes: &'a Meshes,
    pub(crate) images: &'a HashMap<TextureKey, wgpu::BindGroup>,
}

impl Shared<'_> {
    /// The GPU mesh an item draws.
    pub(crate) fn mesh(&self, item: &DrawItem) -> Option<&GpuMesh> {
        self.meshes.of(item)
    }

    /// The image group an item draws with.
    pub(crate) fn images(&self, item: &DrawItem) -> Option<&wgpu::BindGroup> {
        self.images.get(&texture_key(item))
    }
}

/// The built-in shapes and the uploaded models.
pub(crate) struct Meshes {
    pub(crate) shapes: Vec<(bayleaf_scene::components::Shape, GpuMesh)>,
    pub(crate) models: HashMap<u64, GpuMesh>,
}

impl Meshes {
    pub(crate) fn of(&self, item: &DrawItem) -> Option<&GpuMesh> {
        match &item.mesh {
            Some(mesh) => self.models.get(&mesh.id),
            None => self.shapes.iter().find(|(s, _)| *s == item.shape).map(|(_, m)| m),
        }
    }
}

/// A path's items of one stage, in the order they draw, and the first of their instances.
pub(crate) struct Placed<'a> {
    pub(crate) stage: Stage,
    pub(crate) items: Vec<&'a DrawItem>,
    pub(crate) first: u32,
}

/// One drawing path.
pub(crate) trait DrawPath {
    /// Before anything is drawn: makes what this frame needs (pipelines of new materials, a shadow
    /// map of the asked size).
    fn prepare(&mut self, _device: &wgpu::Device, _layouts: &Layouts<'_>, _frame: &Frame) {}

    /// Writes this path's part of the frame's values.
    fn globals(&self, _frame: &Frame, _globals: &mut Globals) {}

    /// This path's items of `stage`, in the order they draw.
    fn items<'a>(&self, _stage: Stage, _frame: &'a Frame) -> Vec<&'a DrawItem> {
        Vec::new()
    }

    /// Passes before the scene pass (shadow maps), given where this path's items were placed.
    fn before_scene(&self, _queue: &wgpu::Queue, _encoder: &mut wgpu::CommandEncoder, _shared: &Shared<'_>, _placed: &[Placed<'_>]) {}

    /// The scene's light group, when this path makes one.
    fn light_group(&self) -> Option<&wgpu::BindGroup> {
        None
    }

    /// Draws `items` of `stage`, whose instances start at `first`. Called at every stage, also
    /// with no items.
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, items: &[&DrawItem], first: u32, drawn: &mut Drawn);

    /// Why the GPU refused the last material shader it was given, if it refused one.
    fn material_error(&self) -> Option<&str> {
        None
    }

    /// Whether the GPU refused `material`'s shader.
    fn refused(&self, _material: &CompiledMaterial) -> bool {
        false
    }
}

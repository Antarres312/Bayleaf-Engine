//! The 2D drawing path: sprites, drawn by their own pipelines after the 3D scene's opaque shapes.
//! A sprite in the world is hidden by 3D shapes in front of it; an overlay sprite draws over the
//! whole 3D scene. Either way sprites draw by layer, then by order in the layer, then farthest first,
//! so a 2D game sets what covers what instead of leaving it to distances.

use std::cmp::Ordering;

use bayleaf_core::math::Vec3;

use crate::extract::{DrawItem, SpriteOrder};
use crate::gpu::{DEPTH_FORMAT, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, VERTEX_ATTRIBUTES, with_common};
use crate::mesh::Vertex;

/// The pipelines of the 2D path: sprites in the world, and sprites over the 3D scene.
pub(crate) struct SpritePipelines {
    pub(crate) world: wgpu::RenderPipeline,
    pub(crate) overlay: wgpu::RenderPipeline,
}

impl SpritePipelines {
    /// `layout` is the scene's pipeline layout: the frame's values in group 0, images in group 2.
    pub(crate) fn new(device: &wgpu::Device, layout: &wgpu::PipelineLayout, samples: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf sprite shader"),
            source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/sprite.wgsl")).into()),
        });
        Self { world: pipeline(device, layout, &shader, false, samples), overlay: pipeline(device, layout, &shader, true, samples) }
    }

    pub(crate) fn of(&self, order: SpriteOrder) -> &wgpu::RenderPipeline {
        if order.overlay { &self.overlay } else { &self.world }
    }
}

/// Sprites in the order they draw: those in the world first, then overlays; within each, by layer,
/// then order in the layer, then farthest from `eye` first.
pub(crate) fn sorted<'a>(items: impl Iterator<Item = &'a DrawItem>, eye: Vec3) -> Vec<&'a DrawItem> {
    let mut sprites: Vec<&DrawItem> = items.filter(|i| i.sprite.is_some()).collect();
    sprites.sort_by(|a, b| draw_order(a, b, eye));
    sprites
}

fn draw_order(a: &DrawItem, b: &DrawItem, eye: Vec3) -> Ordering {
    let (x, y) = (a.sprite.unwrap_or_default(), b.sprite.unwrap_or_default());
    let far = |item: &DrawItem| item.model.w_axis.truncate().distance_squared(eye);
    (x.overlay, x.layer, x.order).cmp(&(y.overlay, y.layer, y.order)).then_with(|| far(b).total_cmp(&far(a)))
}

fn pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, overlay: bool, samples: u32) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if overlay { "bayleaf sprite overlay" } else { "bayleaf sprite" }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &VERTEX_ATTRIBUTES,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                }),
            ],
        },
        // Seen from both sides.
        primitive: wgpu::PrimitiveState::default(),
        // Sprites write no depth, so the order above decides what covers what; one in the world is
        // still hidden by the 3D shapes in front of it, an overlay by nothing.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(if overlay { wgpu::CompareFunction::Always } else { wgpu::CompareFunction::LessEqual }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..wgpu::MultisampleState::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

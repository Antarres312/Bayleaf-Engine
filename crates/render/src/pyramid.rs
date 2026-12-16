//! Smaller copies of a picture, each level half the size of the one before (`shaders/pyramid.wgsl`):
//! of a depth, the nearest depth of each cell, which screen reflections walk their rays through; of
//! a colour, its average, which blurred reflections read.

use crate::gpu::HDR_FORMAT;

/// The format of a depth pyramid's levels: plain 32-bit numbers, which every backend draws into.
pub(crate) const NEAREST_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The levels of a pyramid over a picture of `width` × `height`, down to one texel, at most `most`.
pub(crate) fn levels(width: u32, height: u32, most: u32) -> u32 {
    (width.max(height).max(1).ilog2() + 1).clamp(1, most.max(1))
}

/// The views of each level of `texture` (of layer `layer`), to draw into one and read the one before.
pub(crate) fn level_views(texture: &wgpu::Texture, layer: u32) -> Vec<wgpu::TextureView> {
    (0..texture.mip_level_count())
        .map(|level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect()
}

/// The pipelines that make the levels.
pub(crate) struct Pyramid {
    layout: wgpu::BindGroupLayout,
    depth: wgpu::RenderPipeline,
    nearest: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
}

impl Pyramid {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf pyramid layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf pyramid shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/pyramid.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf pyramid pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |entry: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self { depth: make("fs_depth", NEAREST_FORMAT), nearest: make("fs_nearest", NEAREST_FORMAT), down: make("fs_down", HDR_FORMAT), layout }
    }

    fn pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        source: &wgpu::TextureView,
        into: &wgpu::TextureView,
    ) {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf pyramid group"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf pyramid pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: into,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The nearest-depth pyramid of `depth` (a single-sampled depth) into `levels` (the views of
    /// each level of a [`NEAREST_FORMAT`] texture).
    pub(crate) fn nearest(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, levels: &[wgpu::TextureView]) {
        let Some(first) = levels.first() else { return };
        self.pass(device, encoder, &self.depth, depth, first);
        for pair in levels.windows(2) {
            self.pass(device, encoder, &self.nearest, &pair[0], &pair[1]);
        }
    }

    /// The smaller levels of a colour pyramid whose first level is drawn (`levels`, the views of
    /// each level of an [`HDR_FORMAT`] texture).
    pub(crate) fn blur(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, levels: &[wgpu::TextureView]) {
        for pair in levels.windows(2) {
            self.pass(device, encoder, &self.down, &pair[0], &pair[1]);
        }
    }
}

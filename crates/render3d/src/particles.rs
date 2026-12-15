//! Particle systems on the GPU (see [`bayleaf_render::particle_system`]): each system's ring of
//! started particles kept in a buffer, only its new ones written each frame, and drawn as one
//! instanced call of six vertices a particle, which `particles.wgsl` moves, sizes and colours.
//! A blended system small enough ([`ParticleSystem::sorts`]) has its living particles written
//! farthest first every frame instead, so nearer ones blend over farther ones.

use std::collections::HashMap;

use bayleaf_core::math::Vec3;
use bayleaf_render::Frame;
use bayleaf_render::assets::Image;
use bayleaf_render::particle_system::{GpuParticle, ParticleSystem};
use bayleaf_render::path::{DEPTH_FORMAT, Drawn, HDR_FORMAT, Layouts, with_common};

/// The per-system values the shader reads (`System` in `particles.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SystemRaw {
    model: [[f32; 4]; 4],
    right: [f32; 4],
    up: [f32; 4],
    back: [f32; 4],
    pull: [f32; 4],
    frames: [f32; 4],
}

const PARTICLE_ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2];

/// One system's buffers on the GPU.
struct SystemGpu {
    particles: wgpu::Buffer,
    capacity: usize,
    /// How many of its particles had started when it was last written; 0 after a sorted write,
    /// so an unsorted one writes them all again.
    seen: u64,
    /// The particles to draw: its living ones when sorted, else every slot.
    count: u32,
    uniform: wgpu::Buffer,
    over_life: wgpu::Texture,
    over_life_key: Option<u64>,
    image: u64,
    group: wgpu::BindGroup,
}

pub(crate) struct ParticlePath {
    layout: wgpu::BindGroupLayout,
    /// Blended over what is behind, and adding its light.
    blended: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    systems: HashMap<u64, SystemGpu>,
    images: HashMap<u64, wgpu::TextureView>,
}

impl ParticlePath {
    pub(crate) fn new(device: &wgpu::Device, layouts: &Layouts<'_>) -> Self {
        let texture = |binding, filterable, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf particle system layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<SystemRaw>() as u64),
                    },
                    count: None,
                },
                texture(1, false, wgpu::ShaderStages::VERTEX),
                texture(2, true, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf particles"),
            bind_group_layouts: &[Some(layouts.globals), Some(layouts.light), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf particles"),
            source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/particles.wgsl")).into()),
        });
        let pipeline = |blend: wgpu::BlendState, label| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_particle"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuParticle>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &PARTICLE_ATTRIBUTES,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState { count: layouts.samples, ..wgpu::MultisampleState::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_particle"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blended = pipeline(wgpu::BlendState::ALPHA_BLENDING, "bayleaf particles blended");
        let additive = pipeline(crate::ADDITIVE, "bayleaf particles additive");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf particle sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { layout, blended, additive, sampler, systems: HashMap::new(), images: HashMap::new() }
    }

    /// Writes the frame's systems to the GPU: new systems whole, the others their new particles
    /// and values. Systems the frame no longer has are let go.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        self.systems.retain(|key, _| frame.particle_systems.iter().any(|s| s.key == *key));
        let in_use: Vec<u64> = frame.particle_systems.iter().map(|s| s.image.id).collect();
        self.images.retain(|id, _| in_use.contains(id));
        let view = frame.camera.view;
        // The camera's own axes in the world: particles facing it lie in its right-up plane.
        let right = Vec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x);
        let up = Vec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y);
        let back = Vec3::new(view.x_axis.z, view.y_axis.z, view.z_axis.z);
        for system in &frame.particle_systems {
            self.images.entry(system.image.id).or_insert_with(|| upload_image(device, queue, &system.image));
            let capacity = system.ring.slots.len().max(1);
            let image = system.image.id;
            let renew = self.systems.get(&system.key).is_none_or(|gpu| gpu.capacity != capacity || gpu.image != image);
            if renew {
                let gpu = self.make(device, system, capacity);
                self.systems.insert(system.key, gpu);
            }
            let Some(gpu) = self.systems.get_mut(&system.key) else { continue };
            if system.sorts() {
                let sorted = system.back_to_front(frame.camera.view);
                if !sorted.is_empty() {
                    queue.write_buffer(&gpu.particles, 0, bytemuck::cast_slice(&sorted));
                }
                gpu.count = sorted.len() as u32;
                gpu.seen = 0;
            } else {
                write_particles(queue, gpu, system);
                gpu.count = capacity as u32;
            }
            if gpu.over_life_key != Some(system.over_life_key) {
                let steps = system.over_life.len() as u32 / 2;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &gpu.over_life, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(system.over_life.as_slice()),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(steps * 16), rows_per_image: Some(2) },
                    wgpu::Extent3d { width: steps, height: 2, depth_or_array_layers: 1 },
                );
                gpu.over_life_key = Some(system.over_life_key);
            }
            let raw = SystemRaw {
                model: system.model.to_cols_array_2d(),
                right: right.extend(if system.stretched { 1.0 } else { 0.0 }).to_array(),
                up: up.extend(system.time).to_array(),
                back: back.extend(system.motion.drag).to_array(),
                pull: system.motion.pull.extend(0.0).to_array(),
                frames: [system.frames[0] as f32, system.frames[1] as f32, 0.0, 0.0],
            };
            queue.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&raw));
        }
    }

    fn make(&self, device: &wgpu::Device, system: &ParticleSystem, capacity: usize) -> SystemGpu {
        let particles = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf particles"),
            size: (capacity * std::mem::size_of::<GpuParticle>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf particle system"),
            size: std::mem::size_of::<SystemRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let steps = (system.over_life.len() as u32 / 2).max(1);
        let over_life = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf particle over life"),
            size: wgpu::Extent3d { width: steps, height: 2, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let over_life_view = over_life.create_view(&wgpu::TextureViewDescriptor::default());
        let group = self.images.get(&system.image.id).map(|image| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bayleaf particle system"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&over_life_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(image) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        });
        let group = group.unwrap_or_else(|| {
            // Not reached: the image is uploaded before; a white pixel keeps the group whole.
            let white = upload_image_view(device, None, &Image::new(0, 1, 1, vec![255; 4]));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bayleaf particle system"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&over_life_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&white) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        });
        SystemGpu { particles, capacity, seen: 0, count: 0, uniform, over_life, over_life_key: None, image: system.image.id, group }
    }

    /// Draws every system of the frame, each in one call.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, frame: &Frame, drawn: &mut Drawn) {
        for system in &frame.particle_systems {
            let Some(gpu) = self.systems.get(&system.key).filter(|gpu| gpu.count > 0) else { continue };
            pass.set_pipeline(if system.additive { &self.additive } else { &self.blended });
            pass.set_bind_group(2, &gpu.group, &[]);
            pass.set_vertex_buffer(0, gpu.particles.slice(..));
            pass.draw(0..6, 0..gpu.count);
            drawn.0 += 1;
            drawn.1 += u64::from(gpu.count) * 2;
        }
    }
}

/// Writes the particles started since `gpu` last saw the ring: all of them when it is new, the
/// ring started again, or more started than it holds.
fn write_particles(queue: &wgpu::Queue, gpu: &mut SystemGpu, system: &ParticleSystem) {
    let ring = &system.ring;
    let capacity = ring.slots.len();
    if capacity == 0 || ring.started == gpu.seen {
        return;
    }
    let size = std::mem::size_of::<GpuParticle>() as u64;
    let fresh = ring.started.checked_sub(gpu.seen).filter(|_| gpu.seen > 0);
    match fresh {
        Some(count) if count < capacity as u64 => {
            let from = (gpu.seen % capacity as u64) as usize;
            let to = from + count as usize;
            if to <= capacity {
                queue.write_buffer(&gpu.particles, from as u64 * size, bytemuck::cast_slice(&ring.slots[from..to]));
            } else {
                queue.write_buffer(&gpu.particles, from as u64 * size, bytemuck::cast_slice(&ring.slots[from..]));
                queue.write_buffer(&gpu.particles, 0, bytemuck::cast_slice(&ring.slots[..to - capacity]));
            }
        }
        _ => queue.write_buffer(&gpu.particles, 0, bytemuck::cast_slice(&ring.slots)),
    }
    gpu.seen = ring.started;
}

fn upload_image(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::TextureView {
    upload_image_view(device, Some(queue), image)
}

/// `image` on the GPU, as colour (or as stored for a data image); a white pixel when its pixels
/// do not match its size.
fn upload_image_view(device: &wgpu::Device, queue: Option<&wgpu::Queue>, image: &Image) -> wgpu::TextureView {
    let whole = image.rgba.len() == (image.width as usize) * (image.height as usize) * 4 && image.width > 0 && image.height > 0;
    let (width, height, rgba): (u32, u32, &[u8]) = if whole { (image.width, image.height, &image.rgba) } else { (1, 1, &[255; 4]) };
    let format = if image.data { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::Rgba8UnormSrgb };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf particle image"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if let Some(queue) = queue {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

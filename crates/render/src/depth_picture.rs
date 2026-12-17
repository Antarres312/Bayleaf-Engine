//! What covers the view, read back from the GPU for lines drawn over a rendered picture (the Scene
//! view's collider wires, handles and a light's reach): a small picture of the depth a frame drew
//! ([`DepthPicture`]), so the parts of a line a surface covers can be drawn in another look.
//!
//! [`DepthReader`] reads it: the farthest depth of each block of the target's pixels (and of each
//! pixel's samples), into a picture of at most a set size, copied into a buffer the CPU maps once
//! the GPU is done. The farthest, so a line lying on a surface or passing its edge counts as seen
//! rather than flickering. The editor asks for a picture each frame and uses the newest that has
//! arrived, a frame or so late; a picture keeps the camera it was drawn with, so a point is tested
//! where that camera saw it and turning the view does not make lines flicker.
//! [`crate::HeadlessGpu::render_with_depth`] waits for it, for pictures made without a window.

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bayleaf_core::math::{DVec3, Mat4, Vec2, Vec3};

use crate::RenderError;
use crate::extract::{CameraView, Frame};
use crate::gpu::RenderTarget;

/// How far behind a surface a point must be to count as covered: this much, in scene units, plus
/// [`RELATIVE_BIAS`] of the surface's distance from the camera, so a line lying on a surface (a
/// collider on its own shape) counts as seen.
pub const DEPTH_BIAS: f32 = 0.01;
/// The share of a surface's distance from the camera added to [`DEPTH_BIAS`].
pub const RELATIVE_BIAS: f32 = 0.01;
/// Most points a line is tested at.
const MOST_STEPS: usize = 64;
/// Texels of the picture between two tested points of a line.
const STEP_TEXELS: f32 = 2.0;

/// The depth a frame drew, as its camera saw it: 0 at the near plane, 1 where nothing was drawn.
#[derive(Clone, Debug)]
pub struct DepthPicture {
    width: u32,
    height: u32,
    /// The camera's, for points measured from `origin`.
    view_proj: Mat4,
    inverse: Mat4,
    origin: DVec3,
    /// What the frame drew ([`frame_key`]), to tell whether a newer frame differs from it.
    key: u64,
    /// Rows top to bottom.
    depths: Vec<f32>,
}

/// A part of a line: from `from` to `to`, as shares of the way along it, and whether a surface
/// covers it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: f32,
    pub to: f32,
    pub hidden: bool,
}

impl DepthPicture {
    /// A picture of `width` × `height` depths (rows top to bottom) as a camera with `view_proj`,
    /// for points measured from `origin`, drew them; `None` when the sizes disagree.
    pub fn new(width: u32, height: u32, view_proj: Mat4, origin: DVec3, depths: Vec<f32>) -> Option<Self> {
        let fits = width > 0 && height > 0 && depths.len() == width as usize * height as usize;
        (fits && view_proj.is_finite()).then(|| Self { width, height, view_proj, inverse: view_proj.inverse(), origin, key: 0, depths })
    }

    /// The picture, marked as drawn from the frame with [`frame_key`] `key`.
    pub fn with_key(self, key: u64) -> Self {
        Self { key, ..self }
    }

    /// The [`frame_key`] of the frame it was drawn from.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether a surface covers `point`, measured from `from`. Points outside what the camera saw
    /// count as seen.
    pub fn covers(&self, point: Vec3, from: DVec3) -> bool {
        let p = point + (from - self.origin).as_vec3();
        let clip = self.view_proj * p.extend(1.0);
        if clip.w <= 1e-6 {
            return false;
        }
        let ndc = clip.truncate() / clip.w;
        if !(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z)) {
            return false;
        }
        let x = (((ndc.x * 0.5 + 0.5) * self.width as f32) as u32).min(self.width - 1);
        let y = (((0.5 - ndc.y * 0.5) * self.height as f32) as u32).min(self.height - 1);
        let Some(&surface) = self.depths.get(y as usize * self.width as usize + x as usize) else { return false };
        if surface >= 1.0 || ndc.z <= surface {
            return false;
        }
        // How far behind the surface, in scene units along the ray through the point.
        let on_surface = self.inverse.project_point3(Vec3::new(ndc.x, ndc.y, surface));
        let near = self.inverse.project_point3(Vec3::new(ndc.x, ndc.y, 0.0));
        p.distance(on_surface) > DEPTH_BIAS + RELATIVE_BIAS * near.distance(on_surface)
    }

    /// The parts of the line from `a` to `b` (measured from `from`) that a surface covers and
    /// those it does not, in order along it: tested every few texels of the picture it crosses.
    pub fn runs(&self, a: Vec3, b: Vec3, from: DVec3) -> Vec<Run> {
        let steps = self.steps(a, b, from);
        let mut runs: Vec<Run> = Vec::new();
        for i in 0..steps {
            let hidden = self.covers(a.lerp(b, (i as f32 + 0.5) / steps as f32), from);
            let (start, end) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
            match runs.last_mut() {
                Some(last) if last.hidden == hidden => last.to = end,
                _ => runs.push(Run { from: start, to: end, hidden }),
            }
        }
        runs
    }

    /// How many points of the line from `a` to `b` to test: one every [`STEP_TEXELS`] of the
    /// picture it crosses, at most [`MOST_STEPS`].
    fn steps(&self, a: Vec3, b: Vec3, from: DVec3) -> usize {
        let shift = (from - self.origin).as_vec3();
        let texels = |p: Vec3| {
            let clip = self.view_proj * (p + shift).extend(1.0);
            (clip.w > 1e-6).then(|| Vec2::new(clip.x / clip.w * self.width as f32, clip.y / clip.w * self.height as f32) * 0.5)
        };
        match (texels(a), texels(b)) {
            (Some(a), Some(b)) => ((a.distance(b) / STEP_TEXELS).ceil() as usize).clamp(1, MOST_STEPS),
            _ => MOST_STEPS,
        }
    }
}

/// A number that changes when what `frame` draws where changes: its camera and every item's
/// object, shape and place. A depth picture from a frame with another key may be out of date.
pub fn frame_key(frame: &Frame) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    let floats = |m: &Mat4, h: &mut std::hash::DefaultHasher| m.to_cols_array().iter().for_each(|f| f.to_bits().hash(h));
    floats(&frame.camera.view_proj(), &mut hasher);
    frame.camera.origin.to_array().iter().for_each(|f| f.to_bits().hash(&mut hasher));
    frame.mode.key().hash(&mut hasher);
    frame.items.len().hash(&mut hasher);
    for item in &frame.items {
        item.object.hash(&mut hasher);
        item.shape.hash(&mut hasher);
        item.mesh.as_ref().map(|m| m.id).hash(&mut hasher);
        floats(&item.model, &mut hasher);
    }
    hasher.finish()
}

/// What a read buffer is doing.
const FREE: u8 = 0;
const MAPPING: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;
/// Read buffers: a picture can be on its way while the next is asked for.
const SLOTS: usize = 3;

/// A buffer a depth picture is copied into, and what it was asked for with.
struct Slot {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    asked: Option<Asked>,
}

struct Asked {
    order: u64,
    width: u32,
    height: u32,
    /// Bytes a row takes in the buffer.
    row: u32,
    view_proj: Mat4,
    origin: DVec3,
    key: u64,
}

/// Reads [`DepthPicture`]s of a target's depth without waiting for the GPU (see the module).
pub struct DepthReader {
    samples: u32,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    /// The small picture drawn from the depth, and its size.
    small: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    slots: Vec<Slot>,
    asked: u64,
    latest: Option<(u64, Arc<DepthPicture>)>,
}

/// Format of the small picture: one float a texel.
const SMALL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

impl DepthReader {
    /// A reader for targets of `samples` per pixel; [`Self::request`] makes its pipeline again for
    /// a target of another count.
    pub fn new(device: &wgpu::Device, samples: u32) -> Self {
        let multisampled = samples > 1;
        let source = include_str!("shaders/depth_read.wgsl");
        // The depth read as plain numbers, multisampled or not, as post-processing reads it.
        let source = if multisampled { source.to_owned() } else { source.replace("texture_multisampled_2d<f32>", "texture_2d<f32>") };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf depth read layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let shader = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bayleaf depth read shader"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf depth read"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bayleaf depth read"),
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
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format: SMALL_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf depth read params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { samples, layout, pipeline, params, small: None, slots: Vec::new(), asked: 0, latest: None }
    }

    /// Asks for the depth last drawn into `target` (as `camera` drew it, from a frame of
    /// [`frame_key`] `key`), at most `most` texels on its longer side. Returns false, asking
    /// nothing, while every read buffer is still on its way.
    pub fn request(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, camera: &CameraView, key: u64, most: u32) -> bool {
        if target.samples() != self.samples {
            let slots = std::mem::take(&mut self.slots);
            let (asked, latest) = (self.asked, self.latest.take());
            *self = Self { slots, asked, latest, ..Self::new(device, target.samples()) };
        }
        let (full_w, full_h) = target.size();
        let block = full_w.max(full_h).div_ceil(most.max(1)).max(1);
        let (width, height) = (full_w.div_ceil(block), full_h.div_ceil(block));
        let row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes = u64::from(row) * u64::from(height);
        // A free buffer big enough, or a new one while there are fewer than [`SLOTS`].
        let free = self.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE && s.buffer.size() >= bytes);
        let slot = match free {
            Some(index) => index,
            None => {
                // A free buffer too small is made again; with none free, wait.
                let small = self.slots.iter().position(|s| s.state.load(Ordering::Acquire) == FREE);
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("bayleaf depth read buffer"),
                    size: bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                let made = Slot { buffer, state: Arc::new(AtomicU8::new(FREE)), asked: None };
                match small {
                    Some(index) => {
                        self.slots[index] = made;
                        index
                    }
                    None if self.slots.len() < SLOTS => {
                        self.slots.push(made);
                        self.slots.len() - 1
                    }
                    None => return false,
                }
            }
        };
        if self.small.as_ref().is_none_or(|s| (s.2, s.3) != (width, height)) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bayleaf depth picture"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SMALL_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.small = Some((texture, view, width, height));
        }
        let Some((texture, view, _, _)) = &self.small else { return false };
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&[block, self.samples, 0, 0]));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf depth read group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(target.depth_view()) },
                wgpu::BindGroupEntry { binding: 1, resource: self.params.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf depth read") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf depth read pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        let slot = &mut self.slots[slot];
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        self.asked += 1;
        slot.asked = Some(Asked { order: self.asked, width, height, row, view_proj: camera.view_proj(), origin: camera.origin, key });
        slot.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&slot.state);
        slot.buffer.slice(..bytes).map_async(wgpu::MapMode::Read, move |result| state.store(if result.is_ok() { MAPPED } else { FAILED }, Ordering::Release));
        true
    }

    /// Takes the pictures the GPU has finished, checking the device once without waiting.
    pub fn poll(&mut self, device: &wgpu::Device) {
        // An error here is the device's own, which its next use reports.
        let _ = device.poll(wgpu::PollType::Poll);
        self.take();
    }

    /// Waits until every picture asked for has arrived.
    pub fn wait(&mut self, device: &wgpu::Device) -> Result<(), RenderError> {
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| RenderError::Gpu(e.to_string()))?;
        self.take();
        Ok(())
    }

    /// The newest picture that has arrived.
    pub fn latest(&self) -> Option<Arc<DepthPicture>> {
        self.latest.as_ref().map(|(_, p)| Arc::clone(p))
    }

    fn take(&mut self) {
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                MAPPED => {}
                FAILED => {
                    slot.asked = None;
                    slot.state.store(FREE, Ordering::Release);
                    continue;
                }
                _ => continue,
            }
            let picture = slot.asked.take().and_then(|asked| {
                let bytes = u64::from(asked.row) * u64::from(asked.height);
                let data = slot.buffer.slice(..bytes).get_mapped_range().ok()?;
                let mut depths = Vec::with_capacity(asked.width as usize * asked.height as usize);
                for line in data.chunks(asked.row as usize).take(asked.height as usize) {
                    let texels = line.get(..asked.width as usize * 4).unwrap_or(line);
                    depths.extend(texels.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
                }
                drop(data);
                let picture = DepthPicture::new(asked.width, asked.height, asked.view_proj, asked.origin, depths)?;
                Some((asked.order, picture.with_key(asked.key)))
            });
            slot.buffer.unmap();
            slot.state.store(FREE, Ordering::Release);
            if let Some((order, picture)) = picture
                && self.latest.as_ref().is_none_or(|(newest, _)| order > *newest)
            {
                self.latest = Some((order, Arc::new(picture)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DepthPicture, Run};
    use bayleaf_core::math::{DVec3, Mat4, Vec3};

    /// A camera at +Z looking down -Z at a wall filling the left half of the view at z = 0.
    fn half_wall() -> (DepthPicture, Mat4) {
        let view_proj = Mat4::perspective_rh(60f32.to_radians(), 1.0, 0.1, 100.0) * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let wall = view_proj.project_point3(Vec3::ZERO).z;
        let (w, h) = (32, 32);
        let depths = (0..w * h).map(|i| if i % w < w / 2 { wall } else { 1.0 }).collect();
        (DepthPicture::new(w, h, view_proj, DVec3::ZERO, depths).unwrap(), view_proj)
    }

    #[test]
    fn a_point_behind_the_wall_is_covered_and_one_on_it_or_in_front_or_beside_it_is_not() {
        let (picture, _) = half_wall();
        assert!(picture.covers(Vec3::new(-1.0, 0.0, -1.0), DVec3::ZERO), "behind the wall");
        assert!(!picture.covers(Vec3::new(-1.0, 0.0, 0.0), DVec3::ZERO), "on the wall: the bias keeps it seen");
        assert!(!picture.covers(Vec3::new(-1.0, 0.0, 1.0), DVec3::ZERO), "in front of it");
        assert!(!picture.covers(Vec3::new(1.0, 0.0, -1.0), DVec3::ZERO), "beside it, where nothing was drawn");
        // The same point measured from another origin.
        assert!(picture.covers(Vec3::new(-2.0, 0.0, -1.0), DVec3::new(1.0, 0.0, 0.0)));
    }

    #[test]
    fn a_line_passing_behind_the_wall_splits_into_a_hidden_run_and_a_seen_one() {
        let (picture, _) = half_wall();
        let runs = picture.runs(Vec3::new(-1.5, 0.0, -1.0), Vec3::new(1.5, 0.0, -1.0), DVec3::ZERO);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs[0].hidden && !runs[1].hidden, "{runs:?}");
        assert!(runs[0].to > 0.3 && runs[0].to < 0.7, "split near the wall's edge: {runs:?}");
        assert_eq!(runs.first().map(|r| r.from), Some(0.0));
        assert_eq!(runs.last().map(|r| r.to), Some(1.0));
        let front: Vec<Run> = picture.runs(Vec3::new(-1.5, 0.0, 1.0), Vec3::new(1.5, 0.0, 1.0), DVec3::ZERO);
        assert!(front.iter().all(|r| !r.hidden), "in front of the wall it is seen all along");
    }
}

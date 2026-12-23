//! The 3D path: lit shapes and models with their materials, material outlines, shapes that add
//! their light, the sky, and the shadows of the lights that cast them.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

mod particles;

use bayleaf_core::math::{Mat4, Vec3};
use bayleaf_render::material::{CompiledMaterial, OutlineAround};
use bayleaf_render::path::{
    DEPTH_FORMAT, DrawPath, Drawn, Globals, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, Layouts, LightRaw, MAX_SHADOW_LAYERS, MAX_SHADOW_LIGHTS,
    OUTLINE_NORMAL_ATTRIBUTES, OUTLINE_VERTEX_ATTRIBUTES, OutlineBuffers, Placed, SHADOW_FORMAT, SURFACE_FORMATS, Shared, Stage, VERTEX_ATTRIBUTES, Vertex,
    indices, mesh_key, shadow_compare_in_shader, shadow_map, shadow_sampler, texture_key, with_common,
};
use bayleaf_render::{DrawItem, Frame, LightKind, MAX_LIGHTS, Sky};

/// Makes the 3D path for a renderer: a [`bayleaf_render::path::PathMaker`].
pub fn path(device: &wgpu::Device, layouts: &Layouts<'_>) -> Box<dyn DrawPath> {
    Box::new(Path3d::new(device, layouts))
}

/// The GPU's answer on whether it takes a material's shader: no error, or why not.
type ShaderCheck = std::pin::Pin<Box<dyn std::future::Future<Output = Option<wgpu::Error>>>>;

struct Path3d {
    samples: u32,
    layout: wgpu::PipelineLayout,
    /// Opaque and transparent pipelines by material key; 0 is the built-in surface, `None` a
    /// material whose shader the GPU refused (drawn with the built-in surface instead).
    pipelines: HashMap<u64, Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>>,
    /// Outline pipelines of the materials whose outline goes round the visible edges, by material key.
    outlines: HashMap<u64, wgpu::RenderPipeline>,
    /// Mask pipelines of the materials whose outline is a band (round the visible part, or the
    /// whole shape), by material key.
    masks: HashMap<u64, wgpu::RenderPipeline>,
    /// The band round the mask: the nearest masked pixel along each row, then the band itself.
    bands: Bands,
    /// Additive pipelines by material key (0 the built-in surface).
    additive: HashMap<u64, wgpu::RenderPipeline>,
    /// Each material's shader by key (0 the built-in surface), for the pipelines made later.
    shaders: HashMap<u64, wgpu::ShaderModule>,
    /// Screen reflections' surface pipelines by material key, made the first time a frame needs them.
    surfaces: HashMap<u64, wgpu::RenderPipeline>,
    /// Why the last refused material shader was refused.
    material_error: Option<String>,
    /// Materials whose shader the GPU has not yet said it takes or refuses (a browser answers a
    /// frame or more later); their pipelines draw meanwhile.
    checks: Vec<(u64, ShaderCheck)>,
    sky: wgpu::RenderPipeline,
    /// The shadow map's layers, to draw into, and its size per side.
    shadow_layers: Vec<wgpu::TextureView>,
    shadow_size: u32,
    shadow_sampler: wgpu::Sampler,
    shadow_faces: wgpu::Buffer,
    shadow_face_group: wgpu::BindGroup,
    shadow_group: wgpu::BindGroup,
    shadow_pipeline: wgpu::RenderPipeline,
    /// This frame's lights that cast shadows, with their faces.
    views: Vec<ShadowView>,
    /// Particle systems the GPU moves.
    particles: particles::ParticlePath,
    /// This frame's items hidden behind others, by their place in its items.
    hidden: Vec<bool>,
    /// How many of this frame's opaque items the camera sees (they come first; the rest only cast
    /// shadows), as [`DrawPath::items`] ordered them.
    seen: AtomicUsize,
}

impl Path3d {
    fn new(device: &wgpu::Device, layouts: &Layouts<'_>) -> Self {
        let samples = layouts.samples;
        // Each layer's matrix, at its own offset, for the shadow pass.
        let shadow_faces = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf shadow faces"),
            size: FACE_STRIDE * MAX_SHADOW_LAYERS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let face_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf shadow face layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(64) },
                count: None,
            }],
        });
        let shadow_face_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf shadow face group"),
            layout: &face_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &shadow_faces, offset: 0, size: wgpu::BufferSize::new(64) }),
            }],
        });
        let shadow_sampler = shadow_sampler(device);
        // A small map for now; the first frame makes it the size the frame's settings ask for.
        let (shadow_group, shadow_layers) = shadow_map(device, layouts.light, &shadow_sampler, 1, 1);
        let shadow_pass_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf shadow pass layout"),
            bind_group_layouts: &[Some(layouts.globals), Some(&face_layout)],
            immediate_size: 0,
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf shadow shader"),
            source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/shadow.wgsl")).into()),
        });
        let shadow_pipeline = shadow_pipeline(device, &shadow_pass_layout, &shadow_shader);
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf mesh shader"),
            source: wgpu::ShaderSource::Wgsl(
                mesh_source(device, &format!("{DEFAULT_SURFACE}{}{}", bayleaf_render::material::NO_EACH_LIGHT, bayleaf_render::material::NO_BENT_NORMAL))
                    .into(),
            ),
        });
        let layout = layouts.scene;
        let mut pipelines = HashMap::new();
        pipelines.insert(0, Some((mesh_pipeline(device, layout, &mesh_shader, false, samples), mesh_pipeline(device, layout, &mesh_shader, true, samples))));
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf sky shader"),
            source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/sky.wgsl")).into()),
        });
        let sky = sky_pipeline(device, layout, &sky_shader, samples);
        let additive = HashMap::from([(0, additive_mesh_pipeline(device, layout, &mesh_shader, samples))]);
        let shaders = HashMap::from([(0, mesh_shader)]);
        Self {
            samples,
            layout: layout.clone(),
            pipelines,
            outlines: HashMap::new(),
            masks: HashMap::new(),
            bands: Bands::new(device, samples),
            additive,
            shaders,
            surfaces: HashMap::new(),
            material_error: None,
            checks: Vec::new(),
            sky,
            shadow_layers,
            shadow_size: 1,
            shadow_sampler,
            shadow_faces,
            shadow_face_group,
            shadow_group,
            shadow_pipeline,
            views: Vec::new(),
            particles: particles::ParticlePath::new(device, layouts),
            hidden: Vec::new(),
            seen: AtomicUsize::new(0),
        }
    }

    /// Whether the camera sees the frame's item at `index`: in its view and not hidden behind others.
    fn sees(&self, index: usize, item: &DrawItem, view_proj: Mat4) -> bool {
        !self.hidden.get(index).copied().unwrap_or(false) && in_view(item, view_proj)
    }

    /// Builds the pipelines of a material the first time it is drawn. A shader the GPU refuses
    /// is remembered as refused, so it is tried once, and its objects use the built-in surface.
    fn prepare_material(&mut self, device: &wgpu::Device, material: &CompiledMaterial) {
        if self.pipelines.contains_key(&material.key) {
            return;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf material shader"),
            source: wgpu::ShaderSource::Wgsl(mesh_source(device, &material.surface).into()),
        });
        let samples = self.samples;
        let pipelines = (mesh_pipeline(device, &self.layout, &shader, false, samples), mesh_pipeline(device, &self.layout, &shader, true, samples));
        match material.outline.map(|o| o.around) {
            Some(OutlineAround::VisibleEdges) => {
                self.outlines.insert(material.key, outline_mesh_pipeline(device, &self.layout, &shader, samples));
            }
            Some(around) => {
                self.masks.insert(material.key, outline_mask_pipeline(device, &self.layout, &shader, samples, around));
            }
            None => {}
        }
        let additive = additive_mesh_pipeline(device, &self.layout, &shader, samples);
        self.additive.insert(material.key, additive);
        self.shaders.insert(material.key, shader);
        self.pipelines.insert(material.key, Some(pipelines));
        // Never waits for the answer: a browser gives it only after this frame, and waiting here
        // would stop the page.
        self.checks.push((material.key, Box::pin(scope.pop())));
        self.settle_checks();
    }

    /// Takes the GPU's answers that have come: a refused shader's material goes back to the
    /// built-in surface.
    fn settle_checks(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut refused = Vec::new();
        self.checks.retain_mut(|(key, check)| match check.as_mut().poll(&mut context) {
            std::task::Poll::Pending => true,
            std::task::Poll::Ready(answer) => {
                if let Some(error) = answer {
                    refused.push((*key, error_chain(&error)));
                }
                false
            }
        });
        for (key, why) in refused {
            self.pipelines.insert(key, None);
            self.outlines.remove(&key);
            self.masks.remove(&key);
            self.additive.remove(&key);
            self.shaders.remove(&key);
            self.surfaces.remove(&key);
            self.material_error = Some(why);
        }
    }

    /// Makes the surface pipelines of the frame's materials that have none yet (screen reflections).
    fn prepare_surfaces(&mut self, device: &wgpu::Device) {
        for (key, shader) in &self.shaders {
            if !self.surfaces.contains_key(key) {
                // A refusal is the material's, answered as its shader's is (`settle_checks`).
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                self.surfaces.insert(*key, surface_pipeline(device, &self.layout, shader));
                self.checks.push((*key, Box::pin(scope.pop())));
            }
        }
    }

    /// A material's surface pipeline: the built-in surface's for one whose shader was refused.
    fn surface(&self, key: u64) -> Option<&wgpu::RenderPipeline> {
        match self.pipelines.get(&key) {
            Some(Some(_)) => self.surfaces.get(&key),
            _ => self.surfaces.get(&0),
        }
    }

    fn pipeline(&self, key: u64, transparent: bool) -> Option<&wgpu::RenderPipeline> {
        let pair = match self.pipelines.get(&key) {
            Some(Some(pair)) => pair,
            _ => self.pipelines.get(&0)?.as_ref()?,
        };
        Some(if transparent { &pair.1 } else { &pair.0 })
    }

    /// Draws `items` (from instance `first`) in runs that share a material, a mesh and images, one
    /// instanced call a run, each with the pipeline `pick` gives for the run's material.
    fn draw_runs<'p>(
        &'p self,
        pass: &mut wgpu::RenderPass<'_>,
        shared: &Shared<'_>,
        items: &[&DrawItem],
        first: u32,
        drawn: &mut Drawn,
        pick: impl Fn(&'p Self, u64) -> Option<&'p wgpu::RenderPipeline>,
    ) {
        let mut start = 0usize;
        while start < items.len() {
            let head = items[start];
            let key = (material_key(head), mesh_key(head), texture_key(head), head.part);
            let run = items[start..].iter().take_while(|i| (material_key(i), mesh_key(i), texture_key(i), i.part) == key).count();
            if let (Some(pipeline), Some(mesh), Some(group)) = (pick(self, key.0), shared.mesh(head), shared.images(head)) {
                let at = first + start as u32;
                pass.set_pipeline(pipeline);
                pass.set_bind_group(2, group, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                // Read only by the outline pipelines, in place of the normals.
                pass.set_vertex_buffer(2, mesh.outline_normals.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(indices(head, mesh), 0, at..at + run as u32);
                drawn.0 += 1;
                drawn.1 += u64::from(indices(head, mesh).len() as u32 / 3) * run as u64;
            }
            start += run;
        }
    }
}

impl DrawPath for Path3d {
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layouts: &Layouts<'_>, frame: &Frame) {
        self.particles.prepare(device, queue, frame);
        // The shadow map as large as the settings ask, with a layer for each face the frame's
        // shadow-casting lights use (a sun one per cascade, a point light six).
        let settings = frame.shadows.clamped();
        self.views = shadow_views(frame, &settings);
        let layers = self.views.iter().map(|v| v.faces.len()).sum::<usize>().clamp(1, MAX_SHADOW_LAYERS);
        if self.shadow_size != settings.resolution || self.shadow_layers.len() != layers {
            let (group, views) = shadow_map(device, layouts.light, &self.shadow_sampler, settings.resolution, layers as u32);
            self.shadow_group = group;
            self.shadow_layers = views;
            self.shadow_size = settings.resolution;
        }
        // Sprites' materials are the 2D path's.
        for material in frame.items.iter().filter(|i| i.sprite.is_none() && i.text.is_none()).filter_map(|i| i.material.as_deref()) {
            self.prepare_material(device, material);
        }
        self.settle_checks();
        if frame.post.reflections > 0.0 || frame.post.occlusion > 0.0 {
            self.prepare_surfaces(device);
        }
    }

    fn draw_surfaces(&self, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, items: &[&DrawItem], first: u32) {
        let items = &items[..self.seen.load(Ordering::Relaxed).min(items.len())];
        let mut drawn: Drawn = (0, 0);
        self.draw_runs(pass, shared, items, first, &mut drawn, |path, key| path.surface(key));
    }

    fn hide(&mut self, hidden: &[bool]) {
        self.hidden.clear();
        self.hidden.extend_from_slice(hidden);
    }

    fn globals(&self, frame: &Frame, globals: &mut Globals) {
        let mut lights = [LightRaw { direction: [0.0; 4], position: [0.0; 4], radiance: [0.0; 4], extra: [0.0; 4] }; MAX_LIGHTS];
        for (slot, light) in lights.iter_mut().zip(&frame.lights) {
            let kind = match light.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
                LightKind::Spot => 2.0,
            };
            *slot = LightRaw {
                direction: light.direction.extend(kind).to_array(),
                position: light.position.extend(light.range).to_array(),
                radiance: light.radiance.extend(light.cos_outer).to_array(),
                extra: [light.cos_inner, 0.0, 0.0, 0.0],
            };
        }
        let count = frame.lights.len().min(MAX_LIGHTS) as f32;
        let sky = frame.sky.unwrap_or(Sky { zenith: Vec3::ZERO, horizon: Vec3::ZERO, ground: Vec3::ZERO });
        let shadows = &self.views;
        let mut first = 0usize;
        for (slot, view) in shadows.iter().take(MAX_SHADOW_LIGHTS).enumerate() {
            globals.shadow_lights[slot] = [view.index as f32, view.bias, view.normal_offset, first as f32];
            globals.shadow_modes[slot] = [view.faces.len() as f32, view.mode, 0.0, 0.0];
            globals.shadow_splits[slot] = view.splits;
            for (layer, face) in globals.shadow_faces.iter_mut().skip(first).zip(&view.faces) {
                *layer = face.to_cols_array_2d();
            }
            first += view.faces.len();
        }
        globals.ambient = frame.ambient.extend(count).to_array();
        globals.light_view_proj = shadows.first().map_or(Mat4::IDENTITY, |v| v.faces[0]).to_cols_array_2d();
        globals.shadow_count = [shadows.len().min(MAX_SHADOW_LIGHTS) as f32, 1.0 / frame.shadows.clamped().resolution.max(1) as f32, 0.0, 0.0];
        globals.ambient_ground = frame.ambient_ground.extend(0.0).to_array();
        globals.sky_zenith = sky.zenith.extend(0.0).to_array();
        // w: 1 when there is a sky to reflect.
        globals.sky_horizon = sky.horizon.extend(if frame.sky.is_some() { 1.0 } else { 0.0 }).to_array();
        globals.sky_ground = sky.ground.extend(0.0).to_array();
        globals.lights = lights;
    }

    /// Opaque shapes grouped by material, mesh and images, those the camera sees first and then,
    /// while a light casts shadows, the rest (out of view or hidden behind others, which only cast
    /// shadows); transparent ones the camera sees, back to front.
    fn items<'a>(&self, stage: Stage, frame: &'a Frame) -> Vec<&'a DrawItem> {
        let shapes = || frame.items.iter().enumerate().filter(|(_, i)| i.sprite.is_none() && i.text.is_none());
        let view_proj = frame.camera.view_proj();
        match stage {
            Stage::Opaque => {
                let key = |i: &&DrawItem| (material_key(i), mesh_key(i), i.part, texture_key(i));
                let (mut seen, mut unseen) = (Vec::new(), Vec::new());
                for (index, item) in shapes().filter(|(_, i)| !i.is_transparent()) {
                    if self.sees(index, item, view_proj) {
                        seen.push(item);
                    } else if !self.views.is_empty() {
                        unseen.push(item);
                    }
                }
                seen.sort_by_key(key);
                self.seen.store(seen.len(), Ordering::Relaxed);
                unseen.sort_by_key(key);
                seen.extend(unseen);
                seen
            }
            Stage::Transparent => {
                let eye = frame.camera.position;
                let mut transparent: Vec<&DrawItem> =
                    shapes().filter(|(index, i)| i.is_transparent() && self.sees(*index, i, view_proj)).map(|(_, i)| i).collect();
                transparent.sort_by(|a, b| distance(b.model, eye).total_cmp(&distance(a.model, eye)));
                transparent
            }
            Stage::Background | Stage::World | Stage::Overlay => Vec::new(),
        }
    }

    /// The opaque shapes, as seen from each light that casts shadows, into its layers.
    fn before_scene(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, shared: &Shared<'_>, placed: &[Placed<'_>]) {
        let faces: Vec<Mat4> = self.views.iter().flat_map(|v| v.faces.iter().copied()).collect();
        for (layer, matrix) in faces.iter().enumerate() {
            queue.write_buffer(&self.shadow_faces, layer as u64 * FACE_STRIDE, bytemuck::bytes_of(&matrix.to_cols_array_2d()));
        }
        let (opaque, first) = placed.iter().find(|p| p.stage == Stage::Opaque).map_or((&[][..], 0), |p| (&p.items[..], p.first));
        for face in 0..faces.len() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_layers[face],
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, shared.globals, &[]);
            pass.set_bind_group(1, &self.shadow_face_group, &[(face as u64 * FACE_STRIDE) as u32]);
            pass.set_vertex_buffer(1, shared.instances.slice(..));
            // Only the shapes this face sees, in runs of one mesh drawn as one instanced call.
            let seen: Vec<bool> = opaque.iter().map(|i| in_view(i, faces[face])).collect();
            let mut start = 0usize;
            while start < opaque.len() {
                let head = opaque[start];
                if !seen[start] {
                    start += 1;
                    continue;
                }
                let run =
                    opaque[start..].iter().zip(&seen[start..]).take_while(|(i, seen)| **seen && (mesh_key(i), i.part) == (mesh_key(head), head.part)).count();
                if let Some(mesh) = shared.mesh(head) {
                    let at = first + start as u32;
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(indices(head, mesh), 0, at..at + run as u32);
                }
                start += run;
            }
        }
    }

    fn light_group(&self) -> Option<&wgpu::BindGroup> {
        Some(&self.shadow_group)
    }

    /// Banded outlines: the opaque shapes the camera sees whose material's outline is a band, into
    /// the mask (tested against the scene's depth, for the visible part, or not), then the band
    /// round the mask over the scene's colour.
    fn after_scene(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        shared: &Shared<'_>,
        placed: &[Placed<'_>],
        target: &bayleaf_render::RenderTarget,
        drawn: &mut Drawn,
    ) {
        let (opaque, first) = placed.iter().find(|p| p.stage == Stage::Opaque).map_or((&[][..], 0), |p| (&p.items[..], p.first));
        let items = &opaque[..self.seen.load(Ordering::Relaxed).min(opaque.len())];
        if self.masks.is_empty() || !items.iter().any(|i| self.masks.contains_key(&material_key(i))) {
            return;
        }
        let buffers = target.outline_buffers(device);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf outline mask pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &buffers.mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                // Read only: the visible part is what the scene's depth lets through.
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: target.scene_depth(), depth_ops: None, stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, shared.globals, &[]);
            pass.set_bind_group(1, &self.shadow_group, &[]);
            pass.set_vertex_buffer(1, shared.instances.slice(..));
            self.draw_runs(&mut pass, shared, items, first, drawn, |path, key| path.masks.get(&key));
        }
        self.bands.draw(device, encoder, buffers, target.scene_color());
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, items: &[&DrawItem], first: u32, drawn: &mut Drawn) {
        match stage {
            Stage::Background => {
                if shared.frame.sky.is_some() && shared.frame.background {
                    pass.set_pipeline(&self.sky);
                    pass.draw(0..3, 0..1);
                }
            }
            Stage::Opaque => {
                // The shapes the camera sees come first; the rest only cast shadows.
                let items = &items[..self.seen.load(Ordering::Relaxed).min(items.len())];
                // Runs of opaque items that share a material, a mesh and images are drawn as one instanced call.
                self.draw_runs(pass, shared, items, first, drawn, |path, key| path.pipeline(key, false));
                // Outlines of the opaque shapes whose material has one: their back faces, grown.
                self.draw_runs(pass, shared, items, first, drawn, |path, key| path.outlines.get(&key));
            }
            Stage::Transparent => {
                for (offset, item) in items.iter().enumerate() {
                    let pipeline = if item.additive {
                        self.additive.get(&material_key(item)).or_else(|| self.additive.get(&0))
                    } else {
                        self.pipeline(material_key(item), true)
                    };
                    if let (Some(pipeline), Some(mesh), Some(group)) = (pipeline, shared.mesh(item), shared.images(item)) {
                        let index = first + offset as u32;
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(2, group, &[]);
                        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(indices(item, mesh), 0, index..index + 1);
                        drawn.0 += 1;
                        drawn.1 += u64::from(indices(item, mesh).len() as u32 / 3);
                    }
                }
                // Particle systems on the GPU after the blended shapes, each in one call.
                self.particles.draw(pass, shared.frame, drawn);
            }
            Stage::World | Stage::Overlay => {}
        }
    }

    fn material_error(&self) -> Option<&str> {
        self.material_error.as_deref()
    }

    fn refused(&self, material: &CompiledMaterial) -> bool {
        matches!(self.pipelines.get(&material.key), Some(None))
    }
}

/// Bytes between face matrices in the face buffer (the uniform offset alignment).
const FACE_STRIDE: u64 = 256;

/// The light that casts shadows, the matrices from the world to its shadow map's faces (one, or six
/// for a point light), and how far to push tested points away from their surface so a lit surface
/// does not shadow itself.
#[derive(Clone, Debug)]
struct ShadowView {
    index: usize,
    faces: Vec<Mat4>,
    /// 0: one face; 1: six faces around a point light; 2: sun cascades, picked by view depth.
    mode: f32,
    /// View depths where the second, third and fourth cascades start (beyond the last cascade's
    /// end nothing is shadowed).
    splits: [f32; 4],
    /// In shadow-map depth units.
    bias: f32,
    /// Along the normal, in world units.
    normal_offset: f32,
}

/// The lights that cast shadows, as many as `settings` allow (sun-like lights come first, then the
/// nearest), with their faces: a directional light is seen orthographically so the map covers every
/// shape the camera sees (or in cascades by view depth), and reaches back to every shape that can
/// shadow them; a spot light through its cone, a point light through six faces around it.
fn shadow_views(frame: &Frame, settings: &bayleaf_render::ShadowSettings) -> Vec<ShadowView> {
    let size = settings.resolution.max(1) as f32;
    let mut views = Vec::new();
    for (index, light) in frame.lights.iter().take(MAX_LIGHTS).enumerate().filter(|(_, l)| l.shadows).take(settings.lights as usize) {
        let view = match light.kind {
            LightKind::Directional => {
                let Some((scene_center, scene_radius)) = bayleaf_render::path::item_bounds(frame.items.iter().filter(|i| !i.unlit)) else { continue };
                // What the camera sees is what the map covers: shapes far out of view (falling away
                // below a level, say) would otherwise spread it ever thinner.
                let view_proj = frame.camera.view_proj();
                let (center, radius) =
                    bayleaf_render::path::item_bounds(frame.items.iter().filter(|i| !i.unlit && in_view(i, view_proj))).unwrap_or((scene_center, scene_radius));
                let (radius, scene_radius) = (radius.max(0.5), scene_radius.max(0.5));
                let dir = light.direction.normalize_or(Vec3::NEG_Y);
                // Cascades follow the camera over a large view, or when the shadow reaches less far than it.
                let large = settings.cascades > 1 && radius > CASCADE_MIN_RADIUS;
                let limited = settings.reach > 0.0 && settings.reach < frame.camera.position.distance(center) + radius;
                if (large || limited) && frame.camera.proj.w_axis.w == 0.0 {
                    cascades(frame, index, dir, (center, radius), (scene_center, scene_radius), settings)
                } else {
                    // Back along the light past every shape of the scene that can shadow the view.
                    let back = center.distance(scene_center) + scene_radius + radius;
                    let eye = center - dir * back;
                    let view = Mat4::look_at_rh(eye, center, up_for(dir));
                    let matrix = Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.01, back + radius) * view;
                    // One texel of world size: the box width 2r maps to 2 in x.
                    let texel = 2.0 / matrix.x_axis.truncate().length().max(1e-6) / size;
                    // Depth per world unit along the light: the length of the matrix's depth row.
                    let bias = texel * Vec3::new(matrix.x_axis.z, matrix.y_axis.z, matrix.z_axis.z).length() * 1.5;
                    ShadowView { index, faces: vec![matrix], mode: 0.0, splits: [0.0; 4], bias, normal_offset: texel * 1.5 }
                }
            }
            LightKind::Spot => {
                let half = light.cos_outer.clamp(-1.0, 1.0).acos().clamp(0.01, 1.55);
                let dir = light.direction.normalize_or(Vec3::NEG_Y);
                let (near, far) = (SPOT_SHADOW_NEAR, light.range.max(SPOT_SHADOW_NEAR * 2.0));
                let matrix = Mat4::perspective_rh(half * 2.0, 1.0, near, far) * Mat4::look_at_rh(light.position, light.position + dir, up_for(dir));
                // Texel size a third of the way out, where shadows usually fall.
                let texel = 2.0 * half.tan() * far / 3.0 / size;
                ShadowView { index, faces: vec![matrix], mode: 0.0, splits: [0.0; 4], bias: SPOT_SHADOW_BIAS, normal_offset: texel * 1.5 }
            }
            LightKind::Point => {
                let (near, far) = (SPOT_SHADOW_NEAR, light.range.max(SPOT_SHADOW_NEAR * 2.0));
                // A little wider than a quarter turn, so the filter's taps near a face's edge stay on it.
                let fov = 2.0 * POINT_FACE_SPREAD.atan();
                let proj = Mat4::perspective_rh(fov, 1.0, near, far);
                let faces = POINT_FACES.iter().map(|(dir, up)| proj * Mat4::look_at_rh(light.position, light.position + *dir, *up)).collect();
                let texel = 2.0 * POINT_FACE_SPREAD * far / 3.0 / size;
                ShadowView { index, faces, mode: 1.0, splits: [0.0; 4], bias: SPOT_SHADOW_BIAS, normal_offset: texel * 1.5 }
            }
        };
        views.push(view);
    }
    views
}

/// Scenes with a bounding radius above this get sun shadows in cascades.
const CASCADE_MIN_RADIUS: f32 = 40.0;
/// Where 1, 2, 3 or 4 cascades split the view depth they cover, as fractions of it: nearer slices
/// smaller.
fn cascade_splits(count: u32) -> &'static [f32] {
    match count {
        0..=1 => &[0.0, 1.0],
        2 => &[0.0, 0.15, 1.0],
        3 => &[0.0, 0.06, 0.25, 1.0],
        _ => &[0.0, 0.04, 0.12, 0.35, 1.0],
    }
}

/// Whether any of `item`'s box is inside the view `view_proj` sees (by its eight corners: a box is
/// out of view only when all of them are past the same side).
fn in_view(item: &DrawItem, view_proj: Mat4) -> bool {
    let (lo, hi) = item.local_bounds();
    let corners = (0..8).map(|i| {
        let local = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        view_proj * (item.model * local.extend(1.0))
    });
    let mut outside = [true; 6];
    for c in corners {
        let sides = [c.x < -c.w, c.x > c.w, c.y < -c.w, c.y > c.w, c.z < 0.0, c.z > c.w];
        for (out, side) in outside.iter_mut().zip(sides) {
            *out &= side;
        }
    }
    !outside.contains(&true)
}

/// Shadow maps for a sun, one per cascade: each covers a slice of what the camera sees, nearer
/// slices smaller, so shadows close by stay sharp in a large world. They reach to the far side of
/// what it sees (`seen`, a centre and radius), or as far as the settings say, and back along the
/// light to every shape of the scene (`scene`).
fn cascades(
    frame: &Frame,
    index: usize,
    dir: Vec3,
    seen: (Vec3, f32),
    (scene_center, scene_radius): (Vec3, f32),
    settings: &bayleaf_render::ShadowSettings,
) -> ShadowView {
    let camera = &frame.camera;
    let forward = camera.view.inverse().transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
    let inverse = camera.view_proj().inverse();
    let rays: Vec<Vec3> =
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().map(|(x, y)| inverse.project_point3(Vec3::new(*x, *y, 1.0)) - camera.position).collect();
    let mut far = (camera.position.distance(seen.0) + seen.1).max(1.0);
    if settings.reach > 0.0 {
        far = far.min(settings.reach);
    }
    let depths: Vec<f32> = cascade_splits(settings.cascades).iter().map(|s| (s * far).max(0.05)).collect();
    let size = settings.resolution.max(1) as f32;
    let mut faces = Vec::new();
    for slice in depths.windows(2) {
        let corners: Vec<Vec3> = slice.iter().flat_map(|d| rays.iter().map(move |ray| camera.position + *ray * (*d / ray.dot(forward).max(1e-4)))).collect();
        let center = corners.iter().copied().sum::<Vec3>() / corners.len() as f32;
        let radius = corners.iter().map(|c| c.distance(center)).fold(0.0f32, f32::max).max(0.5);
        // Far enough back along the light to catch every shape that can shadow the slice.
        let back = center.distance(scene_center) + scene_radius + radius;
        let up = up_for(dir);
        let mut eye = center - dir * back;
        // Moving in whole texels keeps shadow edges from crawling as the camera moves.
        let view = Mat4::look_at_rh(eye, center, up);
        let texel = 2.0 * radius / size;
        let local = view.transform_point3(center);
        let snapped = Vec3::new((local.x / texel).round() * texel, (local.y / texel).round() * texel, local.z);
        eye += view.inverse().transform_vector3(snapped - local);
        let view = Mat4::look_at_rh(eye, eye + dir, up);
        faces.push(Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.01, back * 2.0 + radius) * view);
    }
    // Where each later cascade starts, then where the last one ends.
    let mut splits = [f32::MAX; 4];
    for (slot, depth) in splits.iter_mut().zip(depths.iter().skip(1)) {
        *slot = *depth;
    }
    ShadowView { index, faces, mode: 2.0, splits, bias: 0.0, normal_offset: 0.0 }
}

/// The directions and up vectors of a point light's faces, in the order the shader picks them:
/// +X, -X, +Y, -Y, +Z, -Z.
const POINT_FACES: [(Vec3, Vec3); 6] =
    [(Vec3::X, Vec3::NEG_Y), (Vec3::NEG_X, Vec3::NEG_Y), (Vec3::Y, Vec3::Z), (Vec3::NEG_Y, Vec3::NEG_Z), (Vec3::Z, Vec3::NEG_Y), (Vec3::NEG_Z, Vec3::NEG_Y)];
/// Tangent of half a point-light face's view angle.
const POINT_FACE_SPREAD: f32 = 1.1;
/// Closest a spot light's shadow map sees, in world units.
const SPOT_SHADOW_NEAR: f32 = 0.1;
/// Depth bias of spot light shadows, in perspective depth units.
const SPOT_SHADOW_BIAS: f32 = 0.0005;

/// An up vector for looking along `dir`.
fn up_for(dir: Vec3) -> Vec3 {
    if dir.cross(Vec3::Y).length_squared() < 1e-6 { Vec3::Z } else { Vec3::Y }
}

fn distance(model: Mat4, eye: Vec3) -> f32 {
    model.w_axis.truncate().distance_squared(eye)
}

fn mesh_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, transparent: bool, samples: u32) -> wgpu::RenderPipeline {
    mesh_pipeline_build(device, layout, shader, Kind { transparent, outline: false, additive: false }, samples)
}

/// Items that add their light (particles of fire and sparks): no depth written, colour added.
fn additive_mesh_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, samples: u32) -> wgpu::RenderPipeline {
    mesh_pipeline_build(device, layout, shader, Kind { transparent: true, outline: false, additive: true }, samples)
}

/// What screen reflections read of a material's shapes (`fs_surface`): their normals, roughness and
/// reflections, into the surface buffers, single-sampled.
fn surface_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule) -> wgpu::RenderPipeline {
    let target = |format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf surfaces"),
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
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_surface"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &SURFACE_FORMATS.map(target),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A material's outline: its back faces only (front faces culled), grown by `vs_outline`.
fn outline_mesh_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, samples: u32) -> wgpu::RenderPipeline {
    mesh_pipeline_build(device, layout, shader, Kind { transparent: false, outline: true, additive: false }, samples)
}

/// A banded outline's mask: the shape as `vs_main` places it, its outline's colour and width
/// (`fs_outline_mask`) into the outline mask. Round the visible part, only the pixels the scene's
/// depth lets through; round the whole shape, all of them.
fn outline_mask_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    samples: u32,
    around: OutlineAround,
) -> wgpu::RenderPipeline {
    let visible = around == OutlineAround::VisiblePart;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf material outline mask"),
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
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            // The shape's own depth is already there, placed by the same vertex code: equal passes.
            depth_compare: Some(if visible { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..wgpu::MultisampleState::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_outline_mask"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The band round the outline mask: a pass that finds the nearest masked pixel along each row
/// (into [`OutlineBuffers::nearest`]), and one that paints the band from it over the scene.
struct Bands {
    nearest: wgpu::RenderPipeline,
    band: wgpu::RenderPipeline,
    /// The mask alone (the nearest pass), and the mask with the nearest pixels (the band pass).
    mask_layout: wgpu::BindGroupLayout,
    band_layout: wgpu::BindGroupLayout,
}

impl Bands {
    fn new(device: &wgpu::Device, samples: u32) -> Self {
        let multisampled = samples > 1;
        // Multisampled, a pixel is masked when any of its samples is.
        let read = if multisampled {
            "for (var s = 0; s < i32(textureNumSamples(mask)); s = s + 1) {
        let v = textureLoad(mask, p, s);
        if (v.a > 0.0) {
            return v;
        }
    }
    return vec4<f32>(0.0);"
        } else {
            "return textureLoad(mask, p, 0);"
        };
        let coverage = if multisampled {
            "let n = i32(textureNumSamples(mask));
    var covered = 0;
    for (var s = 0; s < n; s = s + 1) {
        if (textureLoad(mask, p, s).a > 0.0) {
            covered = covered + 1;
        }
    }
    return f32(covered) / f32(n);"
        } else {
            "return select(0.0, 1.0, textureLoad(mask, p, 0).a > 0.0);"
        };
        let source = include_str!("shaders/outline_band.wgsl")
            .replace("MASK_TYPE", if multisampled { "texture_multisampled_2d<f32>" } else { "texture_2d<f32>" })
            .replace("// @mask_read", read)
            .replace("// @mask_coverage", coverage);
        let shader = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bayleaf outline band shader"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let texture = |binding, multisampled| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled,
            },
            count: None,
        };
        let mask_layout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("bayleaf outline mask layout"), entries: &[texture(0, multisampled)] });
        let band_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf outline band layout"),
            entries: &[texture(0, multisampled), texture(1, false)],
        });
        let pipeline = |label, group: &wgpu::BindGroupLayout, entry, format, blend| {
            let layout =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(group)], immediate_size: 0 });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_screen"),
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
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let nearest = pipeline("bayleaf outline nearest", &mask_layout, "fs_nearest", OutlineBuffers::NEAREST_FORMAT, None);
        let band = pipeline("bayleaf outline band", &band_layout, "fs_band", HDR_FORMAT, Some(wgpu::BlendState::ALPHA_BLENDING));
        Self { nearest, band, mask_layout, band_layout }
    }

    /// The nearest pass, then the band over `scene`.
    fn draw(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, buffers: &OutlineBuffers, scene: &wgpu::TextureView) {
        let group = |layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("bayleaf outline band group"), layout, entries })
        };
        let mask = wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&buffers.mask) };
        let nearest = wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&buffers.nearest) };
        let passes = [
            (&buffers.nearest, &self.nearest, group(&self.mask_layout, std::slice::from_ref(&mask)), wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)),
            (scene, &self.band, group(&self.band_layout, &[mask, nearest]), wgpu::LoadOp::Load),
        ];
        for (view, pipeline, group, load) in &passes {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf outline band pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: *load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Which mesh pipeline: blended over what is behind, a material's outline, or added light.
#[derive(Clone, Copy)]
struct Kind {
    transparent: bool,
    outline: bool,
    additive: bool,
}

/// Light added to what is behind, weighted by the item's opacity.
const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};

fn mesh_pipeline_build(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, kind: Kind, samples: u32) -> wgpu::RenderPipeline {
    let Kind { transparent, outline, additive } = kind;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if outline {
            "bayleaf material outline"
        } else if transparent {
            "bayleaf transparent"
        } else {
            "bayleaf opaque"
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(if outline { "vs_outline" } else { "vs_main" }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            // An outline reads its normals from the mesh's outline directions (the third buffer),
            // so a hard-edged model's faces grow together and its outline has no gaps.
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: if outline { &OUTLINE_VERTEX_ATTRIBUTES } else { &VERTEX_ATTRIBUTES },
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRIBUTES,
                }),
                outline.then_some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<[f32; 3]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &OUTLINE_NORMAL_ATTRIBUTES,
                }),
            ],
        },
        // No culling: quads and planes are visible from both sides; the shader flips back-face
        // normals. An outline draws only the back faces.
        primitive: wgpu::PrimitiveState { cull_mode: outline.then_some(wgpu::Face::Front), ..wgpu::PrimitiveState::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(!transparent),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..wgpu::MultisampleState::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if outline { "fs_outline" } else { "fs_main" }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: if additive { Some(ADDITIVE) } else { transparent.then_some(wgpu::BlendState::ALPHA_BLENDING) },
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The built-in surface: the mesh component's colour, metallic and roughness, and a model's own
/// material's images.
const DEFAULT_SURFACE: &str = "// The texture coordinates image slot `slot` reads: the second set when its bit says so.
fn bl_slot_uv(s: SurfaceIn, slot: u32) -> vec2<f32> {
    return select(s.uv, s.uv2, ((u32(s.look.x) >> slot) & 1u) == 1u);
}
fn surface(s: SurfaceIn) -> Surface {
    let image = textureSample(t0, material_sampler, bl_slot_uv(s, 0u));
    // glTF images: roughness in green and metallic in blue (t1), a tangent-space normal map (t2),
    // occlusion in red (t3). They hold plain numbers, not colours, and are bound to be read as
    // stored. The light given off is a colour (t4).
    let metal_rough = textureSample(t1, material_sampler, bl_slot_uv(s, 1u)).rgb;
    let normal_uv = bl_slot_uv(s, 2u);
    let mapped = textureSample(t2, material_sampler, normal_uv).rgb * 2.0 - vec3<f32>(1.0);
    let normal = bl_normal_map(s.normal, s.position, normal_uv, mapped);
    let occluded = textureSample(t3, material_sampler, bl_slot_uv(s, 3u)).r;
    let glow = s.glow.rgb * textureSample(t4, material_sampler, bl_slot_uv(s, 4u)).rgb;
    return Surface(s.color.rgb * image.rgb, s.params.x * metal_rough.b, s.params.y * metal_rough.g, glow, s.color.a * image.a, normal, 1.0 + s.glow.a * (occluded - 1.0));
}
const USES_LIGHTS: bool = false;
const CUSTOM_LIGHTING: bool = false;
const READS_AMBIENT: bool = false;
const MODEL_UV: bool = false;
const OUTLINE: vec4<f32> = vec4<f32>(0.0);
";

/// The mesh shader with `surface` filled in, reading the shadow map as `device` can.
fn mesh_source(device: &wgpu::Device, surface: &str) -> String {
    let shadow_tap = if shadow_compare_in_shader(device) { include_str!("shaders/shadow_tap_gl.wgsl") } else { include_str!("shaders/shadow_tap.wgsl") };
    with_common(
        &include_str!("shaders/mesh.wgsl")
            .replace("// @shadow_tap", shadow_tap)
            .replace("// @material", bayleaf_render::material::SURFACE_WGSL)
            .replace("// @surface", surface),
    )
}

fn material_key(item: &DrawItem) -> u64 {
    item.material.as_ref().map_or(0, |m| m.key)
}

/// An error and its causes, for messages.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Depth-only pipeline for the shadow map. Back faces are kept: a closed shape's far side is
/// what keeps light from leaking under it.
fn shadow_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf shadow"),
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
        primitive: wgpu::PrimitiveState { cull_mode: None, ..wgpu::PrimitiveState::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: SHADOW_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

/// The sky: drawn first, behind everything, without touching the depth buffer.
fn sky_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, samples: u32) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf sky"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState { cull_mode: None, ..wgpu::PrimitiveState::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..wgpu::MultisampleState::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

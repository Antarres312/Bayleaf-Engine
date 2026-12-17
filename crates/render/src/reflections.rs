//! Reflection Volumes on the GPU. A volume draws the scene from its box's centre six times, once
//! along each axis, into the faces of a cube of pictures; the faces get their smaller copies; then
//! the frame's reflection maps (`shaders/reflections.wgsl`) get the volume's layer: an octahedral
//! map, every level of it blurred over a wider cone than the one before, for rougher surfaces. The
//! shapes read it in `bl_reflected` (`shaders/common.wgsl`).
//!
//! The faces are drawn by ordinary cameras, each turned so that the six together hold the scene
//! upside down as a cube map reads it: no camera mirrors the picture, so every shape keeps its
//! front faces. Reading the faces turns the direction back (`in_cube`).
//!
//! Nothing here runs for a frame without volumes. A volume whose update is Once is drawn again
//! only when its [`ReflectionVolumeItem::version`] changes.
//!
//! Scene Reflections are one more such volume, made by the renderer rather than placed: a box
//! around all of the frame's shapes, drawn from a point among them ([`ScenePlace`]), behind every
//! placed volume (it is last, so a placed one covers it where they overlap). It is drawn again
//! only when the scene changes ([`crate::Frame::scene_version`]) and has kept still for
//! [`SCENE_REFLECTION_SETTLE`], at [`crate::Frame::scene_reflection_size`].

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Mat4, Vec3};

use crate::extract::{CameraView, Frame, ReflectionVolumeItem};
use crate::gpu::{HDR_FORMAT, RenderTarget};

/// Each face's direction and the camera's up for it, in the cube's order (+X, -X, +Y, -Y, +Z, -Z):
/// every face upside down, so the +Y face holds what lies below and the -Y face what lies above.
const FACES: [(Vec3, Vec3); 6] =
    [(Vec3::X, Vec3::NEG_Y), (Vec3::NEG_X, Vec3::NEG_Y), (Vec3::NEG_Y, Vec3::NEG_Z), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::NEG_Y), (Vec3::NEG_Z, Vec3::NEG_Y)];
/// Under this id Scene Reflections keep their layer of the maps; no object has it.
pub const SCENE_ID: StableId = StableId::from_u128(u128::MAX);
/// The sizes Scene Reflections may draw their six pictures at, in pixels a side (Project Settings >
/// Graphics), and the size unless the project says otherwise: sharp enough for a mirror (its maps
/// are twice as large, 1024 texels a side: about 11 MB a layer with their smaller copies).
pub const SCENE_REFLECTION_SIZES: [u32; 4] = [128, 256, 512, 1024];
pub const DEFAULT_SCENE_REFLECTION_SIZE: u32 = 512;
/// How long the scene keeps still, after a change, before Scene Reflections are drawn again (the
/// first time they are drawn at once): while an object is dragged the views stay smooth, and the
/// reflection follows when it stops.
pub const SCENE_REFLECTION_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
/// How high above the bottom of the shapes' bounds Scene Reflections draw the scene from, at
/// most (about a person's eye), and how much room the box leaves around the shapes.
const SCENE_EYE: f64 = 1.5;
const SCENE_ROOM: f64 = 0.05;
/// The least height of Scene Reflections' box, so a flat scene (a floor alone) is still seen
/// from above it.
const SCENE_LEAST_HEIGHT: f64 = 2.0;
/// How far from the shapes standing in the scene Scene Reflections try to draw it from, and how
/// many steps across the box (each way) they look for such a point in.
const SCENE_CLEARANCE: f64 = 1.5;
const SCENE_TRIES: u32 = 12;

/// Where Scene Reflections stand, in the world (so the camera moving changes nothing): a box
/// around the frame's shapes when they were drawn, and the point they were drawn from (up to
/// [`SCENE_EYE`] above the box's bottom, clear of the shapes standing in it and near their
/// middle; see [`ScenePlace::around`]). The scene's version they show is kept
/// with them, so the renderer draws them again only when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScenePlace {
    pub(crate) version: u64,
    lo: DVec3,
    hi: DVec3,
    at: DVec3,
}

impl ScenePlace {
    /// Around `frame`'s shapes (not its sprites or text); `None` when it has none.
    pub(crate) fn around(frame: &Frame) -> Option<Self> {
        let boxes: Vec<(Vec3, Vec3)> = frame
            .items
            .iter()
            .filter(|i| i.sprite.is_none() && i.text.is_none())
            .filter_map(|item| {
                let (a, b) = item.local_bounds();
                let middle = item.model.transform_point3((a + b) * 0.5);
                let half = (b - a) * 0.5;
                let reach =
                    item.model.x_axis.truncate().abs() * half.x + item.model.y_axis.truncate().abs() * half.y + item.model.z_axis.truncate().abs() * half.z;
                (middle.is_finite() && reach.is_finite()).then_some((middle - reach, middle + reach))
            })
            .collect();
        let (lo, hi) = boxes.iter().fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(lo, hi), (a, b)| (lo.min(*a), hi.max(*b)));
        if !(lo.is_finite() && hi.is_finite()) {
            return None;
        }
        let origin = frame.camera.origin;
        let room = DVec3::splat(SCENE_ROOM);
        let lo = lo.as_dvec3() + origin - room;
        let mut hi = hi.as_dvec3() + origin + room;
        hi.y = hi.y.max(lo.y + SCENE_LEAST_HEIGHT);
        let middle = (lo + hi) * 0.5;
        let height = lo.y + ((hi.y - lo.y) * 0.5).min(SCENE_EYE);
        // The shapes narrower than half the scene, which the point keeps clear of: a wider one (the
        // ground, a room) is what the pictures should show around them.
        let across = (hi - lo) * 0.5;
        let standing: Vec<(DVec3, DVec3)> =
            boxes.iter().map(|(a, b)| (a.as_dvec3() + origin, b.as_dvec3() + origin)).filter(|(a, b)| b.x - a.x < across.x && b.z - a.z < across.z).collect();
        let (near_lo, near_hi) = standing.iter().fold((hi, lo), |(l, h), (a, b)| (l.min(*a), h.max(*b)));
        let aim = if standing.is_empty() { middle } else { (near_lo + near_hi) * 0.5 };
        // Of points across the box at that height, the one furthest from those shapes, up to
        // [`SCENE_CLEARANCE`] (so none stands inside a shape or close against one, which would
        // fill its pictures), and of those the nearest the shapes' middle.
        let clearance = |p: DVec3| standing.iter().map(|(a, b)| (*a - p).max(p - *b).max(DVec3::ZERO).length()).fold(f64::INFINITY, f64::min);
        let mut at = DVec3::new(aim.x, height, aim.z);
        let mut best = (clearance(at).min(SCENE_CLEARANCE), 0.0);
        for i in 0..=SCENE_TRIES {
            for j in 0..=SCENE_TRIES {
                let share = |k: u32| 0.05 + 0.9 * f64::from(k) / f64::from(SCENE_TRIES);
                let p = DVec3::new(lo.x + (hi.x - lo.x) * share(i), height, lo.z + (hi.z - lo.z) * share(j));
                let score = (clearance(p).min(SCENE_CLEARANCE), -(p - aim).length());
                if score.0 > best.0 || (score.0 == best.0 && score.1 > best.1) {
                    (at, best) = (p, score);
                }
            }
        }
        Some(Self { version: frame.scene_version, lo, hi, at })
    }

    /// As a volume of a frame measured from `origin`, drawn `size` pixels a side (one of
    /// [`SCENE_REFLECTION_SIZES`], else the nearest below); a new size draws it again.
    pub(crate) fn volume(&self, origin: DVec3, size: u32) -> ReflectionVolumeItem {
        let resolution = SCENE_REFLECTION_SIZES.iter().copied().filter(|s| *s <= size).max().unwrap_or(SCENE_REFLECTION_SIZES[0]);
        let lo = (self.lo - origin).as_vec3();
        let extent = (self.hi - self.lo).as_vec3().max(Vec3::splat(1e-3));
        ReflectionVolumeItem {
            object: SCENE_ID,
            to_box: Mat4::from_scale(extent.recip()) * Mat4::from_translation(-lo),
            capture: (self.at - origin).as_vec3(),
            extent,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution,
            every_frame: false,
            version: self.version ^ u64::from(resolution).rotate_left(40),
        }
    }
}

/// How near and far the faces' cameras see.
const NEAR: f32 = 0.05;
const FAR: f32 = 5000.0;

/// Texels along each side of the reflection maps for a volume of `resolution` pixels a face: about
/// as many directions as the six faces hold, as a power of two.
pub(crate) fn map_size(resolution: u32) -> u32 {
    resolution.saturating_mul(2).next_power_of_two().clamp(32, 2048)
}

/// Levels of a reflection map `size` texels a side: down to 8 texels.
fn map_levels(size: u32) -> u32 {
    size.max(1).ilog2().saturating_sub(2).max(1)
}

/// Layers for `count` volumes: 2, 4 or 8, never 1 or a multiple of 6, which OpenGL would take for a
/// single picture or a cube.
fn layers_for(count: usize) -> u32 {
    match count {
        0..=2 => 2,
        3..=4 => 4,
        _ => 8,
    }
}

/// [`Probes::place`] over the layers' `slots`; layers no volume of the frame holds are let go.
fn place_in(slots: &mut [Option<(StableId, u64)>], volumes: &[ReflectionVolumeItem]) -> Vec<(u32, bool)> {
    let mut placed: Vec<Option<(u32, bool)>> = volumes
        .iter()
        .map(|v| {
            let layer = slots.iter().position(|s| s.is_some_and(|(object, _)| object == v.object))?;
            let stale = v.every_frame || slots[layer].is_none_or(|(_, version)| version != v.version);
            Some((layer as u32, stale))
        })
        .collect();
    let held: Vec<u32> = placed.iter().flatten().map(|(layer, _)| *layer).collect();
    let mut free = (0..slots.len() as u32).filter(|layer| !held.contains(layer));
    for spot in placed.iter_mut().filter(|p| p.is_none()) {
        *spot = free.next().map(|layer| (layer, true));
    }
    for (layer, slot) in slots.iter_mut().enumerate() {
        if !held.contains(&(layer as u32)) {
            *slot = None;
        }
    }
    placed.into_iter().map(|p| p.unwrap_or((0, false))).collect()
}

/// The frame a volume draws one face of: `frame`'s scene seen from the volume's centre, without
/// the volume's own object, shapes too small to cover a texel, the editor's selection and grid,
/// post-processing or other volumes (shapes in its pictures reflect the sky).
pub(crate) fn capture_frame(frame: &Frame, volume: &ReflectionVolumeItem) -> Frame {
    let seen = |item: &&crate::DrawItem| {
        if item.object == volume.object {
            return false;
        }
        let (lo, hi) = item.local_bounds();
        let scale = item.model.x_axis.truncate().length().max(item.model.y_axis.truncate().length()).max(item.model.z_axis.truncate().length());
        let radius = (hi - lo).length() * 0.5 * scale;
        let away = item.model.transform_point3((lo + hi) * 0.5).distance(volume.capture);
        radius * volume.resolution as f32 >= away
    };
    Frame {
        camera: face_camera(frame, volume, 0),
        items: frame
            .items
            .iter()
            .filter(seen)
            .map(|item| {
                let mut item = item.clone();
                // Scene Reflections see only the shapes' fronts: one whose box holds the point they
                // are drawn from shows nothing of itself from inside (a room's walls, facing in,
                // still show).
                item.look.double_sided &= volume.object != SCENE_ID;
                item
            })
            .collect(),
        lights: frame.lights.clone(),
        ambient2d: frame.ambient2d,
        lights2d: frame.lights2d.clone(),
        shadow_edges2d: frame.shadow_edges2d.clone(),
        shadow_opacity2d: frame.shadow_opacity2d.clone(),
        ambient: frame.ambient,
        ambient_ground: frame.ambient_ground,
        clear_color: frame.clear_color,
        sky: frame.sky,
        sky_image: frame.sky_image.clone(),
        baked_lights: frame.baked_lights.clone(),
        reflection_volumes: Vec::new(),
        scene_reflections: false,
        scene_reflection_size: frame.scene_reflection_size,
        scene_version: frame.scene_version,
        mirrors: Vec::new(),
        clip_plane: None,
        particle_systems: frame.particle_systems.clone(),
        still: frame.still.clone(),
        hide_covered: false,
        // Scene Reflections leave the sky out, so it is reflected in the ray's own direction.
        background: volume.object != SCENE_ID,
        fog: frame.fog,
        show_grid: false,
        selected: None,
        shadows: frame.shadows,
        post: crate::PostSettings::default(),
        highlighted: Vec::new(),
        time: frame.time,
        mode: crate::DrawMode::Lit,
    }
}

/// The camera that draws face `face` of `volume`, measured from `frame`'s origin.
pub(crate) fn face_camera(frame: &Frame, volume: &ReflectionVolumeItem, face: usize) -> CameraView {
    let (dir, up) = FACES[face.min(5)];
    CameraView {
        view: Mat4::look_at_rh(volume.capture, volume.capture + dir, up),
        proj: Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, NEAR, FAR),
        position: volume.capture,
        origin: frame.camera.origin,
    }
}

/// The frame's reflection maps, one layer a volume, and what makes them.
pub(crate) struct Probes {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    size: u32,
    levels: u32,
    /// Each layer's volume and the version it holds; `None` for a layer not drawn.
    slots: Vec<Option<(StableId, u64)>>,
    /// The faces a volume is drawn into, kept for the next.
    capture: Option<Capture>,
    filter: Option<Filter>,
}

/// Where one volume's scene is drawn: a target of the faces' size, and the cube of faces with their
/// smaller copies.
pub(crate) struct Capture {
    resolution: u32,
    pub(crate) target: RenderTarget,
    cube: wgpu::Texture,
    levels: u32,
}

/// The pipelines that make a volume's pictures ready.
struct Filter {
    layout: wgpu::BindGroupLayout,
    down: wgpu::RenderPipeline,
    convert: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    /// Each pass's numbers, at its own offset.
    steps: wgpu::Buffer,
    stride: u64,
}

/// Most passes one volume's pictures take: the faces' smaller copies (six a level, up to eleven
/// levels) and the map's levels.
const MOST_PASSES: u64 = 6 * 11 + 12;

impl Probes {
    /// Maps of `size` texels a side and `layers` layers (a black stand-in: one texel a side).
    pub(crate) fn new(device: &wgpu::Device, size: u32, layers: u32) -> Self {
        let levels = if size > 1 { map_levels(size) } else { 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf reflection maps"),
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf reflection sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self { texture, view, sampler, size, levels, slots: vec![None; layers as usize], capture: None, filter: None }
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    /// The level of the maps' smallest copy.
    pub(crate) fn top_level(&self) -> f32 {
        self.levels.saturating_sub(1) as f32
    }

    /// Makes the maps fit `volumes` (as large as the sharpest one asks, a layer for each), anew when
    /// they do not; returns whether they were made anew (and so every volume must be drawn again).
    pub(crate) fn fit(&mut self, device: &wgpu::Device, volumes: &[ReflectionVolumeItem]) -> bool {
        let size = map_size(volumes.iter().map(|v| v.resolution).max().unwrap_or(16));
        if self.size == size && self.slots.len() >= volumes.len() {
            return false;
        }
        let mut made = Self::new(device, size, layers_for(volumes.len()));
        made.capture = self.capture.take();
        made.filter = self.filter.take();
        *self = made;
        true
    }

    /// Gives each of `volumes` a layer: the one it had, else one no volume of the frame holds.
    /// Returns each one's layer and whether it must be drawn now.
    pub(crate) fn place(&mut self, volumes: &[ReflectionVolumeItem]) -> Vec<(u32, bool)> {
        place_in(&mut self.slots, volumes)
    }

    /// The layer holding `object`'s pictures, once they are drawn.
    pub(crate) fn layer_of(&self, object: StableId) -> Option<u32> {
        self.slots.iter().position(|s| s.is_some_and(|(o, _)| o == object)).map(|layer| layer as u32)
    }

    /// The faces to draw a volume of `resolution` pixels a face into, at `samples` per pixel; give
    /// them back with [`Self::put_capture`].
    pub(crate) fn take_capture(&mut self, device: &wgpu::Device, resolution: u32, samples: u32) -> Capture {
        match self.capture.take() {
            Some(capture) if capture.resolution == resolution && capture.target.samples() == samples => capture,
            _ => {
                let levels = resolution.max(1).ilog2() + 1;
                let cube = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("bayleaf reflection faces"),
                    size: wgpu::Extent3d { width: resolution, height: resolution, depth_or_array_layers: 6 },
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                Capture { resolution, target: RenderTarget::with_samples(device, resolution, resolution, samples), cube, levels }
            }
        }
    }

    pub(crate) fn put_capture(&mut self, capture: Capture) {
        self.capture = Some(capture);
    }

    /// Copies what `capture`'s target holds (the scene drawn, before post-processing) into face
    /// `face` of its cube.
    pub(crate) fn store_face(device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture, face: usize) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf reflection face") });
        encoder.copy_texture_to_texture(
            capture.target.hdr_texture().as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                texture: &capture.cube,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: face as u32 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width: capture.resolution, height: capture.resolution, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
    }

    /// Makes `capture`'s faces' smaller copies, then fills layer `layer` of the maps from them, and
    /// marks the layer as holding `volume`'s pictures.
    pub(crate) fn finish(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture, layer: u32, volume: &ReflectionVolumeItem) {
        let filter = self.filter.get_or_insert_with(|| Filter::new(device));
        // Each pass's numbers first, one write, then every pass in one go.
        let mut steps: Vec<[f32; 4]> = Vec::new();
        for _ in 1..capture.levels {
            for face in 0..6 {
                steps.push([face as f32, 0.0, 0.0, 0.0]);
            }
        }
        let face_texel = std::f32::consts::FRAC_PI_2 / capture.resolution.max(1) as f32;
        for level in 0..self.levels {
            let size = (self.size >> level).max(1) as f32;
            let rough = if self.levels > 1 { level as f32 / (self.levels - 1) as f32 } else { 0.0 };
            let spread = rough * rough * 1.2;
            // The faces' level whose texels are about as far apart as the map's or the taps'.
            let apart = (3.54 / size).max(spread / 3.0);
            let read = (apart / face_texel).log2().clamp(0.0, capture.levels.saturating_sub(1) as f32);
            steps.push([0.0, spread, read, 0.0]);
        }
        let stride = filter.stride as usize / std::mem::size_of::<[f32; 4]>();
        let mut data = vec![[0.0f32; 4]; steps.len() * stride];
        for (i, step) in steps.iter().enumerate() {
            data[i * stride] = *step;
        }
        if steps.len() as u64 > MOST_PASSES {
            return;
        }
        queue.write_buffer(&filter.steps, 0, bytemuck::cast_slice(&data));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf reflection maps") });
        let mut at = 0u64;
        for level in 1..capture.levels {
            let source = capture.cube.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::Cube),
                base_mip_level: level - 1,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let group = filter.group(device, &source);
            for face in 0..6 {
                let into = capture.cube.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    base_array_layer: face,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                Filter::pass(&mut encoder, &into, &filter.down, &group, (at * filter.stride) as u32);
                at += 1;
            }
        }
        let whole = capture.cube.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
        let group = filter.group(device, &whole);
        for level in 0..self.levels {
            let into = self.texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            Filter::pass(&mut encoder, &into, &filter.convert, &group, (at * filter.stride) as u32);
            at += 1;
        }
        queue.submit([encoder.finish()]);
        if let Some(slot) = self.slots.get_mut(layer as usize) {
            *slot = Some((volume.object, volume.version));
        }
    }
}

impl Filter {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf reflection filter layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf reflection filter shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/reflections.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf reflection filter pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |entry: &str| {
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
                    targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf reflection filter sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let stride = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let steps = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf reflection filter steps"),
            size: stride * MOST_PASSES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { down: make("fs_down"), convert: make("fs_convert"), layout, sampler, steps, stride }
    }

    fn group(&self, device: &wgpu::Device, source: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf reflection filter group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.steps, offset: 0, size: wgpu::BufferSize::new(16) }),
                },
            ],
        })
    }

    fn pass(encoder: &mut wgpu::CommandEncoder, into: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, offset: u32) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf reflection filter pass"),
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
        pass.set_bind_group(0, group, &[offset]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_keeps_its_layer_and_is_drawn_again_only_when_it_changes() {
        let volume = |object: u128, version: u64| ReflectionVolumeItem {
            object: StableId::from_u128(object),
            to_box: Mat4::IDENTITY,
            capture: Vec3::splat(0.5),
            extent: Vec3::ONE,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution: 64,
            every_frame: false,
            version,
        };
        let mut slots = vec![None; 2];
        let mut place = |volumes: &[ReflectionVolumeItem]| {
            let placed = place_in(&mut slots, volumes);
            // Drawn: each placed layer now holds its volume.
            for ((layer, _), v) in placed.iter().zip(volumes) {
                slots[*layer as usize] = Some((v.object, v.version));
            }
            placed
        };
        let first = place(&[volume(1, 7), volume(2, 7)]);
        assert!(first.iter().all(|(_, stale)| *stale), "new volumes are drawn");
        assert_ne!(first[0].0, first[1].0, "each volume has its own layer");
        let again = place(&[volume(2, 7), volume(1, 7)]);
        assert!(again.iter().all(|(_, stale)| !stale), "unchanged volumes are not drawn again");
        assert_eq!((again[0].0, again[1].0), (first[1].0, first[0].0), "each keeps its layer");
        let changed = place(&[volume(1, 8), volume(2, 7)]);
        assert!(changed[0].1 && !changed[1].1, "only the changed one is drawn again");
    }
}

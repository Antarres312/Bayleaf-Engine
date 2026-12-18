//! Post-processing: the passes after the scene that make the displayed picture from its high-range
//! colour (`shaders/post.wgsl`): bloom down and up a chain of half-size pictures, then one pass with
//! exposure, tone mapping, colour adjustments, vignette, depth fog, ambient occlusion and
//! antialiasing. With [`PostSettings::default`] the picture is the scene's colour, clamped.
//!
//! Ambient occlusion is worked out before that (`shaders/openness.wgsl`) from what the shapes'
//! surface pass wrote ([`SurfaceBuffers`]): how open each point is, blurred over its own surface,
//! as how much of each pixel's colour stays; it darkens only the light from all around.
//!
//! Screen reflections come first (`shaders/ssr.wgsl`): from the scene's colour and what the shapes'
//! surface pass wrote ([`SurfaceBuffers`]) into a colour of their own, which the other effects then
//! read in place of the scene's. Their rays walk a pyramid of the picture's nearest depths and read
//! blurred copies of its colour ([`crate::pyramid`]).

use std::sync::Arc;

use crate::gpu::{COLOR_FORMAT, HDR_FORMAT, RenderTarget};

/// What post-processing a frame gets. The default changes nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct PostSettings {
    /// Brightness before tone mapping; 1 as drawn.
    pub exposure: f32,
    /// A filmic curve from high-range colour to the screen; off, colours above 1 clip.
    pub tone_mapping: bool,
    /// How strongly bright parts glow; 0 for no bloom.
    pub bloom: f32,
    /// Brightness from which parts glow.
    pub bloom_threshold: f32,
    /// 1 as drawn; more stretches colours away from mid grey.
    pub contrast: f32,
    /// 1 as drawn; 0 grey.
    pub saturation: f32,
    /// A colour lookup image (see `bayleaf_scene::post::ColorAdjustment::lookup`), after contrast
    /// and saturation; one of another size is not used.
    pub lookup: Option<Arc<bayleaf_assets::Image>>,
    /// How much of the lookup applies, 0 to 1.
    pub lookup_strength: f32,
    /// How dark the corners go, 0 to 1; 0 for none.
    pub vignette: f32,
    /// How gradually the vignette sets in, 0 to 1.
    pub vignette_smoothness: f32,
    /// Fog by distance from the camera: linear RGB colour, the distance where it starts and where it
    /// hides everything.
    pub fog: Option<([f32; 3], f32, f32)>,
    /// How much of the fog shows, 0 to 1: 1 as set, less while an Effects Area's fog fades in.
    pub fog_amount: f32,
    /// How dark creases and corners go (ambient occlusion), 0 to 1; 0 for none.
    pub occlusion: f32,
    /// How far around a point occlusion looks, in world units.
    pub occlusion_radius: f32,
    /// How the remaining jagged edges of the finished picture are smoothed.
    pub antialiasing: bayleaf_scene::post::Antialiasing,
    /// How much of what smooth surfaces' reflected rays meet on the screen replaces their
    /// reflection (screen reflections), 0 to 1; 0 for none.
    pub reflections: f32,
    /// How far those rays go, in world units.
    pub reflection_distance: f32,
    /// How hard each ray looks (the post-processing asset's Quality, 4 to 128): see
    /// [`reflection_steps`] for the steps it takes.
    pub reflection_steps: u32,
}

impl Default for PostSettings {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            tone_mapping: false,
            bloom: 0.0,
            bloom_threshold: 1.0,
            contrast: 1.0,
            saturation: 1.0,
            lookup: None,
            lookup_strength: 1.0,
            vignette: 0.0,
            vignette_smoothness: 0.5,
            fog: None,
            fog_amount: 1.0,
            occlusion: 0.0,
            occlusion_radius: 0.5,
            antialiasing: bayleaf_scene::post::Antialiasing::Off,
            reflections: 0.0,
            reflection_distance: 20.0,
            reflection_steps: 32,
        }
    }
}

impl PostSettings {
    /// These settings blended toward `to` by `t` (0 these, 1 `to`), as an Effects Area blends its
    /// effects over the camera's: amounts and settings go smoothly, an effect that is off counting
    /// as its amount at none (and its settings as the other's); what cannot be mixed (tone mapping
    /// on or off, the antialiasing choice, which lookup image when both have a different one) is
    /// `to`'s from halfway.
    pub fn blend(&self, to: &PostSettings, t: f32) -> PostSettings {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        // A setting of an effect only one side has comes from that side.
        let setting = |on_a: bool, a: f32, on_b: bool, b: f32| match (on_a, on_b) {
            (true, false) => a,
            (false, true) => b,
            _ => mix(a, b),
        };
        let late = t >= 0.5;
        let (lookup, lookup_strength) = {
            let strength = |s: &PostSettings| if s.lookup.is_some() { s.lookup_strength } else { 0.0 };
            let image = match (&self.lookup, &to.lookup) {
                (Some(a), Some(b)) if !Arc::ptr_eq(a, b) => Some(if late { b.clone() } else { a.clone() }),
                (a, b) => a.clone().or_else(|| b.clone()),
            };
            (image, mix(strength(self), strength(to)))
        };
        let fog_amount = |s: &PostSettings| if s.fog.is_some() { s.fog_amount } else { 0.0 };
        let fog = match (self.fog, to.fog) {
            (Some((ca, sa, ea)), Some((cb, sb, eb))) => Some(([mix(ca[0], cb[0]), mix(ca[1], cb[1]), mix(ca[2], cb[2])], mix(sa, sb), mix(ea, eb))),
            (a, b) => a.or(b),
        };
        PostSettings {
            exposure: mix(self.exposure, to.exposure),
            tone_mapping: if late { to.tone_mapping } else { self.tone_mapping },
            bloom: mix(self.bloom, to.bloom),
            bloom_threshold: setting(self.bloom > 0.0, self.bloom_threshold, to.bloom > 0.0, to.bloom_threshold),
            contrast: mix(self.contrast, to.contrast),
            saturation: mix(self.saturation, to.saturation),
            lookup,
            lookup_strength,
            vignette: mix(self.vignette, to.vignette),
            vignette_smoothness: setting(self.vignette > 0.0, self.vignette_smoothness, to.vignette > 0.0, to.vignette_smoothness),
            fog,
            fog_amount: mix(fog_amount(self), fog_amount(to)),
            occlusion: mix(self.occlusion, to.occlusion),
            occlusion_radius: setting(self.occlusion > 0.0, self.occlusion_radius, to.occlusion > 0.0, to.occlusion_radius),
            antialiasing: if late { to.antialiasing } else { self.antialiasing },
            reflections: mix(self.reflections, to.reflections),
            reflection_distance: setting(self.reflections > 0.0, self.reflection_distance, to.reflections > 0.0, to.reflection_distance),
            reflection_steps: match (self.reflections > 0.0, to.reflections > 0.0) {
                (true, false) => self.reflection_steps,
                (false, true) => to.reflection_steps,
                _ => mix(self.reflection_steps as f32, to.reflection_steps as f32).round() as u32,
            },
        }
    }
}

/// What screen reflections read of the shapes, drawn by a pass of their own after the scene
/// (`fs_surface` in the 3D path's shader), what they make of it and the colour they write: made for
/// a target the first time it draws them (a target of another size has its own).
pub(crate) struct SurfaceBuffers {
    /// xyz: the normal, w: roughness.
    pub(crate) normal: wgpu::TextureView,
    /// rgb: the reflection the scene's colour holds there, a: 1 where a shape is.
    pub(crate) reflected: wgpu::TextureView,
    /// rgb: how much of what lies in the mirror direction it shows.
    pub(crate) weight: wgpu::TextureView,
    pub(crate) depth: wgpu::TextureView,
    /// The nearest depth of each cell, a level a size of cell ([`crate::pyramid`]): all of it, and
    /// each level.
    nearest: wgpu::TextureView,
    nearest_levels: Vec<wgpu::TextureView>,
    /// The scene's colour and its blurred copies: the texture (its first level is copied from the
    /// scene's colour), all of it, and each level.
    color: wgpu::Texture,
    color_all: wgpu::TextureView,
    color_levels: Vec<wgpu::TextureView>,
    /// What the rays found (`fs_trace`).
    traced: wgpu::TextureView,
    /// How open each point is (`fs_open`), and how much of each pixel's colour stays once
    /// occlusion darkens it (`fs_open_blur`).
    opened: wgpu::TextureView,
    pub(crate) kept: wgpu::TextureView,
    /// The scene's colour with the reflections.
    pub(crate) out: wgpu::TextureView,
}

/// The formats of [`SurfaceBuffers`]' three colours, in the order the surface pass writes them.
pub const SURFACE_FORMATS: [wgpu::TextureFormat; 3] = [HDR_FORMAT, HDR_FORMAT, wgpu::TextureFormat::Rgba8Unorm];

/// The format of the occlusion's pictures: one number from 0 to 1 a pixel.
const OPEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Most levels of the depth pyramid (cells up to 2048 pixels a side) and of the blurred colours.
const NEAREST_LEVELS: u32 = 12;
const COLOR_LEVELS: u32 = 7;

impl SurfaceBuffers {
    pub(crate) fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let texture = |label, format, levels: u32, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let drawn = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let make = |label, format| texture(label, format, 1, drawn).create_view(&wgpu::TextureViewDescriptor::default());
        let nearest = texture("bayleaf nearest depths", crate::pyramid::NEAREST_FORMAT, crate::pyramid::levels(width, height, NEAREST_LEVELS), drawn);
        let color = texture("bayleaf blurred colours", HDR_FORMAT, crate::pyramid::levels(width, height, COLOR_LEVELS), drawn | wgpu::TextureUsages::COPY_DST);
        Self {
            normal: make("bayleaf surface normals", SURFACE_FORMATS[0]),
            reflected: make("bayleaf surface reflections", SURFACE_FORMATS[1]),
            weight: make("bayleaf surface reflection weights", SURFACE_FORMATS[2]),
            depth: make("bayleaf surface depth", crate::gpu::DEPTH_FORMAT),
            nearest_levels: crate::pyramid::level_views(&nearest, 0),
            nearest: nearest.create_view(&wgpu::TextureViewDescriptor::default()),
            color_levels: crate::pyramid::level_views(&color, 0),
            color_all: color.create_view(&wgpu::TextureViewDescriptor::default()),
            color,
            traced: make("bayleaf reflection rays", HDR_FORMAT),
            opened: make("bayleaf openness", OPEN_FORMAT),
            kept: make("bayleaf occlusion", OPEN_FORMAT),
            out: make("bayleaf reflected colour", HDR_FORMAT),
        }
    }
}

/// The screen reflections' passes: the rays (`fs_trace`), then what they found put in place of the
/// shapes' own reflections (`fs_resolve`).
struct Reflect {
    /// Only the frame's values (`globals`), in place of the shapes' whole group 0: the rays read
    /// none of its pictures, and OpenGL (and WebGL) gives every picture in a pipeline's groups one of
    /// only 16 slots, whether the shader reads it or not, which the 10 there and the rays' own 7
    /// would pass.
    camera_layout: wgpu::BindGroupLayout,
    layout: wgpu::BindGroupLayout,
    trace: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    /// Reads the blurred colours between their levels.
    sampler: wgpu::Sampler,
    pyramid: crate::pyramid::Pyramid,
}

impl Reflect {
    fn new(device: &wgpu::Device) -> Self {
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf screen reflections camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let plain = |binding| texture_entry(binding, wgpu::TextureSampleType::Float { filterable: false }, false);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf screen reflections layout"),
            entries: &[
                texture_entry(0, wgpu::TextureSampleType::Float { filterable: true }, false),
                plain(1),
                plain(2),
                plain(3),
                plain(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                plain(7),
                plain(8),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf screen reflections shader"),
            source: wgpu::ShaderSource::Wgsl(crate::gpu::with_common(include_str!("shaders/ssr.wgsl")).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf screen reflections pipeline layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&layout)],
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
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf screen reflections params"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf screen reflections sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self { camera_layout, layout, trace: make("fs_trace"), resolve: make("fs_resolve"), params, sampler, pyramid: crate::pyramid::Pyramid::new(device) }
    }
}

/// Ambient occlusion's passes: how open each point is (`fs_open`), then that blurred over its own
/// surface as how much of each pixel's colour stays (`fs_open_blur`).
struct Occlude {
    layout: wgpu::BindGroupLayout,
    open: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    params: wgpu::Buffer,
}

impl Occlude {
    fn new(device: &wgpu::Device, globals_layout: &wgpu::BindGroupLayout) -> Self {
        let plain = |binding| texture_entry(binding, wgpu::TextureSampleType::Float { filterable: false }, false);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf occlusion layout"),
            entries: &[
                plain(0),
                plain(1),
                plain(2),
                plain(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf occlusion shader"),
            source: wgpu::ShaderSource::Wgsl(crate::gpu::with_common(include_str!("shaders/openness.wgsl")).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf occlusion pipeline layout"),
            bind_group_layouts: &[Some(globals_layout), Some(&layout)],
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
                    targets: &[Some(wgpu::ColorTargetState { format: OPEN_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf occlusion params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { layout, open: make("fs_open"), blur: make("fs_open_blur"), params }
    }
}

/// The most steps a screen reflection's ray takes through the depth pyramid for a Quality of
/// `steps` (`bayleaf_scene::post::ScreenReflections::steps`) in a picture `height` pixels tall:
/// each step crosses a cell of any size, but a ray that skims a surface crosses it a pixel at a
/// time, so the steps grow with the picture; even the lowest Quality follows such a ray across most
/// of the picture, and more lets a ray go on behind more shapes it passes.
pub(crate) fn reflection_steps(steps: u32, height: u32) -> u32 {
    let base = 128 + 3 * steps.min(128);
    let scale = (height as f32 / 720.0).max(1.0);
    ((base as f32 * scale) as u32).min(1024)
}

/// Steps of the bloom chain, each half the size of the one before.
pub(crate) const BLOOM_LEVELS: usize = 5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PostRaw {
    a: [f32; 4],
    b: [f32; 4],
    fog: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
}

/// The steps per side of a lookup image, when it is one.
fn lookup_steps(image: &bayleaf_assets::Image) -> Option<u32> {
    bayleaf_scene::post::is_lookup_size(image.width, image.height).then_some(image.height)
}

impl PostRaw {
    fn of(s: &PostSettings, width: u32, height: u32) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let (fog_color, start, end, on) = match s.fog {
            Some((color, start, end)) => (color, start, end, finite(s.fog_amount, 1.0).clamp(0.0, 1.0)),
            None => ([0.0; 3], 0.0, 1.0, 0.0),
        };
        Self {
            a: [finite(s.exposure, 1.0).max(0.0), f32::from(u8::from(s.tone_mapping)), finite(s.bloom, 0.0).max(0.0), finite(s.bloom_threshold, 1.0).max(0.0)],
            b: [
                finite(s.contrast, 1.0),
                finite(s.saturation, 1.0),
                finite(s.vignette, 0.0).clamp(0.0, 1.0),
                finite(s.vignette_smoothness, 0.5).clamp(0.0, 1.0),
            ],
            fog: [fog_color[0], fog_color[1], fog_color[2], on],
            c: [finite(start, 0.0), finite(end, 1.0), finite(s.occlusion, 0.0).clamp(0.0, 1.0), finite(s.occlusion_radius, 0.5).max(0.01)],
            d: [s.antialiasing as u8 as f32, 1.0 / width.max(1) as f32, 1.0 / height.max(1) as f32, f32::from(u8::from(s.bloom > 0.0))],
            e: match s.lookup.as_deref().and_then(lookup_steps) {
                Some(steps) => [finite(s.lookup_strength, 1.0).clamp(0.0, 1.0), steps as f32, 0.0, 0.0],
                None => [0.0; 4],
            },
        }
    }
}

/// The pipelines and buffers of post-processing.
pub(crate) struct Post {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    finish: wgpu::RenderPipeline,
    bright: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    /// The lookup image on the GPU and the id of the image it is (a 1-pixel stand-in while there is none).
    lookup: (u64, wgpu::Texture, wgpu::TextureView),
    reflect: Reflect,
    occlude: Occlude,
    /// Bound in place of the occlusion when there is none: every pixel's colour stays.
    all_kept: (wgpu::Texture, wgpu::TextureView),
}

/// Id of the stand-in lookup texture.
const NO_LOOKUP: u64 = u64::MAX;

/// A 1-pixel texture bound while there is no lookup image (the shader does not read it then).
fn stand_in_lookup(device: &wgpu::Device) -> (u64, wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf no colour lookup"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (NO_LOOKUP, texture, view)
}

/// A 1-pixel occlusion, which [`Post::run`] fills to keep all of the colour.
fn stand_in_occlusion(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf no occlusion"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OPEN_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// A lookup image as a texture whose samples are its stored numbers (sRGB values, blended as they are).
fn upload_lookup(device: &wgpu::Device, queue: &wgpu::Queue, image: &bayleaf_assets::Image) -> (u64, wgpu::Texture, wgpu::TextureView) {
    use wgpu::util::DeviceExt as _;
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("bayleaf colour lookup"),
            size: wgpu::Extent3d { width: image.width.max(1), height: image.height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &image.rgba,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (image.id, texture, view)
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType, multisampled: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled },
        count: None,
    }
}

impl Post {
    /// For a target of `samples` per pixel: its depth is read multisampled, or plain with 1 sample, and
    /// as unfilterable floats rather than as a depth texture, which the OpenGL backend cannot load from.
    pub(crate) fn new(device: &wgpu::Device, globals_layout: &wgpu::BindGroupLayout, shader_source: String, samples: u32) -> Self {
        let multisampled = samples > 1;
        let shader_source = if multisampled { shader_source } else { shader_source.replace("texture_multisampled_2d<f32>", "texture_2d<f32>") };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf post layout"),
            entries: &[
                texture_entry(0, float, false),
                texture_entry(1, float, false),
                texture_entry(2, wgpu::TextureSampleType::Float { filterable: false }, multisampled),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                texture_entry(5, float, false),
                texture_entry(6, wgpu::TextureSampleType::Float { filterable: false }, false),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf post sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf post params"),
            size: std::mem::size_of::<PostRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bayleaf post shader"), source: wgpu::ShaderSource::Wgsl(shader_source.into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf post pipeline layout"),
            bind_group_layouts: &[Some(globals_layout), Some(&layout)],
            immediate_size: 0,
        });
        let make = |entry: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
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
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        Self {
            finish: make("fs_post", COLOR_FORMAT, None),
            bright: make("fs_bright", HDR_FORMAT, None),
            down: make("fs_down", HDR_FORMAT, None),
            up: make("fs_up", HDR_FORMAT, Some(add)),
            layout,
            sampler,
            params,
            lookup: stand_in_lookup(device),
            reflect: Reflect::new(device),
            occlude: Occlude::new(device, globals_layout),
            all_kept: stand_in_occlusion(device),
        }
    }

    /// Screen reflections: the scene's colour with what smooth shapes' rays meet on it, into
    /// `surfaces.out`, as `settings` say: the depth pyramid and the blurred colours first, then the
    /// rays, then what they found in place of the shapes' own reflections.
    pub(crate) fn reflect(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (target, surfaces): (&RenderTarget, &SurfaceBuffers),
        globals: &wgpu::Buffer,
        settings: &PostSettings,
    ) {
        let reflect = &self.reflect;
        let globals = &device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf screen reflections camera group"),
            layout: &reflect.camera_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        reflect.pyramid.nearest(device, encoder, &surfaces.depth, &surfaces.nearest_levels);
        let (width, height) = target.size();
        encoder.copy_texture_to_texture(
            target.hdr_texture().as_image_copy(),
            surfaces.color.as_image_copy(),
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        reflect.pyramid.blur(device, encoder, &surfaces.color_levels);
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let params = [
            finite(settings.reflections, 0.0).clamp(0.0, 1.0),
            finite(settings.reflection_distance, 20.0).clamp(0.1, 1000.0),
            reflection_steps(settings.reflection_steps, height) as f32,
            surfaces.nearest_levels.len() as f32,
            width as f32,
            height as f32,
            surfaces.color_levels.len() as f32,
            0.0,
        ];
        queue.write_buffer(&reflect.params, 0, bytemuck::cast_slice(&params));
        let group = |traced: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bayleaf screen reflections group"),
                layout: &reflect.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&surfaces.color_all) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&surfaces.normal) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&surfaces.reflected) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&surfaces.weight) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&surfaces.nearest) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&reflect.sampler) },
                    wgpu::BindGroupEntry { binding: 6, resource: reflect.params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(traced) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&surfaces.depth) },
                ],
            })
        };
        // The rays' pass draws into what they found, so it binds another picture where the
        // resolve reads them; it does not read it.
        Self::pass(encoder, &surfaces.traced, true, &reflect.trace, globals, &group(&surfaces.out));
        Self::pass(encoder, &surfaces.out, true, &reflect.resolve, globals, &group(&surfaces.traced));
    }

    /// Ambient occlusion: how much of each pixel's colour stays, into `surfaces.kept`, as `settings`
    /// say: how open each point is, then that blurred over its own surface.
    pub(crate) fn occlude(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (target, surfaces): (&RenderTarget, &SurfaceBuffers),
        globals: &wgpu::BindGroup,
        settings: &PostSettings,
    ) {
        let occlude = &self.occlude;
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let (width, height) = target.size();
        let params = [finite(settings.occlusion, 0.0).clamp(0.0, 1.0), finite(settings.occlusion_radius, 0.5).max(0.01), width as f32, height as f32];
        queue.write_buffer(&occlude.params, 0, bytemuck::cast_slice(&params));
        let group = |opened: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bayleaf occlusion group"),
                layout: &occlude.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&surfaces.depth) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&surfaces.normal) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&surfaces.weight) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(opened) },
                    wgpu::BindGroupEntry { binding: 4, resource: occlude.params.as_entire_binding() },
                ],
            })
        };
        // The first pass binds the blurred picture, which it does not read, where the blur reads
        // the openness.
        Self::pass(encoder, &surfaces.opened, true, &occlude.open, globals, &group(&surfaces.kept));
        Self::pass(encoder, &surfaces.kept, true, &occlude.blur, globals, &group(&surfaces.opened));
    }

    fn group(
        &self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        bloom: &wgpu::TextureView,
        (depth, kept): (&wgpu::TextureView, &wgpu::TextureView),
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf post group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(bloom) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.lookup.2) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(kept) },
            ],
        })
    }

    fn pass(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: bool,
        pipeline: &wgpu::RenderPipeline,
        globals: &wgpu::BindGroup,
        group: &wgpu::BindGroup,
    ) {
        let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf post pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Makes the target's displayed picture from its high-range colour (`scene`: the target's own,
    /// or with screen reflections), as `settings` say, with ambient occlusion's `kept` (from
    /// [`Post::occlude`]) when there is one.
    pub(crate) fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (target, scene, kept): (&RenderTarget, &wgpu::TextureView, Option<&wgpu::TextureView>),
        globals: &wgpu::BindGroup,
        settings: &PostSettings,
    ) {
        let (width, height) = target.size();
        let mut raw = PostRaw::of(settings, width, height);
        if kept.is_none() {
            raw.c[2] = 0.0;
        }
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&raw));
        queue.write_texture(
            self.all_kept.0.as_image_copy(),
            &[255],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let kept = kept.unwrap_or(&self.all_kept.1);
        let depth = (target.depth_view(), kept);
        if let Some(image) = settings.lookup.as_deref().filter(|i| lookup_steps(i).is_some())
            && image.id != self.lookup.0
        {
            self.lookup = upload_lookup(device, queue, image);
        }
        let bloom = target.bloom_views();
        if settings.bloom > 0.0 {
            // Bright parts into the first half-size picture, down the chain, then back up, adding.
            Self::pass(encoder, &bloom[0], true, &self.bright, globals, &self.group(device, scene, &bloom[1], depth));
            for level in 1..bloom.len() {
                Self::pass(encoder, &bloom[level], true, &self.down, globals, &self.group(device, &bloom[level - 1], scene, depth));
            }
            for level in (0..bloom.len() - 1).rev() {
                Self::pass(encoder, &bloom[level], false, &self.up, globals, &self.group(device, &bloom[level + 1], scene, depth));
            }
        }
        Self::pass(encoder, target.view(), true, &self.finish, globals, &self.group(device, scene, &bloom[0], depth));
    }
}

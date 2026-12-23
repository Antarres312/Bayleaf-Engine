//! GPU side: pipelines, buffers and an offscreen render target.

use std::collections::HashMap;

use bayleaf_core::math::Mat4;
use bayleaf_scene::components::Shape;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::extract::{DrawItem, Frame, MAX_BAKED_AREAS, MAX_LIGHTS, MAX_LIGHTS_2D, MAX_REFLECTION_VOLUMES, MAX_SHADOW_EDGES_2D};
use crate::material::CompiledMaterial;
use crate::mesh::{self, Vertex};
use crate::mirrors::MAX_FLAT_MIRRORS;
use crate::path::{DrawPath, Drawn, Layouts, Meshes, PathMaker, Placed, Shared, Stage};

/// Colour format of [`RenderTarget`]. sRGB, so shaders write linear colour.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The scene's own colour, before post-processing makes the displayed picture: high range, linear.
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Samples per pixel of a target made with [`RenderTarget::new`]; 1 draws without multisampling.
pub const DEFAULT_SAMPLES: u32 = 4;
/// The sample counts a target can be drawn with, fewest first. Every GPU has 1 and 4; 2 and 8 only
/// where [`supported_samples`] finds them.
pub const SAMPLE_COUNTS: [u32; 4] = [1, 2, 4, 8];

/// The sample counts `device` can draw the scene with, fewest first: those of [`SAMPLE_COUNTS`] its
/// adapter has for the scene's colour and depth, or 1 and 4 (every GPU's) when the device was made
/// without `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`. On OpenGL only 1: post-processing reads the
/// scene's depth, and wgpu's OpenGL backend (and WebGL always) cannot read a multisampled texture.
pub fn supported_samples(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Vec<u32> {
    if is_gl(device) {
        return vec![1];
    }
    if !device.features().contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        return vec![1, DEFAULT_SAMPLES];
    }
    let (color, depth) = (adapter.get_texture_format_features(HDR_FORMAT).flags, adapter.get_texture_format_features(DEPTH_FORMAT).flags);
    let resolves = color.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
    SAMPLE_COUNTS.into_iter().filter(|&n| n == 1 || resolves && color.sample_count_supported(n) && depth.sample_count_supported(n)).collect()
}

/// The count a target asked for `asked` samples is drawn with: the most of `supported` that is not
/// more than asked, and at least 1.
pub fn usable_samples(asked: u32, supported: &[u32]) -> u32 {
    supported.iter().copied().filter(|&n| n <= asked).max().unwrap_or(1)
}

/// The count `device` draws a target or renderer asked for `asked` samples with: as
/// [`usable_samples`] gives from [`SAMPLE_COUNTS`], and 1 on OpenGL ([`supported_samples`]).
fn device_samples(device: &wgpu::Device, asked: u32) -> u32 {
    if is_gl(device) { 1 } else { usable_samples(asked, &SAMPLE_COUNTS) }
}

/// The selection mask: one channel, set where a selected shape is.
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LightRaw {
    pub direction: [f32; 4],
    pub position: [f32; 4],
    pub radiance: [f32; 4],
    pub extra: [f32; 4],
}

/// A point or spot Light 2D as sprites read it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Light2dRaw {
    /// x, y: where it is; z: its radius; w: the share of the radius it fades over.
    pub place: [f32; 4],
    /// x, y: a spot's direction; z, w: cosines of its outer edge and of where its fade starts (-1
    /// for a point light).
    pub aim: [f32; 4],
    /// rgb: colour times intensity; w: its shadows, 0 none, 1 hard, 2 soft.
    pub radiance: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub ambient: [f32; 4],
    pub light_view_proj: [[f32; 4]; 4],
    // x: lights casting shadows, y: one shadow-map texel in uv.
    pub shadow_count: [f32; 4],
    pub ambient_ground: [f32; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub sky_ground: [f32; 4],
    pub fog: [f32; 4],
    // Per light casting shadows: x: its index in `lights`, y: depth bias, z: how far to push tested
    // points along their normal, w: its first layer of the shadow map.
    pub shadow_lights: [[f32; 4]; MAX_SHADOW_LIGHTS],
    // Per light casting shadows: x: its layers, y: 0 one face, 1 six faces around a point light,
    // 2 sun cascades by view depth.
    pub shadow_modes: [[f32; 4]; MAX_SHADOW_LIGHTS],
    // Per light casting shadows: the view depths where its second, third and fourth cascades start.
    pub shadow_splits: [[f32; 4]; MAX_SHADOW_LIGHTS],
    // World to each layer of the shadow map.
    pub shadow_faces: [[[f32; 4]; 4]; MAX_SHADOW_LAYERS],
    // The ground grid in view coordinates: x, z: the world's position modulo 10 under the eye (the
    // grid's pattern), y: the height of the ground (world y = 0) from the eye.
    pub grid: [f32; 4],
    // x, y: where the world's X and Z axes (world z = 0 and x = 0) are from the eye, along z and x.
    pub grid_axes: [f32; 4],
    // The world point the frame's coordinates start from, for materials that read world positions.
    pub origin: [f32; 4],
    pub lights: [LightRaw; MAX_LIGHTS],
    // rgb: the light Global 2D lights give sprites; w: 1 when the scene has 2D lights (sprites are
    // lit), else 0 (they show their own colours).
    pub ambient2d: [f32; 4],
    // x: point and spot 2D lights in `lights2d`.
    pub lights2d_count: [f32; 4],
    pub lights2d: [Light2dRaw; MAX_LIGHTS_2D],
    // The many lights' clusters: x: lights past `lights`, y: the depth the slices start from, z:
    // slices per unit of the depth's logarithm.
    pub clusters: [f32; 4],
    // A point's depth in view: this row's dot product with it (xyz) plus w.
    pub depth_row: [f32; 4],
    // An image of the surroundings: x: 1 when there is one, y: radians it is turned around the up
    // axis, z: its strength, w: its smallest copy's level.
    pub sky_view: [f32; 4],
    // The light it gives a surface facing each way, over π: nine spherical harmonics (rgb), times
    // its strength and the lighting's ambient.
    pub sky_harmonics: [[f32; 4]; 9],
    // Baked light, for each Baked Light Area the frame lights with: from the frame's space to its
    // box, 0 to 1 along each side.
    pub baked_box: [[[f32; 4]; 4]; MAX_BAKED_AREAS],
    // For each: x: its first layer in the baked light's images; y, z, w: its points along each side.
    pub baked_view: [[f32; 4]; MAX_BAKED_AREAS],
    // x, y, z: the size of the baked light's images; w: how many areas there are.
    pub baked_images: [f32; 4],
    // For each area: x, y: the share of the light maps' layer its light map fills; z: 1 when it
    // has one.
    pub baked_maps: [[f32; 4]; MAX_BAKED_AREAS],
    // The edges of Shadow Casters 2D: from x, y to z, w, counter-clockwise round each shape.
    pub shadow_edges2d: [[f32; 4]; MAX_SHADOW_EDGES_2D],
    // How much light each of those edges stops, 0 to 1, four to an entry in their order.
    pub shadow_opacity2d: [[f32; 4]; MAX_SHADOW_EDGES_2D / 4],
    // x: how the shapes are drawn ([`crate::DrawMode::index`]): 0 lit, 1 unlit, 2 wireframe, 3 lit
    // with wireframe, 4 normals, 5 lighting only.
    pub view_mode: [f32; 4],
    // Reflection Volumes, smallest first, for each: from the frame's space to its box, 0 to 1
    // along each side.
    pub reflection_box: [[[f32; 4]; 4]; MAX_REFLECTION_VOLUMES],
    // For each: xyz: where it drew the scene from; w: its layer of the reflection maps.
    pub reflection_at: [[f32; 4]; MAX_REFLECTION_VOLUMES],
    // For each: xyz: its box's sides' lengths in the world; w: how far inside them it fades out.
    pub reflection_size: [[f32; 4]; MAX_REFLECTION_VOLUMES],
    // For each: x: how bright its reflection is.
    pub reflection_look: [[f32; 4]; MAX_REFLECTION_VOLUMES],
    // x: how many volumes there are; y: the reflection maps' smallest copy's level.
    pub reflections: [f32; 4],
    // Flat Mirrors, in the frame's order, for each: from the frame's space to the clip space of the
    // camera that drew its picture.
    pub mirror_view: [[[f32; 4]; 4]; MAX_FLAT_MIRRORS],
    // For each: its plane, xyz the normal toward the camera, w its offset.
    pub mirror_plane: [[f32; 4]; MAX_FLAT_MIRRORS],
    // For each: x, y: the share of its layer its picture fills (0: not drawn this frame); z: how
    // bright its reflection is; w: how far the shapes' normals bend it.
    pub mirror_look: [[f32; 4]; MAX_FLAT_MIRRORS],
    // x: how many mirrors there are; y: their pictures' smallest copy's level.
    pub mirrors: [f32; 4],
    // Object Reflections, for each: xyz: where its pictures were drawn from (the object's middle);
    // w: its layer of the reflection maps.
    pub object_reflection_at: [[f32; 4]; crate::reflections::MAX_OBJECT_REFLECTIONS],
    // For each: x: how far the object's shapes reach from that middle.
    pub object_reflection_reach: [[f32; 4]; crate::reflections::MAX_OBJECT_REFLECTIONS],
    // x: how many objects reflect pictures of their own.
    pub object_reflections: [f32; 4],
}

pub const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Faces of a point light's shadow: six around it.
pub const SHADOW_FACES: usize = 6;
/// Most lights that cast shadows at once, and most shadow-map layers they use together.
pub const MAX_SHADOW_LIGHTS: usize = 4;
pub const MAX_SHADOW_LAYERS: usize = MAX_SHADOW_LIGHTS * SHADOW_FACES;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct InstanceRaw {
    model: [[f32; 4]; 4],
    // rgb: light given off, a: how much of the occlusion image applies.
    glow: [f32; 4],
    // x: which slots read the second texture coordinates (bits, see `Look::second_uvs`), plus 256
    // times a Flat Mirror's place plus 1 (see `Look::mirror`), y: the texture coordinates' turn, z: alpha (-1 ignored, 0 blended, else the cutoff below
    // which pixels are left out), w: 1 when only the front shows, plus 2 when mirrored.
    look: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
    uv_rect: [f32; 4],
    // x: the first of its skin's matrices in the joint texture, y: 1 when skinned there, or minus
    // how much the wind sways it when not; z and w: the distance from the eye where it starts to
    // fade and where it is gone (w 0: it never fades; below 0, a level of detail fading in or out).
    skin: [f32; 4],
}

impl InstanceRaw {
    /// `object_slot`: the item's object's place plus 1 among the frame's Object Reflections, when
    /// it reflects pictures of its own.
    fn new(item: &DrawItem, selected: bool, skin: Option<u32>, object_slot: Option<u8>) -> Self {
        let look = &item.look;
        let alpha = match look.alpha {
            Some(bayleaf_assets::AlphaMode::Opaque) => -1.0,
            Some(bayleaf_assets::AlphaMode::Mask(cutoff)) => cutoff.max(1e-6),
            Some(bayleaf_assets::AlphaMode::Blend) | None => 0.0,
        };
        let mirrored = bayleaf_core::math::Mat3::from_mat4(item.model).determinant() < 0.0;
        let sides = f32::from(u8::from(!look.double_sided)) + if mirrored { 2.0 } else { 0.0 };
        let wind = look.wind.max(0.0);
        // A sprite cut in nine has no material of its own: its glow and look carry the cut (its
        // borders, then its pixels per unit and whether it repeats).
        // A glyph of text carries its outline and how its atlas reads instead.
        let (glow, look) = match item.sprite.and_then(|s| s.slices) {
            _ if item.text.is_some() => item.text.map(|t| t.raw()).unwrap_or_default(),
            Some(s) => ([s.left, s.right, s.top, s.bottom], [s.pixels_per_unit, f32::from(u8::from(s.tile)), 0.0, 0.0]),
            None => {
                // A light map's layer rides above the two bits of the sides: 4 for the first.
                let light_map = look.light_map.map_or(0.0, |layer| 4.0 * f32::from(layer + 1));
                // A Flat Mirror's place rides above the eight bits of the slots' texture coordinates:
                // 256 for the first.
                let mirror = look.mirror.map_or(0.0, |slot| 256.0 * f32::from(slot + 1));
                // Its place plus 1 among the Object Reflections rides above the mirror's two bits:
                // 1024 for the first.
                let own = object_slot.map_or(0.0, |slot| 1024.0 * f32::from(slot));
                // A material graph showing a model's maps moves their coordinates itself: its
                // glow carries the model's texture transform's offset and scale (bl_model_uv).
                let glow = if look.model_uvs != 0 { item.uv_rect } else { look.emissive.extend(look.occlusion).to_array() };
                (glow, [f32::from(look.second_uvs) + f32::from(look.model_uvs) + mirror + own, look.uv_rotation, alpha, sides + light_map])
            }
        };
        Self {
            model: item.model.to_cols_array_2d(),
            glow,
            look,
            color: item.color.to_array(),
            params: [item.metallic, item.roughness, f32::from(u8::from(selected)), f32::from(u8::from(item.unlit))],
            uv_rect: item.uv_rect,
            skin: {
                let [x, y] = skin.map_or([0.0, -wind], |first| [first as f32, 1.0]);
                let [start, end] = item.fade.unwrap_or([0.0; 2]);
                [x, y, start, end]
            },
        }
    }
}

pub struct GpuMesh {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    /// The directions a material's outline grows each vertex in ([`mesh::outline_normals`]), one
    /// `[f32; 3]` a vertex, read in place of the normals by the outline pipeline.
    pub outline_normals: wgpu::Buffer,
    /// Which vertices stand at one place ([`mesh::welded`]), to work those directions out again
    /// when a posed model's vertices are written over.
    weld: Vec<u32>,
    pub index_count: u32,
    /// The model's version its vertices are of.
    pub version: u64,
}

/// What a frame drew and what the renderer keeps on the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderStats {
    pub draw_calls: u32,
    pub triangles: u64,
    pub mesh_bytes: u64,
    pub image_bytes: u64,
    /// The GPU's own time for the newest frame it has measured, in milliseconds.
    pub gpu_ms: Option<f32>,
    /// Whether the device measures GPU time at all (it needs timestamp queries).
    pub gpu_timed: bool,
    /// Shapes in view the last frame left out, hidden behind others (see [`crate::occlusion`]).
    pub hidden: u32,
    /// The CPU's time finding them, in milliseconds.
    pub hiding_ms: f32,
    /// Blended particle systems the last frame drew in the order their particles started, as
    /// they have room for more than are sorted (see [`crate::particle_system::SORT_MOST`]).
    pub unsorted: u32,
    /// Reflection Volumes the last frame drew the scene around again (six pictures each).
    pub captured: u32,
    /// Whether the last frame drew Scene Reflections' six pictures again.
    pub scene_captured: bool,
    /// Whether the last frame showed Scene Reflections of the scene before its latest change,
    /// waiting for it to keep still ([`crate::SCENE_REFLECTION_SETTLE`]): draw another frame then.
    pub scene_waiting: bool,
    /// Objects whose own reflection pictures (Object Reflections) the last frame drew again (six
    /// each).
    pub objects_captured: u32,
    /// Objects that reflected pictures of their own in the last frame.
    pub object_reflections: u32,
    /// Flat Mirrors the last frame drew the scene for again (one picture each).
    pub mirrored: u32,
    /// Camera Pictures the last frame drew again (one picture each).
    pub pictured: u32,
}

/// Offscreen colour, multisample and depth textures of one size.
pub struct RenderTarget {
    width: u32,
    height: u32,
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    /// The multisampled colour, drawn into and resolved into `hdr_view`; none with 1 sample.
    msaa_view: Option<wgpu::TextureView>,
    samples: u32,
    /// The scene's colour resolved from the multisampled one, which post-processing reads (and a
    /// Reflection Volume copies into its faces).
    hdr: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    /// Where the selected shapes are, for their outline.
    mask_view: wgpu::TextureView,
    /// Bloom's chain of half-size pictures.
    bloom_views: Vec<wgpu::TextureView>,
    /// What screen reflections read and write, made the first time they draw into this target.
    surfaces: std::sync::OnceLock<crate::post::SurfaceBuffers>,
    /// What banded material outlines draw with, made the first time one draws into this target.
    outline_buffers: std::sync::OnceLock<OutlineBuffers>,
}

/// What a path draws banded material outlines with, at a target's size: the mask of the shapes
/// they go round ([`HDR_FORMAT`], as many samples as the target), and where the nearest of its
/// pixels is along each row ([`OutlineBuffers::NEAREST_FORMAT`], one sample).
pub struct OutlineBuffers {
    pub mask: wgpu::TextureView,
    pub nearest: wgpu::TextureView,
}

impl OutlineBuffers {
    pub const NEAREST_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
}

impl RenderTarget {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        Self::with_samples(device, width, height, DEFAULT_SAMPLES)
    }

    /// `kept` when it is `size` at `samples` per pixel, else a new target that is; and whether it
    /// was made anew. A picture drawn before the frame (a mirror's, a Camera Picture's) keeps its
    /// target from frame to frame this way.
    pub(crate) fn reused(kept: Option<Self>, device: &wgpu::Device, size: (u32, u32), samples: u32) -> (Self, bool) {
        match kept {
            Some(target) if target.size() == size && target.samples() == device_samples(device, samples) => (target, false),
            _ => (Self::with_samples(device, size.0, size.1, samples), true),
        }
    }

    /// A target drawn with `samples` per pixel (multisampling): 1 for none. A count not in
    /// [`SAMPLE_COUNTS`] becomes the next one below it, and on OpenGL 1; the device must have it
    /// ([`supported_samples`]).
    pub fn with_samples(device: &wgpu::Device, width: u32, height: u32, samples: u32) -> Self {
        let samples = device_samples(device, samples);
        let (width, height) = (width.max(1), height.max(1));
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture(
            "bayleaf color",
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let msaa = (samples > 1).then(|| texture("bayleaf msaa", HDR_FORMAT, samples, wgpu::TextureUsages::RENDER_ATTACHMENT));
        let hdr = texture(
            "bayleaf scene colour",
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let depth = texture("bayleaf depth", DEPTH_FORMAT, samples, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let bloom_views = (0..crate::post::BLOOM_LEVELS)
            .map(|level| {
                let size = wgpu::Extent3d { width: (width >> (level + 1)).max(1), height: (height >> (level + 1)).max(1), depth_or_array_layers: 1 };
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("bayleaf bloom"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: HDR_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            })
            .collect();
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_view = msaa.map(|m| m.create_view(&wgpu::TextureViewDescriptor::default()));
        let hdr_view = hdr.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let mask = texture("bayleaf selection mask", MASK_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let mask_view = mask.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            width,
            height,
            color,
            color_view,
            msaa_view,
            samples,
            hdr,
            hdr_view,
            depth_view,
            mask_view,
            bloom_views,
            surfaces: std::sync::OnceLock::new(),
            outline_buffers: std::sync::OnceLock::new(),
        }
    }

    /// The scene's colour (resolved, one sample a pixel), which passes after the scene pass draw
    /// over before post-processing.
    pub fn scene_color(&self) -> &wgpu::TextureView {
        &self.hdr_view
    }

    /// The scene's depth, as many samples a pixel as [`Self::samples`].
    pub fn scene_depth(&self) -> &wgpu::TextureView {
        &self.depth_view
    }

    /// What banded material outlines draw with, made the first time they are asked for.
    pub fn outline_buffers(&self, device: &wgpu::Device) -> &OutlineBuffers {
        self.outline_buffers.get_or_init(|| {
            let size = wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 };
            let view = |label, format, samples| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size,
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            };
            OutlineBuffers {
                mask: view("bayleaf outline mask", HDR_FORMAT, self.samples),
                nearest: view("bayleaf outline nearest", OutlineBuffers::NEAREST_FORMAT, 1),
            }
        })
    }

    pub(crate) fn hdr_view(&self) -> &wgpu::TextureView {
        &self.hdr_view
    }

    /// What screen reflections read and write, made the first time they are asked for.
    pub(crate) fn surfaces(&self, device: &wgpu::Device) -> &crate::post::SurfaceBuffers {
        self.surfaces.get_or_init(|| crate::post::SurfaceBuffers::new(device, self.width, self.height))
    }

    pub(crate) fn hdr_texture(&self) -> &wgpu::Texture {
        &self.hdr
    }

    pub(crate) fn depth_view(&self) -> &wgpu::TextureView {
        &self.depth_view
    }

    pub(crate) fn bloom_views(&self) -> &[wgpu::TextureView] {
        &self.bloom_views
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Samples per pixel: 1 without multisampling.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// The resolved colour texture, for display or copying.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.color_view
    }

    /// A copy of what was last drawn, in a texture of its own: a picture kept without the target's
    /// multisampled and depth buffers, which the next drawing can reuse.
    pub fn snapshot(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let size = wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 };
        let copy = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf snapshot"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf snapshot") });
        encoder.copy_texture_to_texture(self.color.as_image_copy(), copy.as_image_copy(), size);
        queue.submit([encoder.finish()]);
        copy.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Draws [`Frame`]s into [`RenderTarget`]s: the base every drawing path draws on (the frame's
/// values, instances, meshes, images, the editor's grid, post-processing and the selection
/// outline), and the paths themselves, the 3D one and the 2D one.
pub struct Renderer {
    /// What makes the drawing paths, to make them again for another sample count.
    makers: Vec<PathMaker>,
    /// Samples per pixel the pipelines draw with; a target of another count makes them again.
    samples: u32,
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    globals_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    /// The scene's light group (group 1), and the one bound when no path makes its own.
    light_layout: wgpu::BindGroupLayout,
    light_group: wgpu::BindGroup,
    post: crate::post::Post,
    grid: wgpu::RenderPipeline,
    /// The wireframe drawing modes' lines.
    wires: crate::wire::Wires,
    meshes: Meshes,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    texture_layout: wgpu::BindGroupLayout,
    /// Selection outline: the selected shapes into the mask, then the band around it.
    mask_pipeline: wgpu::RenderPipeline,
    outline_pipeline: wgpu::RenderPipeline,
    outline_layout: wgpu::BindGroupLayout,
    texture_sampler: wgpu::Sampler,
    /// For images whose pixels stay sharp shown larger (pixel art): the nearest pixel, not a blend.
    sharp_sampler: wgpu::Sampler,
    /// The fixed samplers material Image nodes read through by their Wrap and Filter, but the
    /// first (Repeat and Linear, which is `texture_sampler` or `sharp_sampler`): bound in every
    /// image group, so a material's choice needs no group of its own.
    image_samplers: Vec<wgpu::Sampler>,
    /// Uploaded images by id; 0 is a white pixel.
    textures: HashMap<u64, GpuImage>,
    /// Texture bind groups by the images in their slots, which slots read plain numbers, and the
    /// material values they bind.
    texture_groups: HashMap<TextureKey, wgpu::BindGroup>,
    /// The values bound where an item's material has none.
    no_values: wgpu::Buffer,
    /// Material values on the GPU, by [`crate::material::values_key`].
    value_buffers: HashMap<u64, wgpu::Buffer>,
    /// Large images whose GPU copies hold only the sizes the frames need (see
    /// [`crate::image_stream`]), by image id.
    streamed: HashMap<u64, crate::image_stream::Streamed>,
    /// Still shapes' merged meshes (see [`crate::merge`]).
    merger: crate::merge::Merger,
    /// Which meshes hide what is behind them (see [`crate::occlusion`]), and what the last frame
    /// hid and how long finding it took.
    occlusion: crate::occlusion::Occlusion,
    hidden: u32,
    hiding_ms: f32,
    /// Blended particle systems the last frame could not sort.
    unsorted: u32,
    /// Reflection Volumes the last frame drew again.
    captured: u32,
    /// Where Scene Reflections were last drawn, and the scene's version they show.
    scene_place: Option<crate::reflections::ScenePlace>,
    /// Scene Reflections as a volume of the frame being drawn, when it has them.
    scene_volume: Option<crate::extract::ReflectionVolumeItem>,
    /// Whether the last frame drew them again.
    scene_captured: bool,
    /// The scene's version the frames show, and since when.
    scene_seen: Option<(u64, bayleaf_core::time::Instant)>,
    /// Whether the last frame waited for the scene to keep still before drawing them again.
    scene_waiting: bool,
    /// Where each object of Object Reflections had its pictures last drawn, and the scene's version
    /// they show; those of the frame being drawn as volumes, in the same order.
    object_places: Vec<crate::reflections::ObjectPlace>,
    object_volumes: Vec<crate::extract::ReflectionVolumeItem>,
    /// Objects whose pictures are kept, most lately shown first, with the render that last showed
    /// them: those of the last few frames, so views drawn by turns (the editor's camera preview
    /// after its Scene view) do not draw each other's out.
    object_kept: Vec<(crate::reflections::ObjectPlace, u64)>,
    /// Frames rendered.
    renders: u64,
    /// Objects whose pictures the last frame drew again.
    objects_captured: u32,
    /// The sizes the frame being drawn needs of its large images, so that the faces of a volume
    /// drawn before it, which upload them first, upload them at those sizes.
    seen_needs: HashMap<u64, usize>,
    /// Every skinned item's matrices this frame, four texels a matrix, [`JOINTS_PER_ROW`] to a row;
    /// the vertex shader reads it (group 0, binding 1). Its rows, grown as needed.
    joints: wgpu::Texture,
    joint_rows: u32,
    /// The lights past the first [`MAX_LIGHTS`] and their clusters (group 0, bindings 2 and 3).
    cluster_textures: ClusterTextures,
    /// The frame's image of the surroundings and its smaller copies (group 0, bindings 4 and 5).
    sky_texture: SkyTexture,
    /// The frame's baked light, red, green and blue (group 0, bindings 6 to 9).
    baked_textures: BakedTextures,
    /// The Reflection Volumes' maps (group 0, bindings 11 and 12) and what draws them.
    probes: crate::reflections::Probes,
    /// The Flat Mirrors' pictures (group 0, binding 13) and what draws them.
    mirrors: crate::mirrors::Mirrors,
    /// Flat Mirrors the last frame drew again.
    mirrored: u32,
    /// The Camera Pictures' textures (see [`crate::pictures`]).
    pictures: crate::pictures::Pictures,
    /// Camera Pictures the last frame drew again.
    pictured: u32,
    /// Moves skinned models' vertices on the CPU and uploads them per item, instead of on the GPU:
    /// for devices without the vertex inputs GPU skinning needs, and for tests.
    cpu_skinning: bool,
    /// A version for each frame's CPU-posed models.
    posed_version: u64,
    /// Draw calls and triangles of the last frame's scene.
    drawn: Drawn,
    /// The GPU's time for each frame: made at the first frame (it needs the queue), `None` inside
    /// when the device cannot write timestamps.
    timer: Option<Option<crate::timing::GpuTimer>>,
    /// The drawing paths, in the order they draw within a stage.
    paths: Vec<Box<dyn DrawPath>>,
}

impl Renderer {
    /// A renderer drawing with the paths `paths` make.
    pub fn new(device: &wgpu::Device, paths: &[PathMaker]) -> Self {
        Self::with_samples(device, DEFAULT_SAMPLES, paths)
    }

    /// A renderer for targets of `samples` per pixel. [`Self::render`] makes it again for a target
    /// of another count.
    pub fn with_samples(device: &wgpu::Device, samples: u32, paths: &[PathMaker]) -> Self {
        let samples = device_samples(device, samples);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf globals layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                // The Reflection Volumes' maps and their sampler.
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 12,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // The Flat Mirrors' pictures, read with the Reflection Volumes' sampler.
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let joints = joint_texture(device, 1);
        let cluster_textures = ClusterTextures::new(device);
        let sky_texture = SkyTexture::new(device, None, None);
        let baked_textures = BakedTextures::new(device, None, &[]);
        // A black stand-in until a frame has Reflection Volumes.
        let probes = crate::reflections::Probes::new(device, 1, 2);
        // And until a frame has Flat Mirrors.
        let mirrors = crate::mirrors::Mirrors::new(device, (1, 1));
        let parts = GroupParts { joints: &joints, clusters: &cluster_textures, sky: &sky_texture, baked: &baked_textures, probes: &probes, mirrors: &mirrors };
        let globals_group = globals_group(device, &globals_layout, &globals, &parts);
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf shadow layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: if shadow_compare_in_shader(device) {
                            wgpu::TextureSampleType::Float { filterable: false }
                        } else {
                            wgpu::TextureSampleType::Depth
                        },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(if shadow_compare_in_shader(device) {
                        wgpu::SamplerBindingType::NonFiltering
                    } else {
                        wgpu::SamplerBindingType::Comparison
                    }),
                    count: None,
                },
            ],
        });
        let (light_group, _) = shadow_map(device, &light_layout, &shadow_sampler(device), 1, 1);
        let sampler_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let mut texture_entries = vec![
            texture_entry(0),
            texture_entry(1),
            texture_entry(2),
            texture_entry(3),
            texture_entry(5),
            sampler_entry(4),
            // A material graph's numbers and colours (`material_values`).
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
        ];
        // The fixed samplers material Image nodes choose by their Wrap and Filter.
        texture_entries.extend((1..crate::material::IMAGE_SAMPLERS as u32).map(|m| sampler_entry(crate::material::SAMPLER_BINDING + m - 1)));
        let texture_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("bayleaf texture layout"), entries: &texture_entries });
        let no_values = values_buffer(device, &[]);
        let texture_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf texture sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let sharp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf sharp texture sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let image_samplers = (1..crate::material::IMAGE_SAMPLERS).map(|mode| image_sampler(device, mode)).collect();
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&light_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let grid_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf grid shader"),
            source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/grid.wgsl")).into()),
        });
        let grid = grid_pipeline(device, &layout, &grid_shader, samples);
        let wires = crate::wire::Wires::new(device, &layout, samples);
        let (mask_pipeline, outline_pipeline, outline_layout) = outline_pipelines(device, &globals_layout);
        let post = crate::post::Post::new(device, &globals_layout, with_common(include_str!("shaders/post.wgsl")), samples);
        let layouts = Layouts { scene: &layout, globals: &globals_layout, light: &light_layout, samples };
        let makers = paths.to_vec();
        // Text in the world draws with every renderer, after the paths it is given.
        let paths: Vec<Box<dyn DrawPath>> =
            makers.iter().map(|make| make(device, &layouts)).chain(std::iter::once(crate::text::path(device, &layouts))).collect();

        let shapes = Shape::ALL
            .iter()
            .map(|&shape| {
                let data = mesh::build(shape);
                let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bayleaf vertices"),
                    contents: bytemuck::cast_slice(&data.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bayleaf indices"),
                    contents: bytemuck::cast_slice(&data.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                let weld = mesh::welded(&data.vertices);
                let outline_normals = outline_buffer(device, &data.vertices, &weld);
                (shape, GpuMesh { vertices, indices, outline_normals, weld, index_count: data.indices.len() as u32, version: 0 })
            })
            .collect();

        let instance_capacity = 256;
        let instances = instance_buffer(device, instance_capacity);
        Self {
            globals,
            globals_group,
            globals_layout,
            layout,
            light_layout,
            light_group,
            post,
            grid,
            wires,
            meshes: Meshes { shapes, models: HashMap::new() },
            instances,
            instance_capacity,
            mask_pipeline,
            outline_pipeline,
            outline_layout,
            texture_layout,
            texture_sampler,
            sharp_sampler,
            image_samplers,
            textures: HashMap::new(),
            texture_groups: HashMap::new(),
            no_values,
            value_buffers: HashMap::new(),
            streamed: HashMap::new(),
            merger: crate::merge::Merger::new(),
            occlusion: crate::occlusion::Occlusion::new(),
            hidden: 0,
            hiding_ms: 0.0,
            unsorted: 0,
            captured: 0,
            scene_place: None,
            scene_volume: None,
            scene_captured: false,
            scene_seen: None,
            scene_waiting: false,
            object_places: Vec::new(),
            object_volumes: Vec::new(),
            object_kept: Vec::new(),
            renders: 0,
            objects_captured: 0,
            seen_needs: HashMap::new(),
            joints,
            joint_rows: 1,
            cluster_textures,
            sky_texture,
            baked_textures,
            probes,
            mirrors,
            mirrored: 0,
            pictures: crate::pictures::Pictures::default(),
            pictured: 0,
            // Sixteen vertex inputs: the vertex's five (with its joints and weights) and the item's eleven.
            cpu_skinning: device.limits().max_vertex_attributes < 16,
            posed_version: 0,
            drawn: (0, 0),
            timer: None,
            samples,
            paths,
            makers,
        }
    }

    /// Makes the per-frame group again, after one of its textures was made again.
    fn regroup(&mut self, device: &wgpu::Device) {
        let parts = GroupParts {
            joints: &self.joints,
            clusters: &self.cluster_textures,
            sky: &self.sky_texture,
            baked: &self.baked_textures,
            probes: &self.probes,
            mirrors: &self.mirrors,
        };
        self.globals_group = globals_group(device, &self.globals_layout, &self.globals, &parts);
    }

    /// Why the GPU refused the last material shader it was given, if it refused one.
    pub fn material_error(&self) -> Option<&str> {
        self.paths.iter().find_map(|p| p.material_error())
    }

    /// Whether the GPU refused `material`'s shader, so its objects show the built-in surface.
    pub fn refused(&self, material: &CompiledMaterial) -> bool {
        self.paths.iter().any(|p| p.refused(material))
    }

    /// Records and submits the commands that draw `frame` into `target`.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, frame: &Frame) {
        self.render_after_pictures(device, queue, target, frame, || {});
    }

    /// As [`Self::render`], and runs `drawn` between drawing the frame's Camera Pictures, when any
    /// was due, and drawing the frame: for textures the frame shows that themselves show a picture
    /// (an interface standing in the world), so both show the picture as it is now.
    pub fn render_after_pictures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, frame: &Frame, drawn: impl FnOnce()) {
        // Pipelines are made for one sample count: a target of another (multisampling turned on or
        // off) needs them made again, and the images and models are uploaded again with them.
        if target.samples() != self.samples {
            let cpu_skinning = self.cpu_skinning;
            *self = Self::with_samples(device, target.samples(), &self.makers.clone());
            self.cpu_skinning |= cpu_skinning;
        }
        let posed;
        let frame = if self.cpu_skinning {
            posed = self.pose_on_cpu(frame);
            &posed
        } else {
            frame
        };
        self.captured = 0;
        self.scene_captured = false;
        self.scene_waiting = false;
        self.objects_captured = 0;
        let mut volumes = frame.reflection_volumes.clone();
        let still = self.scene_still(frame);
        self.scene_volume = self.scene_volume_of(frame, still);
        volumes.extend(self.scene_volume.clone());
        self.object_volumes = self.object_volumes_of(frame, still);
        volumes.extend(self.object_volumes.iter().cloned());
        if !volumes.is_empty() {
            self.seen_needs = crate::image_stream::levels_needed(&frame.items, &frame.camera, target.size().1, &self.streamed);
            self.capture_reflections(device, queue, frame, &volumes);
        }
        self.draw_pictures(device, queue, frame);
        if self.pictured > 0 {
            drawn();
        }
        self.draw_mirrors(device, queue, target, frame);
        self.draw_frame(device, queue, target, frame, Pass::Shown);
    }

    /// Draws the scene again for each of `frame`'s Camera Pictures that is due, from its camera, into
    /// its texture, which what shows the picture reads in place of its file's stand-in. Pictures no
    /// longer in the frame give their textures up, and show the stand-in again.
    fn draw_pictures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        self.pictured = 0;
        let now = self.pictures.next_frame();
        let wanted: std::collections::HashSet<u64> = frame.pictures.iter().map(|p| p.image).collect();
        for gone in self.pictures.keep_only(&wanted) {
            self.textures.remove(&gone);
            self.texture_groups.retain(|key, _| !key.0.contains(&gone));
        }
        // The bare wireframe draws no images.
        if !frame.mode.fills() {
            return;
        }
        for picture in frame.pictures.iter().take(crate::pictures::MAX_CAMERA_PICTURES) {
            let mut kept = self.take_picture(device, picture);
            if picture.due(kept.drawn_at.map(|at| now.saturating_sub(at)), kept.asked) {
                let seen = crate::pictures::picture_frame(frame, picture);
                self.draw_frame(device, queue, &kept.target, &seen, Pass::Picture);
                kept.drawn_at = Some(now);
                kept.asked = picture.asked;
                self.pictured += 1;
            }
            self.pictures.put(picture.image, kept);
        }
    }

    /// Takes out `picture`'s texture to draw into (give it back to `pictures`), made anew when there
    /// is none of its size; what shows the picture then reads the new one.
    fn take_picture(&mut self, device: &wgpu::Device, picture: &crate::pictures::PictureItem) -> crate::pictures::Kept {
        let (kept, made) = self.pictures.take(device, picture.image, picture.size, self.samples);
        if made {
            let view = kept.target.view().clone();
            self.textures.insert(picture.image, GpuImage { texture: kept.target.texture().clone(), color_copy: None, color: view.clone(), raw: view });
            self.texture_groups.retain(|key, _| !key.0.contains(&picture.image));
        }
        kept
    }

    /// Makes the textures of `pictures` (a frame's) that are not there yet, for showing them with
    /// [`Self::picture`] before the frame that first draws them.
    pub fn make_pictures(&mut self, device: &wgpu::Device, pictures: &[crate::pictures::PictureItem]) {
        for picture in pictures.iter().take(crate::pictures::MAX_CAMERA_PICTURES) {
            let kept = self.take_picture(device, picture);
            self.pictures.put(picture.image, kept);
        }
    }

    /// The texture Camera Picture `image` (the id its file reads as) was last drawn into, if this
    /// renderer drew it: for showing it elsewhere (a game interface) or reading it back.
    pub fn picture(&self, image: u64) -> Option<&RenderTarget> {
        self.pictures.target(image)
    }

    /// Draws the scene again for each of `frame`'s Flat Mirrors, from the camera mirrored in its
    /// plane, at its share of `target`'s size, into its layer of the mirrors' pictures.
    fn draw_mirrors(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, frame: &Frame) {
        self.mirrors.clear();
        self.mirrored = 0;
        if frame.mirrors.is_empty() || !frame.mode.fills() {
            return;
        }
        let (width, height) = target.size();
        let sizes: Vec<(u32, u32)> = frame.mirrors.iter().map(|m| crate::mirrors::picture_size(width, height, m.resolution_scale)).collect();
        let most = sizes.iter().fold((1, 1), |most, size| (most.0.max(size.0), most.1.max(size.1)));
        if self.mirrors.fit(device, most) {
            self.regroup(device);
        }
        for (slot, (mirror, size)) in frame.mirrors.iter().zip(sizes).enumerate().take(MAX_FLAT_MIRRORS) {
            let Some(seen) = crate::mirrors::mirror_frame(frame, mirror) else { continue };
            let Some(plane) = seen.clip_plane else { continue };
            let picture = self.mirrors.take_target(device, slot, size, self.samples);
            self.draw_frame(device, queue, &picture, &seen, Pass::Face);
            self.mirrors.store(device, queue, &picture, slot, seen.camera.view_proj(), plane);
            self.mirrors.put_target(slot, picture);
            self.mirrored += 1;
        }
    }

    /// The frame's Flat Mirrors whose pictures are drawn, in its order.
    fn mirror_globals(&self, frame: &Frame, globals: &mut Globals) {
        let count = frame.mirrors.len().min(MAX_FLAT_MIRRORS);
        for (slot, mirror) in frame.mirrors.iter().enumerate().take(count) {
            let Some((camera, plane, share)) = self.mirrors.drawn(slot) else { continue };
            globals.mirror_view[slot] = camera.to_cols_array_2d();
            globals.mirror_plane[slot] = plane.to_array();
            globals.mirror_look[slot] = [share[0], share[1], mirror.intensity, mirror.distortion];
        }
        globals.mirrors = [count as f32, self.mirrors.top_level(), 0.0, 0.0];
    }

    /// Scene Reflections for `frame`, behind its Reflection Volumes: placed where they were last
    /// drawn while the scene is unchanged or has not yet kept still for
    /// [`crate::SCENE_REFLECTION_SETTLE`] since it changed (so dragging an object does not draw them
    /// every frame), else around the frame's shapes now; the first time at once. None when they are
    /// off, the frame is not drawn lit (the other views show no effects), or every volume's place
    /// is taken.
    fn scene_volume_of(&mut self, frame: &Frame, still: bool) -> Option<crate::extract::ReflectionVolumeItem> {
        if !frame.scene_reflections || !frame.mode.shows_effects() || frame.reflection_volumes.len() >= MAX_REFLECTION_VOLUMES {
            return None;
        }
        match self.scene_place {
            Some(place) if place.version != frame.scene_version && !still => self.scene_waiting = true,
            Some(place) if place.version == frame.scene_version => {}
            _ => self.scene_place = crate::reflections::ScenePlace::around(frame),
        }
        self.scene_place.map(|place| place.volume(frame.camera.origin, frame.scene_reflection_size))
    }

    /// Whether `frame`'s scene has kept still for [`crate::SCENE_REFLECTION_SETTLE`] since its last
    /// change.
    fn scene_still(&mut self, frame: &Frame) -> bool {
        let now = bayleaf_core::time::Instant::now();
        if self.scene_seen.is_none_or(|(version, _)| version != frame.scene_version) {
            self.scene_seen = Some((frame.scene_version, now));
        }
        self.scene_seen.is_some_and(|(_, since)| now.duration_since(since) >= crate::SCENE_REFLECTION_SETTLE)
    }

    /// Object Reflections for `frame`: the shiny objects it shows best, keeping those of the last
    /// few frames unless others show clearly larger ([`crate::reflections::choose_objects_held`]),
    /// each placed where its pictures were last drawn while the scene is unchanged or has not kept
    /// still since it changed (as Scene Reflections), else at its middle now; an object new to them
    /// at once.
    fn object_volumes_of(&mut self, frame: &Frame, still: bool) -> Vec<crate::extract::ReflectionVolumeItem> {
        self.renders += 1;
        let now = self.renders;
        if !frame.object_reflections {
            self.object_kept.clear();
        }
        self.object_kept.retain(|(_, shown)| now - shown <= crate::reflections::OBJECT_KEEP_FRAMES);
        let held = self.reflecting_objects();
        let (picks, _) = crate::reflections::choose_objects_held(frame, crate::reflections::MAX_OBJECT_REFLECTIONS, &held);
        let mut places = Vec::with_capacity(picks.len());
        for pick in &picks {
            let place = match self.object_kept.iter().map(|(p, _)| p).find(|p| p.object == pick.object) {
                Some(place) if place.version == frame.scene_version => *place,
                Some(place) if !still => {
                    self.scene_waiting = true;
                    *place
                }
                _ => crate::reflections::ObjectPlace::of(pick, frame),
            };
            places.push(place);
        }
        let others = std::mem::take(&mut self.object_kept).into_iter().filter(|(p, _)| !places.iter().any(|q| q.object == p.object));
        self.object_kept = places.iter().map(|p| (*p, now)).chain(others).collect();
        self.object_places = places;
        self.object_places.iter().map(|p| p.volume(frame.camera.origin, frame.object_reflection_size)).collect()
    }

    /// Draws the scene around each of `volumes` (`frame`'s Reflection Volumes, then Scene
    /// Reflections, then Object Reflections) that needs it into its faces, and makes its layer of
    /// the reflection maps from them.
    fn capture_reflections(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame, volumes: &[crate::extract::ReflectionVolumeItem]) {
        // Pictures kept for objects this frame does not show keep their layers while others are free.
        let keep: Vec<bayleaf_core::StableId> =
            self.object_kept.iter().map(|(p, _)| p.object).filter(|o| !self.object_places.iter().any(|p| p.object == *o)).collect();
        if self.probes.fit(device, volumes, keep.len()) {
            self.regroup(device);
        }
        let placed = self.probes.place(volumes, &keep);
        let objects_from = volumes.len() - self.object_volumes.len();
        for (index, (volume, (layer, stale))) in volumes.iter().zip(placed).enumerate() {
            if !stale {
                continue;
            }
            let object = index >= objects_from;
            if object {
                self.objects_captured += 1;
            } else if volume.object == crate::reflections::SCENE_ID {
                self.scene_captured = true;
            } else {
                self.captured += 1;
            }
            let capture = self.probes.take_capture(device, volume.resolution, self.samples);
            let mut seen = crate::reflections::capture_frame(frame, volume);
            for face in 0..6 {
                seen.camera = crate::reflections::face_camera(frame, volume, face);
                self.draw_frame(device, queue, &capture.target, &seen, Pass::Face);
                if object {
                    self.probes.store_face_distances(device, queue, &capture, face);
                } else {
                    crate::reflections::Probes::store_face(device, queue, &capture, face);
                }
            }
            self.probes.finish(device, queue, &capture, layer, volume, object);
            self.probes.put_capture(capture);
        }
    }

    /// Draws `frame` into `target`: the scene, then (for the shown picture and a Camera Picture, not
    /// a Reflection Volume's face or a mirror's picture) post-processing, and for the shown picture
    /// the selection outline, and its statistics are kept.
    fn draw_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, frame: &Frame, pass: Pass) {
        let shown = pass == Pass::Shown;
        // What the solid shapes cover, from each shape on its own (merged shapes are no longer
        // convex), then which of the drawn ones it hides.
        let started = bayleaf_core::time::Instant::now();
        let cover = frame.hide_covered.then(|| self.occlusion.cover(frame));
        let mut hiding = started.elapsed();
        // Objects that reflect pictures of their own keep their own shapes, which say so.
        let slots = self.object_slots(frame);
        // A volume's faces draw the shapes as they are: merging them would undo the shown frame's.
        let merged;
        let frame = match if shown { self.merger.merge_apart(frame, |object| slots.contains_key(&object)) } else { None } {
            Some(made) => {
                merged = made;
                &merged
            }
            None => frame,
        };
        let started = bayleaf_core::time::Instant::now();
        let hidden: Vec<bool> = cover.map(|cover| frame.items.iter().map(|item| cover.hides(item)).collect()).unwrap_or_default();
        hiding += started.elapsed();
        if shown {
            self.hidden = hidden.iter().filter(|h| **h).count() as u32;
            self.hiding_ms = hiding.as_secs_f32() * 1000.0;
            self.unsorted = frame.particle_systems.iter().filter(|s| s.unsorted()).count() as u32;
        }
        let layouts = Layouts { scene: &self.layout, globals: &self.globals_layout, light: &self.light_layout, samples: self.samples };
        for path in &mut self.paths {
            path.prepare(device, queue, &layouts, frame);
            path.hide(&hidden);
        }
        let mut globals = globals_for(frame);
        for path in &self.paths {
            path.globals(frame, &mut globals);
        }
        let clusters = self.cluster_textures.update(queue, &frame.lights, &frame.camera);
        globals.clusters = clusters.params;
        globals.depth_row = clusters.depth_row;
        self.surroundings_globals(device, queue, frame, &mut globals);
        self.reflection_globals(frame, &mut globals);
        self.mirror_globals(frame, &mut globals);
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        self.upload_assets(device, queue, frame, target.size().1, shown);
        self.wires.prepare(device, frame);

        // Each path's items of each stage, in the order they draw; their instances follow it. Past
        // what one instance buffer can hold the rest are left out, rather than the device failing.
        let most = usize::try_from(device.limits().max_buffer_size / std::mem::size_of::<InstanceRaw>() as u64).unwrap_or(usize::MAX);
        let mut placed: Vec<Vec<Placed<'_>>> = self.paths.iter().map(|_| Vec::new()).collect();
        let mut ordered: Vec<&DrawItem> = Vec::new();
        for stage in Stage::ALL {
            for (path, placed) in self.paths.iter().zip(&mut placed) {
                let mut items = path.items(stage, frame);
                items.truncate(most.saturating_sub(ordered.len()));
                if items.is_empty() {
                    continue;
                }
                let first = ordered.len() as u32;
                ordered.extend(items.iter().copied());
                placed.push(Placed { stage, items, first });
            }
        }
        let skins = self.write_joints(device, queue, &ordered);
        let raw: Vec<InstanceRaw> = ordered
            .iter()
            .zip(&skins)
            .map(|(i, skin)| {
                InstanceRaw::new(i, frame.selected == Some(i.object) || frame.highlighted.contains(&i.object), *skin, slots.get(&i.object).copied())
            })
            .collect();
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two().min(most);
            self.instances = instance_buffer(device, self.instance_capacity);
        }
        if !raw.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&raw));
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf frame") });
        if shown {
            let timer = self.timer.get_or_insert_with(|| crate::timing::GpuTimer::new(device, queue));
            if let Some(timer) = timer {
                timer.begin(device, &mut encoder);
            }
        }
        let mut drawn: Drawn = (0, 0);
        // Screen reflections and ambient occlusion need the shapes' surfaces drawn again, into
        // buffers of their own.
        let processed = pass != Pass::Face;
        let reflecting = processed && frame.post.reflections > 0.0 && frame.mode.fills();
        let occluding = processed && frame.post.occlusion > 0.0 && frame.mode.fills();
        let surfaced = reflecting || occluding;
        {
            let shared = Shared { frame, globals: &self.globals_group, instances: &self.instances, meshes: &self.meshes, images: &self.texture_groups };
            for (path, placed) in self.paths.iter().zip(&placed) {
                path.before_scene(queue, &mut encoder, &shared, placed);
            }
            let c = if frame.background { frame.clear_color } else { bayleaf_core::math::Vec4::ZERO };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.msaa_view.as_ref().unwrap_or(&target.hdr_view),
                    depth_slice: None,
                    resolve_target: target.msaa_view.as_ref().map(|_| &target.hdr_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: f64::from(c.x), g: f64::from(c.y), b: f64::from(c.z), a: f64::from(c.w) }),
                        // The multisampled colour is resolved into the scene colour and then not needed;
                        // without multisampling the pass draws into the scene colour itself, which stays.
                        store: if target.msaa_view.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    // Kept for post-processing (depth fog, ambient occlusion).
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, self.paths.iter().find_map(|p| p.light_group()).unwrap_or(&self.light_group), &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            // Every pipeline takes the image group; start with white images.
            if let Some(group) = self.texture_groups.get(&([0; TEXTURE_SLOTS], 0, 0)) {
                pass.set_bind_group(2, group, &[]);
            }
            for stage in Stage::ALL {
                if stage == Stage::World && frame.show_grid {
                    pass.set_pipeline(&self.grid);
                    pass.draw(0..6, 0..1);
                }
                // The bare wireframe draws only the background behind its lines.
                if stage != Stage::Background && !frame.mode.fills() {
                    continue;
                }
                for (path, placed) in self.paths.iter().zip(&placed) {
                    let (items, first) = placed.iter().find(|p| p.stage == stage).map_or((&[][..], 0), |p| (&p.items[..], p.first));
                    path.draw(stage, &mut pass, &shared, items, first, &mut drawn);
                }
            }
            self.wires.draw(&mut pass, frame, &self.meshes, &ordered, &mut drawn);
            drop(pass);
            self.after_scene(device, &mut encoder, (&shared, &placed), target, &mut drawn);
            if surfaced {
                let surfaces = target.surfaces(device);
                let light = self.paths.iter().find_map(|p| p.light_group()).unwrap_or(&self.light_group);
                let white = self.texture_groups.get(&([0; TEXTURE_SLOTS], 0, 0));
                let mut pass = surface_pass(&mut encoder, surfaces, (&self.globals_group, light, white), &self.instances);
                for (path, placed) in self.paths.iter().zip(&placed) {
                    let (items, first) = placed.iter().find(|p| p.stage == Stage::Opaque).map_or((&[][..], 0), |p| (&p.items[..], p.first));
                    path.draw_surfaces(&mut pass, &shared, items, first);
                }
            }
        }
        let selected: Vec<(u32, &DrawItem)> = ordered
            .iter()
            .enumerate()
            .filter(|(_, i)| frame.selected == Some(i.object) || frame.highlighted.contains(&i.object))
            .map(|(index, i)| (index as u32, *i))
            .collect();
        if !processed {
            // A Reflection Volume's face keeps the scene's colour as drawn.
            queue.submit([encoder.finish()]);
            return;
        }
        if shown {
            self.drawn = drawn;
        }
        // The displayed picture, from the scene's colour (with screen reflections, when on).
        let scene = if reflecting {
            let surfaces = target.surfaces(device);
            self.post.reflect(device, queue, &mut encoder, (target, surfaces), &self.globals, &frame.post);
            &surfaces.out
        } else {
            target.hdr_view()
        };
        let kept = if occluding {
            let surfaces = target.surfaces(device);
            self.post.occlude(device, queue, &mut encoder, (target, surfaces), &self.globals_group, &frame.post);
            Some(&surfaces.kept)
        } else {
            None
        };
        self.post.run(device, queue, &mut encoder, (target, scene, kept), &self.globals_group, &frame.post);
        if !selected.is_empty() && shown {
            self.outline(device, &mut encoder, target, &selected);
        }
        let timer = self.timer.as_mut().and_then(Option::as_mut).filter(|_| shown);
        if let Some(timer) = timer {
            timer.end(&mut encoder);
        }
        queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut().and_then(Option::as_mut).filter(|_| shown) {
            timer.after_submit();
        }
    }

    /// The globals of the light from the surroundings: the sky image and the Baked Light Areas,
    /// whose textures are made anew when the frame's differ.
    fn surroundings_globals(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame, globals: &mut Globals) {
        if let Some(sky) = &frame.sky_image {
            if self.sky_texture.id != Some(sky.image.id) {
                self.sky_texture = SkyTexture::new(device, Some(queue), Some(&sky.image));
                self.regroup(device);
            }
            globals.sky_view = [1.0, sky.turn, sky.strength, self.sky_texture.top_level];
            for (out, c) in globals.sky_harmonics.iter_mut().zip(self.sky_texture.harmonics) {
                *out = c.map(|v| v * sky.strength * sky.ambient);
            }
        }
        if !frame.baked_lights.is_empty() {
            let areas: Vec<_> = frame.baked_lights.iter().map(|b| b.baked.clone()).collect();
            let same =
                self.baked_textures.source.len() == areas.len() && self.baked_textures.source.iter().zip(&areas).all(|(a, b)| std::sync::Arc::ptr_eq(a, b));
            if !same {
                self.baked_textures = BakedTextures::new(device, Some(queue), &areas);
                self.regroup(device);
            }
            for (i, baked) in frame.baked_lights.iter().take(MAX_BAKED_AREAS).enumerate() {
                globals.baked_box[i] = baked.to_box.to_cols_array_2d();
                let [x, y, z] = baked.baked.counts;
                globals.baked_view[i] = [self.baked_textures.first_layer[i] as f32, x as f32, y as f32, z as f32];
            }
            let [w, h, d] = self.baked_textures.size;
            globals.baked_images = [w as f32, h as f32, d as f32, frame.baked_lights.len().min(MAX_BAKED_AREAS) as f32];
            globals.baked_maps = self.baked_textures.map_shares;
        }
    }

    /// The frame's Reflection Volumes whose pictures are drawn, in its order (smallest first),
    /// then Scene Reflections when the frame has them.
    fn reflection_globals(&self, frame: &Frame, globals: &mut Globals) {
        let mut count = 0;
        let scene = self.scene_volume.as_ref().filter(|_| frame.scene_reflections);
        for volume in frame.reflection_volumes.iter().chain(scene) {
            let Some(layer) = self.probes.layer_of(volume.object) else { continue };
            if count >= MAX_REFLECTION_VOLUMES {
                break;
            }
            globals.reflection_box[count] = volume.to_box.to_cols_array_2d();
            globals.reflection_at[count] = volume.capture.extend(layer as f32).to_array();
            globals.reflection_size[count] = volume.extent.extend(volume.blend_distance).to_array();
            globals.reflection_look[count] = [volume.intensity, 0.0, 0.0, 0.0];
            count += 1;
        }
        globals.reflections = [count as f32, self.probes.top_level(), 0.0, 0.0];
        if frame.object_reflections {
            let mut count = 0;
            for volume in &self.object_volumes {
                let Some(layer) = self.probes.layer_of(volume.object) else { continue };
                globals.object_reflection_at[count] = volume.capture.extend(layer as f32).to_array();
                globals.object_reflection_reach[count] = [volume.extent.x * 0.5, 0.0, 0.0, 0.0];
                count += 1;
            }
            globals.object_reflections = [count as f32, 0.0, 0.0, 0.0];
        }
    }

    /// Each object that reflects pictures of its own in `frame`, with its place plus 1 among the
    /// frame's Object Reflections (as [`Self::reflection_globals`] puts them), which its shapes
    /// carry to the shader.
    fn object_slots(&self, frame: &Frame) -> HashMap<bayleaf_core::StableId, u8> {
        if !frame.object_reflections {
            return HashMap::new();
        }
        self.object_volumes.iter().filter(|v| self.probes.layer_of(v.object).is_some()).enumerate().map(|(i, v)| (v.object, i as u8 + 1)).collect()
    }

    /// The objects whose pictures of their own (Object Reflections) the last few frames showed,
    /// most lately first: the next frame keeps them unless its camera sees others clearly larger
    /// ([`crate::choose_objects_held`]).
    pub fn reflecting_objects(&self) -> Vec<bayleaf_core::StableId> {
        self.object_kept.iter().map(|(p, _)| p.object).collect()
    }

    /// What the last frame drew and what the renderer keeps on the GPU, for the profiler.
    pub fn stats(&self) -> RenderStats {
        let mesh_bytes = self
            .meshes
            .shapes
            .iter()
            .map(|(_, m)| m)
            .chain(self.meshes.models.values())
            .map(|m| m.vertices.size() + m.indices.size() + m.outline_normals.size())
            .sum();
        let image_bytes = self
            .textures
            .values()
            .flat_map(|image| std::iter::once(&image.texture).chain(&image.color_copy))
            .map(|texture| {
                // The first level's bytes (a quarter or an eighth of four a pixel when compressed),
                // and a third more for the smaller copies.
                let first = texture.format().theoretical_memory_footprint(texture.size());
                if texture.mip_level_count() > 1 { first * 4 / 3 } else { first }
            })
            .sum();
        let timer = self.timer.as_ref().and_then(Option::as_ref);
        RenderStats {
            draw_calls: self.drawn.0,
            triangles: self.drawn.1,
            mesh_bytes,
            image_bytes,
            gpu_ms: timer.and_then(crate::timing::GpuTimer::last),
            gpu_timed: timer.is_some_and(crate::timing::GpuTimer::works),
            hidden: self.hidden,
            hiding_ms: self.hiding_ms,
            unsorted: self.unsorted,
            captured: self.captured,
            scene_captured: self.scene_captured,
            scene_waiting: self.scene_waiting,
            objects_captured: self.objects_captured,
            object_reflections: self.object_volumes.len() as u32,
            mirrored: self.mirrored,
            pictured: self.pictured,
        }
    }

    /// Draws the texture `id` for items whose image has that id, instead of uploading their
    /// image: a picture drawn on the GPU each frame (an interface standing in the world). Image
    /// groups made with an earlier texture of that id are made again.
    pub fn set_texture(&mut self, id: u64, texture: wgpu::Texture, view: wgpu::TextureView) {
        self.textures.insert(id, GpuImage { texture, color_copy: None, color: view.clone(), raw: view });
        self.texture_groups.retain(|key, _| !key.0.contains(&id));
    }

    /// Puts the frame's images and models on the GPU the first time they are drawn (large images
    /// only at the sizes they are seen at, on a picture `height` pixels high), and makes the image
    /// groups its items need.
    /// A Reflection Volume's face (`shown` false) streams no image toward the sizes it sees them at
    /// (it uploads one the shown frame has not yet at the size that frame needs) and keeps the
    /// merged meshes the shown frame draws.
    fn upload_assets(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame, height: u32, shown: bool) {
        self.textures.entry(0).or_insert_with(|| upload_image(device, queue, &bayleaf_assets::Image::new(0, 1, 1, vec![255; 4])));
        // A normal straight out of the surface: (0.5, 0.5, 1) read as plain numbers.
        self.textures.entry(FLAT_NORMAL).or_insert_with(|| {
            upload_image(device, queue, &bayleaf_assets::Image { data: true, ..bayleaf_assets::Image::new(FLAT_NORMAL, 1, 1, vec![128, 128, 255, 255]) })
        });
        let needed = if shown { crate::image_stream::levels_needed(&frame.items, &frame.camera, height, &self.streamed) } else { self.seen_needs.clone() };
        if shown {
            self.stream_images(device, queue, &needed);
        }
        let mut keys = vec![([0u64; TEXTURE_SLOTS], 0u8, 0u64)];
        // The values each material in the frame binds, by their key.
        let mut values: HashMap<u64, &[[f32; 4]]> = HashMap::new();
        // Merged meshes no item draws any more (their shapes moved, or see-through ones were joined
        // in another order) are let go, and so are light-mapped copies no item draws.
        let made = |id: u64| crate::merge::is_merged(id) || crate::light_map::is_light_mapped(id);
        let merged: std::collections::HashSet<u64> = frame.items.iter().filter_map(|i| i.mesh.as_ref().map(|m| m.id)).filter(|id| made(*id)).collect();
        if shown {
            self.meshes.models.retain(|id, _| !made(*id) || merged.contains(id));
        }
        for item in &frame.items {
            for image in item.textures.iter().flatten() {
                if self.textures.contains_key(&image.id) {
                    continue;
                }
                let gpu = if crate::image_stream::streams(image) {
                    // From the size it is seen at, or a small one; finer ones come as it nears.
                    let levels = image_levels(device, image);
                    let mut streamed = crate::image_stream::Streamed { levels, resident: 0, idle: 0 };
                    let first = streamed.first_level();
                    streamed.resident = streamed.levels.start_near(needed.get(&image.id).map_or(first, |l| (*l).min(first)));
                    let gpu = upload_levels(device, queue, &streamed.levels, streamed.resident);
                    self.streamed.insert(image.id, streamed);
                    gpu
                } else {
                    upload_image(device, queue, image)
                };
                self.textures.insert(image.id, gpu);
            }
            if let Some(mesh) = &item.mesh {
                match self.meshes.models.get_mut(&mesh.id) {
                    Some(gpu) if gpu.version == mesh.version => {}
                    // A posed model: the same vertices moved, written over the old ones. One with
                    // other triangles (a terrain chunk made again) is uploaded anew below.
                    Some(gpu)
                        if gpu.index_count as usize == mesh.indices.len()
                            && gpu.vertices.size() == (mesh.positions.len() * std::mem::size_of::<Vertex>()) as u64 =>
                    {
                        let made = model_vertices(mesh);
                        queue.write_buffer(&gpu.vertices, 0, bytemuck::cast_slice(&made));
                        if gpu.weld.len() == made.len() {
                            queue.write_buffer(&gpu.outline_normals, 0, bytemuck::cast_slice(&mesh::outline_normals(&made, &gpu.weld)));
                        }
                        gpu.version = mesh.version;
                    }
                    _ => {
                        self.meshes.models.insert(mesh.id, upload_model(device, mesh));
                    }
                }
            }
            if let Some(material) = item.material.as_ref().filter(|m| m.values_key != 0) {
                values.entry(material.values_key).or_insert(&material.values);
            }
            keys.push(texture_key(item));
        }
        // Values no item binds any more (a value dragged through many numbers) are let go, with
        // their groups.
        self.value_buffers.retain(|key, _| values.contains_key(key));
        self.texture_groups.retain(|key, _| key.2 == 0 || values.contains_key(&key.2));
        for (key, numbers) in &values {
            self.value_buffers.entry(*key).or_insert_with(|| values_buffer(device, numbers));
        }
        for key in keys {
            if self.texture_groups.contains_key(&key) {
                continue;
            }
            let Some(numbers) = (if key.2 == 0 { Some(&self.no_values) } else { self.value_buffers.get(&key.2) }) else { continue };
            let view = |slot: usize| {
                let image = self.textures.get(&key.0[slot]).or_else(|| self.textures.get(&0))?;
                Some(if key.1 & (1 << slot) == 0 { &image.color } else { &image.raw })
            };
            let (Some(v0), Some(v1), Some(v2), Some(v3), Some(v4)) = (view(0), view(1), view(2), view(3), view(4)) else { continue };
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v0) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(v1) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(v2) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(v3) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(v4) },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(if key.1 & SHARP != 0 { &self.sharp_sampler } else { &self.texture_sampler }),
                },
                wgpu::BindGroupEntry { binding: 6, resource: numbers.as_entire_binding() },
            ];
            entries.extend(
                self.image_samplers
                    .iter()
                    .zip(crate::material::SAMPLER_BINDING..)
                    .map(|(sampler, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::Sampler(sampler) }),
            );
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("bayleaf images"), layout: &self.texture_layout, entries: &entries });
            self.texture_groups.insert(key, group);
        }
    }

    /// Moves each streaming image's GPU copy a step toward the sizes `needed` this frame, and makes
    /// the image groups of those that changed again.
    fn stream_images(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, needed: &HashMap<u64, usize>) {
        let mut budget = crate::image_stream::BYTES_PER_FRAME;
        let mut changed = Vec::new();
        for (id, streamed) in &mut self.streamed {
            if let Some(level) = crate::image_stream::next_level(streamed, needed.get(id).copied(), &mut budget) {
                self.textures.insert(*id, upload_levels(device, queue, &streamed.levels, level));
                streamed.resident = level;
                changed.push(*id);
            }
        }
        if !changed.is_empty() {
            self.texture_groups.retain(|key, _| !key.0.iter().any(|id| changed.contains(id)));
        }
    }

    /// Moves skinned models' vertices on the CPU (and tests) instead of on the GPU, from the next
    /// frame. A device without the vertex inputs GPU skinning needs does so from the start.
    pub fn set_cpu_skinning(&mut self, on: bool) {
        self.cpu_skinning = on;
    }

    /// Whether skinned models are moved on the CPU (see [`Self::set_cpu_skinning`]).
    pub fn cpu_skinning(&self) -> bool {
        self.cpu_skinning
    }

    /// `frame` with each skinned model posed on the CPU: a mesh of its own per object, drawn as
    /// it is.
    fn pose_on_cpu(&mut self, frame: &Frame) -> Frame {
        self.posed_version += 1;
        let mut frame = frame.clone();
        let mut posed: HashMap<u64, std::sync::Arc<bayleaf_assets::MeshData>> = HashMap::new();
        for item in &mut frame.items {
            let Some(mesh) = item.mesh.clone() else { continue };
            let Some(skeleton) = mesh.skeleton.clone() else { continue };
            // Its own id, so each object's pose is its own mesh; its parts share it.
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&(mesh.id, item.object), &mut hasher);
            let id = std::hash::Hasher::finish(&hasher) | 1;
            let version = self.posed_version;
            let skin = item.skin.take();
            let own = posed.entry(id).or_insert_with(|| {
                let matrices = skin.as_ref().map_or_else(|| skeleton.skin_matrices(&skeleton.pose(None, 0.0)), |s| s.matrices.clone());
                let mut moved = skeleton.skin_on_cpu(&mesh, &matrices, id, version);
                moved.skeleton = None;
                std::sync::Arc::new(moved)
            });
            item.mesh = Some(own.clone());
        }
        frame
    }

    /// Writes the matrices of every skinned item of `items` into the joint texture (each skin once,
    /// however many items share it), growing it as needed; gives each item the first of its
    /// matrices there, or `None` for an item not skinned on the GPU. A model without a skin of its
    /// own stands at rest.
    fn write_joints(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[&DrawItem]) -> Vec<Option<u32>> {
        let mut data: Vec<[f32; 4]> = Vec::new();
        let mut written: HashMap<*const crate::extract::Skin, u32> = HashMap::new();
        let mut at_rest: HashMap<u64, u32> = HashMap::new();
        let capacity = (MAX_JOINT_ROWS * JOINTS_PER_ROW) as usize;
        let mut firsts = Vec::with_capacity(items.len());
        for item in items {
            let Some((mesh, skeleton)) = item.mesh.as_ref().and_then(|m| gpu_skeleton(m).map(|s| (m, s))) else {
                firsts.push(None);
                continue;
            };
            let count = skeleton.bindings.len();
            let first = (data.len() / 4) as u32;
            let known = match &item.skin {
                Some(skin) => written.get(&std::sync::Arc::as_ptr(skin)).copied(),
                None => at_rest.get(&mesh.id).copied(),
            };
            if let Some(known) = known {
                firsts.push(Some(known));
                continue;
            }
            if data.len() / 4 + count > capacity {
                firsts.push(None);
                continue;
            }
            let matrices = match &item.skin {
                Some(skin) => {
                    written.insert(std::sync::Arc::as_ptr(skin), first);
                    skin.matrices.clone()
                }
                None => {
                    at_rest.insert(mesh.id, first);
                    skeleton.skin_matrices(&skeleton.pose(None, 0.0))
                }
            };
            // Exactly one matrix per binding, so no vertex reads another skin's.
            for i in 0..count {
                let m = matrices.get(i).copied().unwrap_or(skeleton.root);
                data.extend(m.to_cols_array_2d());
            }
            firsts.push(Some(first));
        }
        if data.is_empty() {
            return firsts;
        }
        let rows = (data.len() / 4).div_ceil(JOINTS_PER_ROW as usize) as u32;
        if rows > self.joint_rows {
            self.joint_rows = rows.next_power_of_two().min(MAX_JOINT_ROWS);
            self.joints = joint_texture(device, self.joint_rows);
            self.regroup(device);
        }
        data.resize(rows as usize * JOINTS_PER_ROW as usize * 4, [0.0; 4]);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.joints, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(JOINTS_PER_ROW * 4 * 16), rows_per_image: Some(rows) },
            wgpu::Extent3d { width: JOINTS_PER_ROW * 4, height: rows, depth_or_array_layers: 1 },
        );
        firsts
    }

    /// The paths' passes after the scene pass ([`DrawPath::after_scene`]), in pictures that fill
    /// their shapes.
    fn after_scene(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (shared, placed): (&Shared<'_>, &[Vec<Placed<'_>>]),
        target: &RenderTarget,
        drawn: &mut Drawn,
    ) {
        if shared.frame.mode.fills() {
            for (path, placed) in self.paths.iter().zip(placed) {
                path.after_scene(device, encoder, shared, placed, target, drawn);
            }
        }
    }

    /// Outlines the selected shapes: draws them into the target's mask, then paints a band around
    /// the mask over the finished picture. `selected` holds each item's instance index.
    fn outline(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &RenderTarget, selected: &[(u32, &DrawItem)]) {
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf selection mask pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.mask_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.mask_pipeline);
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (index, item) in selected {
                if let Some(mesh) = self.meshes.of(item) {
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(indices(item, mesh), 0, *index..index + 1);
                }
            }
        }
        let mask = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf selection mask group"),
            layout: &self.outline_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&target.mask_view) }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf outline pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.outline_pipeline);
        pass.set_bind_group(0, &self.globals_group, &[]);
        pass.set_bind_group(1, &mask, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The pass that draws the shapes' surfaces for screen reflections into `surfaces`, with the
/// frame's groups (values, light, white images) and instances bound.
fn surface_pass(
    encoder: &mut wgpu::CommandEncoder,
    surfaces: &crate::post::SurfaceBuffers,
    (globals, light, white): (&wgpu::BindGroup, &wgpu::BindGroup, Option<&wgpu::BindGroup>),
    instances: &wgpu::Buffer,
) -> wgpu::RenderPass<'static> {
    let clear = |view| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })
    };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bayleaf surface pass"),
        color_attachments: &[clear(&surfaces.normal), clear(&surfaces.reflected), clear(&surfaces.weight)],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &surfaces.depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_bind_group(0, globals, &[]);
    pass.set_bind_group(1, light, &[]);
    pass.set_vertex_buffer(1, instances.slice(..));
    if let Some(white) = white {
        pass.set_bind_group(2, white, &[]);
    }
    pass.forget_lifetime()
}

/// The selection outline's two pipelines (the selected shapes into the mask; the band around it)
/// and the layout of the mask's bind group.
fn outline_pipelines(device: &wgpu::Device, globals_layout: &wgpu::BindGroupLayout) -> (wgpu::RenderPipeline, wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bayleaf outline shader"),
        source: wgpu::ShaderSource::Wgsl(with_common(include_str!("shaders/outline.wgsl")).into()),
    });
    let mask_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bayleaf selection mask layout"),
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
    let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 })
    };
    let mask_pass_layout = layout("bayleaf selection mask pass layout", &[Some(globals_layout)]);
    let outline_pass_layout = layout("bayleaf outline pass layout", &[Some(globals_layout), Some(&mask_layout)]);
    let mask = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf selection mask"),
        layout: Some(&mask_pass_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_mask"),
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
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_mask"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState { format: MASK_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let outline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf outline"),
        layout: Some(&outline_pass_layout),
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
            entry_point: Some("fs_outline"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    (mask, outline, mask_layout)
}

/// The indices an item draws: its part of the mesh, or all of it.
pub fn indices(item: &DrawItem, mesh: &GpuMesh) -> std::ops::Range<u32> {
    match item.part {
        Some((first, count)) => first.min(mesh.index_count)..first.saturating_add(count).min(mesh.index_count),
        None => 0..mesh.index_count,
    }
}

/// A shadow map of `layers` layers, `size` texels a side, as the shapes read it (with the comparison
/// sampler), and a view of each layer to draw into.
pub fn shadow_map(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    size: u32,
    layers: u32,
) -> (wgpu::BindGroup, Vec<wgpu::TextureView>) {
    let layers = layers.max(1);
    // OpenGL guesses how a texture is read from its layers: one as a plain image, a multiple of six
    // as cube maps. The shapes read an array, so there the map gets a layer more when it needs one.
    let made = if is_gl(device) && (layers == 1 || layers.is_multiple_of(6)) { layers + 1 } else { layers };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf shadow map"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: made },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHADOW_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let whole = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    let views = (0..layers)
        .map(|layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bayleaf shadow group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&whole) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    (group, views)
}

/// The frame's values every path reads: the camera, fog, the grid and where the frame's coordinates
/// start. The lights, shadows and sky are the 3D path's to write; without it there are none.
fn globals_for(frame: &Frame) -> Globals {
    let mut globals = Globals::zeroed();
    // A mirror's picture is cut off at the mirror: its near plane is the mirror's plane. Only the
    // depth row changes, so where shapes and the sky show (from the inverse) stays the camera's.
    let proj = frame.clip_plane.map_or(frame.camera.proj, |plane| crate::mirrors::oblique(frame.camera.proj, frame.camera.view, plane));
    globals.view_proj = (proj * frame.camera.view).to_cols_array_2d();
    globals.camera_pos = frame.camera.position.extend(frame.time).to_array();
    globals.light_view_proj = Mat4::IDENTITY.to_cols_array_2d();
    globals.shadow_count = [0.0, 1.0, 0.0, 0.0];
    globals.inv_view_proj = frame.camera.view_proj().inverse().to_cols_array_2d();
    globals.fog = frame.fog.0.extend(frame.fog.1).to_array();
    globals.shadow_lights = [[-1.0, 0.0, 0.0, 0.0]; MAX_SHADOW_LIGHTS];
    globals.shadow_faces = [Mat4::IDENTITY.to_cols_array_2d(); MAX_SHADOW_LAYERS];
    let origin = frame.camera.origin;
    globals.grid = [origin.x.rem_euclid(10.0) as f32, (-origin.y) as f32, origin.z.rem_euclid(10.0) as f32, 0.0];
    globals.grid_axes = [(-origin.z) as f32, (-origin.x) as f32, 0.0, 0.0];
    globals.origin = origin.as_vec3().extend(0.0).to_array();
    globals.view_mode = [frame.mode.index(), 0.0, 0.0, 0.0];
    globals
}

/// Whether the shapes read the shadow map's depths as plain numbers and compare them themselves,
/// rather than with the comparison sampler: on OpenGL (and WebGL), where some drivers (seen on AMD)
/// offer the extension that sampling a layer of a depth map array at a set level needs, and then
/// refuse the shader that uses it. The shader's comparison gives the same light as the sampler's.
pub fn shadow_compare_in_shader(device: &wgpu::Device) -> bool {
    is_gl(device)
}

/// Whether `device` draws with OpenGL (or WebGL), which some of the drawing works around.
fn is_gl(device: &wgpu::Device) -> bool {
    device.adapter_info().backend == wgpu::Backend::Gl
}

/// The comparison sampler shadow maps are read with.
/// The sampler the shapes read the shadow map with: comparing, with linear filtering; where they
/// compare themselves ([`shadow_compare_in_shader`]), a plain one reading the nearest texel. The
/// shader reads through it rather than loading texels without a sampler: WebGL (seen in Chrome on
/// Windows) then finds no usable sampler on the depth map's slot and reads 0 everywhere, every
/// shape in shadow.
pub fn shadow_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    if shadow_compare_in_shader(device) {
        return device.create_sampler(&wgpu::SamplerDescriptor { label: Some("bayleaf shadow sampler"), ..Default::default() });
    }
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("bayleaf shadow sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    })
}

fn shape_index(shape: Shape) -> usize {
    Shape::ALL.iter().position(|s| *s == shape).unwrap_or(0)
}

fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bayleaf instances"),
        size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Both sets of texture coordinates share location 11 (xy the first, zw the second); every one of
/// the sixteen locations a device must offer is used.
pub const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 6] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 11 => Float32x4, 13 => Uint16x4, 14 => Float32x4, 8 => Float32x4];
/// The vertex attributes of a material's outline: [`VERTEX_ATTRIBUTES`] without the normal, which
/// [`OUTLINE_NORMAL_ATTRIBUTES`] gives instead from [`GpuMesh::outline_normals`] (the third vertex
/// buffer).
pub const OUTLINE_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] =
    [VERTEX_ATTRIBUTES[0], VERTEX_ATTRIBUTES[2], VERTEX_ATTRIBUTES[3], VERTEX_ATTRIBUTES[4], VERTEX_ATTRIBUTES[5]];
pub const OUTLINE_NORMAL_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![1 => Float32x3];
pub const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
    2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
    6 => Float32x4, 7 => Float32x4,
    9 => Float32x4, 10 => Float32x4, 12 => Float32x4, 15 => Float32x4,
];

/// Matrices in each row of the joint texture (four texels each).
const JOINTS_PER_ROW: u32 = 256;
/// Most rows the joint texture grows to: 2048, the smallest texture side every device takes.
const MAX_JOINT_ROWS: u32 = 2048;

/// A joint texture of `rows` rows.
fn joint_texture(device: &wgpu::Device, rows: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf joints"),
        size: wgpu::Extent3d { width: JOINTS_PER_ROW * 4, height: rows.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// The lights past the first [`MAX_LIGHTS`], four texels each, and the cluster table.
struct ClusterTextures {
    lights: wgpu::Texture,
    table: wgpu::Texture,
    /// The lights and camera the textures were last filled for, and their clusters.
    made_for: Option<(Vec<crate::extract::LightItem>, crate::extract::CameraView)>,
    clusters: crate::clusters::Clusters,
}

impl ClusterTextures {
    fn new(device: &wgpu::Device) -> Self {
        let texture = |label, width, height, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        Self {
            lights: texture("bayleaf cluster lights", 4, crate::clusters::MAX_EXTRA_LIGHTS as u32, wgpu::TextureFormat::Rgba32Float),
            table: texture("bayleaf cluster table", crate::clusters::TABLE_WIDTH, crate::clusters::TABLE_ROWS, wgpu::TextureFormat::R32Uint),
            made_for: None,
            clusters: crate::clusters::Clusters::default(),
        }
    }

    /// The clusters of `lights` seen by `camera`, found and uploaded again only when either changed.
    fn update(&mut self, queue: &wgpu::Queue, lights: &[crate::extract::LightItem], camera: &crate::extract::CameraView) -> &crate::clusters::Clusters {
        if !self.made_for.as_ref().is_some_and(|(l, c)| l.as_slice() == lights && c == camera) {
            self.clusters = crate::clusters::build(lights, camera);
            self.write(queue, &self.clusters);
            self.made_for = Some((lights.to_vec(), *camera));
        }
        &self.clusters
    }

    /// Uploads `clusters`, the table's rows they fill; with no lights past the first, the shaders
    /// read neither texture.
    fn write(&self, queue: &wgpu::Queue, clusters: &crate::clusters::Clusters) {
        if clusters.lights.is_empty() {
            return;
        }
        let rows = (clusters.lights.len() / 4) as u32;
        let at = |texture| wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All };
        queue.write_texture(
            at(&self.lights),
            bytemuck::cast_slice(&clusters.lights),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * 16), rows_per_image: Some(rows) },
            wgpu::Extent3d { width: 4, height: rows, depth_or_array_layers: 1 },
        );
        let (width, height) = (crate::clusters::TABLE_WIDTH, clusters.rows());
        queue.write_texture(
            at(&self.table),
            bytemuck::cast_slice(&clusters.table),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }
}

/// Baked light on the GPU: for red, green and blue, the grids of the frame's areas, their points'
/// four numbers each, one area's layers after another's.
struct BakedTextures {
    /// The areas they hold, in order; empty for the black point bound while there are none.
    source: Vec<std::sync::Arc<bayleaf_scene::baked::BakedLight>>,
    /// Each area's first layer.
    first_layer: [u32; MAX_BAKED_AREAS],
    /// Width, height and layers: the widest and highest area's, and every area's layers.
    size: [u32; 3],
    textures: [wgpu::Texture; 3],
    sampler: wgpu::Sampler,
    /// The areas' light maps, a layer each (at least two layers, so every device takes it as a
    /// list of images), each from the top left corner.
    maps: wgpu::Texture,
    /// For each area, as [`Globals::baked_maps`].
    map_shares: [[f32; 4]; MAX_BAKED_AREAS],
}

impl BakedTextures {
    /// The first [`MAX_BAKED_AREAS`] of `areas` uploaded, or one black point without them (or
    /// without a queue).
    fn new(device: &wgpu::Device, queue: Option<&wgpu::Queue>, areas: &[std::sync::Arc<bayleaf_scene::baked::BakedLight>]) -> Self {
        let source: Vec<_> = if queue.is_some() { areas.iter().take(MAX_BAKED_AREAS).cloned().collect() } else { Vec::new() };
        let mut first_layer = [0u32; MAX_BAKED_AREAS];
        let mut size = [1u32, 1, 0];
        for (i, baked) in source.iter().enumerate() {
            first_layer[i] = size[2];
            size = [size[0].max(baked.counts[0]), size[1].max(baked.counts[1]), size[2] + baked.counts[2]];
        }
        size[2] = size[2].max(1);
        let [width, height, depth] = size;
        let texture = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: depth },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let textures = [texture("bayleaf baked red"), texture("bayleaf baked green"), texture("bayleaf baked blue")];
        if let Some(queue) = queue {
            for (baked, first) in source.iter().zip(first_layer) {
                let [w, h, d] = baked.counts;
                if baked.light.len() != baked.points() * bayleaf_scene::baked::PER_POINT {
                    continue;
                }
                for (channel, texture) in textures.iter().enumerate() {
                    let data: Vec<u16> = baked
                        .light
                        .as_chunks::<{ bayleaf_scene::baked::PER_POINT }>()
                        .0
                        .iter()
                        .flat_map(|point| point[channel * 4..channel * 4 + 4].iter().map(|v| half::f16::from_f32(*v).to_bits()))
                        .collect();
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: first }, aspect: wgpu::TextureAspect::All },
                        bytemuck::cast_slice(&data),
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(h) },
                        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: d },
                    );
                }
            }
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf baked light sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let light_maps: Vec<Option<&bayleaf_scene::baked::LightMap>> = source.iter().map(|b| b.light_map.as_ref().filter(|m| m.validate_size())).collect();
        let (map_width, map_height) = light_maps.iter().flatten().fold((1u32, 1u32), |(w, h), m| (w.max(m.width), h.max(m.height)));
        let maps = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf light maps"),
            size: wgpu::Extent3d { width: map_width, height: map_height, depth_or_array_layers: (source.len() as u32).max(2) },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut map_shares = [[0.0f32; 4]; MAX_BAKED_AREAS];
        if let Some(queue) = queue {
            for (layer, map) in light_maps.iter().enumerate().take(MAX_BAKED_AREAS) {
                let Some(map) = map else { continue };
                let one = half::f16::ONE.to_bits();
                let data: Vec<u16> = map.texels.as_chunks::<3>().0.iter().flat_map(|rgb| [rgb[0], rgb[1], rgb[2], one]).collect();
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &maps,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytemuck::cast_slice(&data),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(map.width * 8), rows_per_image: Some(map.height) },
                    wgpu::Extent3d { width: map.width, height: map.height, depth_or_array_layers: 1 },
                );
                map_shares[layer] = [map.width as f32 / map_width as f32, map.height as f32 / map_height as f32, 1.0, 0.0];
            }
        }
        Self { source, first_layer, size, textures, sampler, maps, map_shares }
    }
}

/// An image of the surroundings on the GPU: the panorama and its smaller copies, as light.
struct SkyTexture {
    /// The image's id; `None` for the black pixel bound while there is none.
    id: Option<u64>,
    texture: wgpu::Texture,
    sampler: wgpu::Sampler,
    /// The level of its smallest copy.
    top_level: f32,
    harmonics: [[f32; 4]; 9],
}

impl SkyTexture {
    /// `image` made ready and uploaded, or a black pixel without one (or without a queue).
    fn new(device: &wgpu::Device, queue: Option<&wgpu::Queue>, image: Option<&bayleaf_assets::Image>) -> Self {
        let prepared = image.filter(|_| queue.is_some()).map(crate::sky_light::prepare);
        let levels = prepared.as_ref().map_or_else(|| vec![(1, 1, vec![0u16; 4])], |p| p.levels.clone());
        let (width, height) = (levels[0].0, levels[0].1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf sky image"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if let Some(queue) = queue {
            for (level, (w, h, data)) in levels.iter().enumerate() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(data),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(*h) },
                    wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
                );
            }
        }
        // Around the panorama it wraps; at its top and bottom it stops.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf sky sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            id: prepared.as_ref().and(image.map(|i| i.id)),
            texture,
            sampler,
            top_level: (levels.len() - 1) as f32,
            harmonics: prepared.map_or([[0.0; 4]; 9], |p| p.harmonics),
        }
    }
}

/// The textures of the per-frame group.
#[derive(Clone, Copy)]
struct GroupParts<'a> {
    joints: &'a wgpu::Texture,
    clusters: &'a ClusterTextures,
    sky: &'a SkyTexture,
    baked: &'a BakedTextures,
    probes: &'a crate::reflections::Probes,
    mirrors: &'a crate::mirrors::Mirrors,
}

/// The per-frame group: the globals, the joint texture, the many lights' clusters, the image of
/// the surroundings, the baked light, the Reflection Volumes' maps and the Flat Mirrors' pictures.
fn globals_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, globals: &wgpu::Buffer, parts: &GroupParts<'_>) -> wgpu::BindGroup {
    let GroupParts { joints, clusters, sky, baked, probes, mirrors } = *parts;
    let view = joints.create_view(&wgpu::TextureViewDescriptor::default());
    let lights = clusters.lights.create_view(&wgpu::TextureViewDescriptor::default());
    let table = clusters.table.create_view(&wgpu::TextureViewDescriptor::default());
    let sky_view = sky.texture.create_view(&wgpu::TextureViewDescriptor::default());
    let baked_views = baked.textures.each_ref().map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
    let maps = baked.maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bayleaf globals group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&lights) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&table) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&sky_view) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&sky.sampler) },
            wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&baked_views[0]) },
            wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&baked_views[1]) },
            wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&baked_views[2]) },
            wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::Sampler(&baked.sampler) },
            wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&maps) },
            wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(probes.view()) },
            wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::Sampler(probes.sampler()) },
            wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::TextureView(mirrors.view()) },
        ],
    })
}

fn grid_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, samples: u32) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf grid"),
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
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            // Pushed back a little, so a surface lying on the ground plane always covers the grid
            // instead of flickering with it.
            bias: wgpu::DepthBiasState { constant: 64, slope_scale: 2.0, clamp: 0.0 },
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

/// `shader` with the shared per-frame values in front.
pub fn with_common(shader: &str) -> String {
    format!(
        "{}
{shader}",
        include_str!("shaders/common.wgsl")
    )
}

/// A uniform buffer of a material's values, the size the shaders declare (unused slots 0).
fn values_buffer(device: &wgpu::Device, values: &[[f32; 4]]) -> wgpu::Buffer {
    let mut all = vec![[0.0f32; 4]; crate::material::MAX_VALUES];
    for (slot, value) in all.iter_mut().zip(values) {
        *slot = *value;
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bayleaf material values"),
        contents: bytemuck::cast_slice(&all),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

/// Sampler `mode` of the material Image nodes' fixed set (`material::IMAGE_SAMPLERS`): its wrap
/// (Repeat, Clamp to the edge pixels, Mirror) and filter (Linear as the images' own sampler, or
/// Nearest everywhere, mipmaps too, so a colour table read by a value keeps hard steps).
fn image_sampler(device: &wgpu::Device, mode: usize) -> wgpu::Sampler {
    let (wrap, filter) = crate::material::sampler_mode(mode);
    let address = match wrap {
        1 => wgpu::AddressMode::ClampToEdge,
        2 => wgpu::AddressMode::MirrorRepeat,
        _ => wgpu::AddressMode::Repeat,
    };
    let nearest = filter == 1;
    let (filter, mipmap_filter) =
        if nearest { (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest) } else { (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear) };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("bayleaf image node sampler"),
        address_mode_u: address,
        address_mode_v: address,
        address_mode_w: address,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter,
        // Only a sampler that blends may take more samples along a slanted view.
        anisotropy_clamp: if nearest { 1 } else { 8 },
        ..Default::default()
    })
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// An image on the GPU, with its smaller copies so it does not shimmer far away (unless its import
/// settings turn them off): its light in half-precision floats when it holds light brighter than
/// 1, else its 4 x 4 blocks when it has them and the device reads them, else its pixels. Its colour
/// view reads the stored numbers as sRGB colour (light is linear already), its raw view as they are.
fn upload_image(device: &wgpu::Device, queue: &wgpu::Queue, image: &bayleaf_assets::Image) -> GpuImage {
    upload_levels(device, queue, &image_levels(device, image), 0)
}

/// An image's sizes as the GPU stores them (see [`upload_image`]).
fn image_levels(device: &wgpu::Device, image: &bayleaf_assets::Image) -> crate::image_stream::ImageLevels {
    use bayleaf_assets::import::Compression;
    let (width, height) = (image.width.max(1), image.height.max(1));
    let blocks = image.blocks.as_deref().filter(|_| device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC));
    let (raw, color, levels, blocks) = match (image.light.as_deref(), blocks) {
        (Some(light), _) => {
            let mut levels = vec![(width, height, bytemuck::cast_slice(light).to_vec())];
            if image.mipmaps {
                levels.extend(bayleaf_assets::light_levels(image).into_iter().map(|(w, h, values)| (w, h, bytemuck::cast_slice(&values).to_vec())));
            }
            (wgpu::TextureFormat::Rgba16Float, wgpu::TextureFormat::Rgba16Float, levels, false)
        }
        (None, Some(blocks)) => {
            let (raw, color) = match blocks.compression {
                Compression::Bc1 | Compression::None => (wgpu::TextureFormat::Bc1RgbaUnorm, wgpu::TextureFormat::Bc1RgbaUnormSrgb),
                Compression::Bc3 => (wgpu::TextureFormat::Bc3RgbaUnorm, wgpu::TextureFormat::Bc3RgbaUnormSrgb),
            };
            let levels = blocks.levels.iter().enumerate().map(|(k, bytes)| ((width >> k).max(1), (height >> k).max(1), bytes.clone())).collect();
            (raw, color, levels, true)
        }
        (None, None) => {
            let mut levels = vec![(width, height, image.rgba.clone())];
            if image.mipmaps {
                levels.extend(bayleaf_assets::mip_levels(image));
            }
            (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb, levels, false)
        }
    };
    crate::image_stream::ImageLevels { raw, color, levels, blocks }
}

/// An image on the GPU from its level `from` down (see [`upload_image`]).
fn upload_levels(device: &wgpu::Device, queue: &wgpu::Queue, image: &crate::image_stream::ImageLevels, from: usize) -> GpuImage {
    let from = from.min(image.levels.len().saturating_sub(1));
    let (width, height) = image.levels.get(from).map_or((1, 1), |(w, h, _)| (*w, *h));
    let levels = image.levels.len().saturating_sub(from).max(1) as u32;
    let data: Vec<u8> = image.levels.iter().skip(from).flat_map(|(_, _, bytes)| bytes.iter().copied()).collect();
    let (raw_format, color_format) = (image.raw, image.color);
    let upload = |format, view_formats: &[wgpu::TextureFormat]| {
        device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("bayleaf image"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        )
    };
    // OpenGL cannot view a texture in another format: there the colour view reads a copy of its own.
    let (texture, color_copy) = if color_format == raw_format {
        (upload(raw_format, &[]), None)
    } else if is_gl(device) {
        (upload(raw_format, &[]), Some(upload(color_format, &[])))
    } else {
        (upload(raw_format, std::slice::from_ref(&color_format)), None)
    };
    let raw = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let color = match &color_copy {
        Some(copy) => copy.create_view(&wgpu::TextureViewDescriptor::default()),
        None => texture.create_view(&wgpu::TextureViewDescriptor { format: Some(color_format), ..Default::default() }),
    };
    GpuImage { texture, color_copy, color, raw }
}

/// A model on the GPU.
fn upload_model(device: &wgpu::Device, mesh: &bayleaf_assets::MeshData) -> GpuMesh {
    let made = model_vertices(mesh);
    let weld = mesh::welded(&made);
    let outline_normals = outline_buffer(device, &made, &weld);
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bayleaf model vertices"),
        contents: bytemuck::cast_slice(&made),
        // Written again when an animation poses the model.
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bayleaf model indices"),
        contents: bytemuck::cast_slice(&mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    GpuMesh { vertices, indices, outline_normals, weld, index_count: mesh.indices.len() as u32, version: mesh.version }
}

/// The outline directions of `vertices` on the GPU, written again when a posed model moves.
fn outline_buffer(device: &wgpu::Device, vertices: &[Vertex], weld: &[u32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bayleaf outline normals"),
        contents: bytemuck::cast_slice(&mesh::outline_normals(vertices, weld)),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    })
}

/// A model's vertices: for one skinned on the GPU, in the bound pose with their joints and weights;
/// else as the model holds them.
fn model_vertices(mesh: &bayleaf_assets::MeshData) -> Vec<Vertex> {
    let uv = |i: usize| mesh.uvs.get(i).copied().unwrap_or([0.0; 2]);
    let own = |i: usize, position: [f32; 3], normal: [f32; 3]| Vertex {
        uv2: mesh.uvs2.get(i).copied().unwrap_or(uv(i)),
        color: mesh.colors.get(i).copied().unwrap_or([1.0; 4]),
        ..Vertex::new(position, normal, uv(i))
    };
    if let Some(skeleton) = gpu_skeleton(mesh) {
        // The bound pose, as the morphs moved it.
        let (positions, normals) = mesh.bound_pose(skeleton);
        return (0..mesh.positions.len())
            .map(|i| Vertex {
                joints: skeleton.vertex_bindings.get(i).copied().unwrap_or_default(),
                weights: skeleton.vertex_weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]),
                ..own(i, positions[i], normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]))
            })
            .collect();
    }
    (0..mesh.positions.len()).map(|i| own(i, mesh.positions[i], mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]))).collect()
}

/// The skeleton a model is skinned by on the GPU: one whose bound-pose vertices match the model's.
fn gpu_skeleton(mesh: &bayleaf_assets::MeshData) -> Option<&bayleaf_assets::skeleton::Skeleton> {
    mesh.skeleton.as_deref().filter(|s| s.positions.len() == mesh.positions.len() && !s.bindings.is_empty())
}

/// Which mesh an item draws: a built-in shape (its index) or a model (its id, with the top bit set).
pub fn mesh_key(item: &DrawItem) -> u64 {
    match &item.mesh {
        Some(mesh) => mesh.id | (1 << 63),
        None => shape_index(item.shape) as u64,
    }
}

/// The images in an item's texture slots; 0 for an empty or missing slot.
pub fn texture_key(item: &DrawItem) -> TextureKey {
    // The built-in surface reads a normal map in slot 2, so an empty one there is flat, not white;
    // its slots 1 and 2 (metallic and roughness, normals) hold plain numbers whatever the image says.
    let built_in = item.material.is_none();
    let (mut ids, mut raw) = if built_in { ([0, 0, FLAT_NORMAL, 0, 0], 0b0_1110) } else { ([0; TEXTURE_SLOTS], 0) };
    for (slot, (id, image)) in ids.iter_mut().zip(&item.textures).enumerate() {
        if let Some(image) = image {
            *id = image.id;
            if image.data {
                raw |= 1 << slot;
            }
        }
    }
    // The first image says how the group's images are sampled; with a material, the first there
    // is (a sprite whose material reads no image: the sprite's own, in slot 4).
    let first = if built_in { item.textures.first().and_then(Option::as_ref) } else { item.textures.iter().flatten().next() };
    if first.is_some_and(|image| image.sharp) {
        raw |= SHARP;
    }
    (ids, raw, item.material.as_ref().map_or(0, |m| m.values_key))
}

/// The images in a bind group's slots, a bit for each slot read as plain numbers and [`SHARP`],
/// and the key of the material values it binds (0: none).
pub type TextureKey = ([u64; TEXTURE_SLOTS], u8, u64);

/// Texture slots each item binds: a material graph's four images, or a model's base colour,
/// metallic and roughness, normal, occlusion and emission images.
pub const TEXTURE_SLOTS: usize = 5;

/// The bit of a [`TextureKey`] set when its images are sampled sharp (the first image says so).
const SHARP: u8 = 1 << 7;

/// Texture id of the one-pixel flat normal map (image ids from files are odd, 0 is white).
const FLAT_NORMAL: u64 = 2;

/// What a [`Renderer::draw_frame`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    /// The picture shown: post-processing, the selection outline, and the frame's statistics.
    Shown,
    /// A Camera Picture: post-processing, nothing else.
    Picture,
    /// A Reflection Volume's face or a Flat Mirror's picture: the scene's colour as drawn.
    Face,
}

/// An image on the GPU: one texture, read through two views, as colour and as plain numbers.
struct GpuImage {
    texture: wgpu::Texture,
    /// The colour view's own copy, where the device cannot view `texture` in another format.
    color_copy: Option<wgpu::Texture>,
    color: wgpu::TextureView,
    raw: wgpu::TextureView,
}

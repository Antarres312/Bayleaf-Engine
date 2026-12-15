//! Text in the world: each Text Label's glyphs as quads that show its font's atlas, laid out in
//! the object's XY plane (or turned to face the camera), and the path that draws them
//! (`shaders/text.wgsl`). A distance-field atlas stays sharp at any size and may have an outline;
//! a coverage atlas shows its pixels as they are. Text draws after the other see-through things,
//! farthest label first, hidden by the solid shapes in front of it.

use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat3, Mat4, Quat, Vec3, Vec4};
use bayleaf_scene::components::{LabelAlign, Shape, TextLabel};

use crate::extract::{AssetSource, CameraView, DrawItem, Look};
use crate::path::{DEPTH_FORMAT, DrawPath, Drawn, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, Layouts, Shared, Stage, VERTEX_ATTRIBUTES, Vertex};

/// How a glyph's atlas is read, and the outline round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLook {
    /// The atlas holds distances to the letters' edges; else how much of each pixel they cover.
    pub distance: bool,
    /// How far the outline reaches past the edge, in the atlas's distance (0.5 is the whole way
    /// from the edge to the farthest it measures); 0 for none.
    pub outline: f32,
    /// The outline's colour, linear RGBA.
    pub outline_color: Vec4,
}

impl TextLook {
    /// What the instance carries for the shader in place of a material's glow and look.
    pub(crate) fn raw(&self) -> ([f32; 4], [f32; 4]) {
        (self.outline_color.to_array(), [self.outline, f32::from(u8::from(self.distance)), 0.0, 0.0])
    }
}

/// The farthest an outline reaches in the atlas's distance: past it the field has nothing left.
const MOST_OUTLINE: f32 = 0.45;

/// The glyphs of the object's Text Label, if it has one, placed by `world` (the object in the frame's coordinates) and turned to
/// `camera` when it faces it. Its font is the one it names, else the game's (see
/// [`AssetSource::game_font`]), else the program's own; with none, it draws nothing and says so.
pub(crate) fn label_items(
    scene: &bayleaf_scene::Scene,
    id: StableId,
    world: Mat4,
    camera: &CameraView,
    assets: &mut dyn AssetSource,
    items: &mut Vec<DrawItem>,
) {
    let Some(label) = scene.get::<TextLabel>(id) else { return };
    let text = assets.label_text(id, label);
    if text.trim().is_empty() {
        return;
    }
    let named = if label.font.is_empty() { assets.game_font() } else { Some(label.font.clone()) };
    let Some(face) = named.and_then(|path| assets.font(&path)).or_else(|| assets.fallback_font()) else {
        assets.warn(
            "A Text Label draws nothing: it names no font that reads, the game names none, and this program has no built-in face to fall back on (it is built with one when CRAFT_FONTS_DIR names a craft-fonts checkout)."
                .to_owned(),
        );
        return;
    };
    let Ok(mut face) = face.lock() else { return };
    let align = match label.align {
        LabelAlign::Left => bayleaf_assets::font::Align::Left,
        LabelAlign::Center => bayleaf_assets::font::Align::Center,
        LabelAlign::Right => bayleaf_assets::font::Align::Right,
    };
    let wrap = (label.wrap > 0.0).then_some(label.wrap);
    let laid = face.layout(&text, label.size, wrap, align);
    if !laid.missing.is_empty() {
        let letters: String = laid.missing.iter().take(12).collect();
        assets.warn(format!("{} has no letters for {letters}; a Text Label leaves them out.", face.info.family));
    }
    let base = if label.face_camera {
        let (scale, _, translation) = world.to_scale_rotation_translation();
        let facing = Quat::from_mat3(&Mat3::from_mat4(camera.view).transpose()).normalize();
        Mat4::from_scale_rotation_translation(scale, facing, translation)
    } else {
        world
    };
    let distance = face.kind == bayleaf_assets::import::AtlasKind::Distance;
    // The outline as a share of the size, in the field's distance: an em is `em` pixels of the
    // atlas, and its distance spans `spread` pixels each way of the edge.
    let outline = if distance && label.outline > 0.0 { (label.outline * face.em() / face.spread().max(1e-3) * 0.5).min(MOST_OUTLINE) } else { 0.0 };
    let look = TextLook { distance, outline, outline_color: Vec4::from(label.outline_color) };
    let mut pages: Vec<Option<Arc<bayleaf_assets::Image>>> = Vec::new();
    for glyph in &laid.glyphs {
        if pages.len() <= glyph.page {
            pages.resize(glyph.page + 1, None);
        }
        if pages[glyph.page].is_none() {
            pages[glyph.page] = assets.font_page(&face, glyph.page);
        }
        let Some(image) = pages[glyph.page].clone() else { continue };
        let [left, bottom, right, top] = glyph.quad;
        let [u0, v0, u1, v1] = glyph.uv;
        let middle = Vec3::new((left + right) * 0.5, (bottom + top) * 0.5, 0.0);
        let model = base * Mat4::from_translation(middle) * Mat4::from_scale(Vec3::new(right - left, top - bottom, 1.0));
        items.push(DrawItem {
            object: id,
            shape: Shape::Quad,
            model,
            color: Vec4::from(label.color),
            metallic: 0.0,
            roughness: 1.0,
            unlit: true,
            material: None,
            mesh: None,
            textures: vec![Some(image)],
            part: None,
            additive: false,
            look: Look { alpha: Some(bayleaf_assets::AlphaMode::Blend), ..Look::PLAIN },
            uv_rect: [u0, v0, u1 - u0, v1 - v0],
            skin: None,
            sprite: None,
            fade: None,
            text: Some(look),
        });
    }
}

/// Makes the text path; every renderer draws with it after the paths it is given.
pub(crate) fn path(device: &wgpu::Device, layouts: &Layouts<'_>) -> Box<dyn DrawPath> {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bayleaf text shader"),
        source: wgpu::ShaderSource::Wgsl(crate::path::with_common(include_str!("shaders/text.wgsl")).into()),
    });
    Box::new(TextPath { pipeline: pipeline(device, layouts, &shader) })
}

struct TextPath {
    pipeline: wgpu::RenderPipeline,
}

impl DrawPath for TextPath {
    fn items<'a>(&self, stage: Stage, frame: &'a crate::Frame) -> Vec<&'a DrawItem> {
        if stage != Stage::Transparent {
            return Vec::new();
        }
        sorted(frame.items.iter(), frame.camera.position)
    }

    /// Runs of glyphs on the same page are one instanced call.
    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, glyphs: &[&DrawItem], first: u32, drawn: &mut Drawn) {
        let mut start = 0usize;
        let mut ready = false;
        while start < glyphs.len() {
            let head = glyphs[start];
            let key = crate::path::texture_key(head);
            let run = glyphs[start..].iter().take_while(|i| crate::path::texture_key(i) == key).count();
            if let (Some(group), Some(mesh)) = (shared.images.get(&key), shared.mesh(head)) {
                if !ready {
                    pass.set_pipeline(&self.pipeline);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    ready = true;
                }
                pass.set_bind_group(2, group, &[]);
                let at = first + start as u32;
                let indices = crate::path::indices(head, mesh);
                pass.draw_indexed(indices.clone(), 0, at..at + run as u32);
                drawn.0 += 1;
                drawn.1 += u64::from(indices.len() as u32 / 3) * run as u64;
            }
            start += run;
        }
    }
}

/// The glyphs in the order they draw: by label, farthest from `eye` first, each label's glyphs
/// together and in their own order.
pub(crate) fn sorted<'a>(items: impl Iterator<Item = &'a DrawItem>, eye: Vec3) -> Vec<&'a DrawItem> {
    let glyphs: Vec<&DrawItem> = items.filter(|i| i.text.is_some()).collect();
    let mut labels: Vec<(StableId, f32)> = Vec::new();
    for glyph in &glyphs {
        if !labels.iter().any(|(id, _)| *id == glyph.object) {
            labels.push((glyph.object, glyph.model.w_axis.truncate().distance_squared(eye)));
        }
    }
    labels.sort_by(|a, b| b.1.total_cmp(&a.1));
    labels.iter().flat_map(|(id, _)| glyphs.iter().copied().filter(move |g| g.object == *id)).collect()
}

fn pipeline(device: &wgpu::Device, layouts: &Layouts<'_>, shader: &wgpu::ShaderModule) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bayleaf text"),
        layout: Some(layouts.scene),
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
        // Hidden by solid shapes in front; writes no depth, so labels blend over each other.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: layouts.samples, ..wgpu::MultisampleState::default() },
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

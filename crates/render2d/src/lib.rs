//! The 2D drawing path: sprites, drawn by their own pipelines after the 3D scene's opaque shapes.
//! A sprite in the world is hidden by 3D shapes in front of it; an overlay sprite draws over the
//! whole 3D scene. Either way sprites draw by layer, then by order in the layer, then farthest first,
//! so a 2D game sets what covers what instead of leaving it to distances. Once the scene has a
//! Light 2D, sprites in the world take the light of its 2D lights; overlays keep their own colours.
//! In a game without 3D Drawing, particles draw here too, at their emitters' layers; those that add
//! their light (fire, sparks) are light themselves and take none. A sprite with a material draws
//! with a pipeline made from the material's graph (`shaders/sprite_material.wgsl`); sprites with the
//! same material, image and order next to each other are one call.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::cmp::Ordering;
use std::collections::HashMap;

use bayleaf_core::math::Vec3;
use bayleaf_render::material::CompiledMaterial;
use bayleaf_render::path::{
    DEPTH_FORMAT, DrawPath, Drawn, Globals, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, Layouts, Light2dRaw, Shared, Stage, VERTEX_ATTRIBUTES, Vertex,
    indices, mesh_key, texture_key, with_common,
};
use bayleaf_render::{DrawItem, Frame, MAX_LIGHTS_2D, MAX_SHADOW_EDGES_2D};
use bayleaf_scene::components::Shadows2d;

/// A light's shadows as the sprite shader reads them.
fn shadow_mode(shadows: Shadows2d, size: f32) -> f32 {
    match shadows {
        Shadows2d::None => 0.0,
        Shadows2d::Hard => 1.0,
        // Past 2, half the light's own width.
        Shadows2d::Soft => 2.0 + if size.is_finite() { size.max(0.0) * 0.5 } else { 0.0 },
    }
}

/// Makes the 2D path for a renderer: a [`bayleaf_render::path::PathMaker`].
pub fn path(device: &wgpu::Device, layouts: &Layouts<'_>) -> Box<dyn DrawPath> {
    Box::new(Path2d::new(device, layouts))
}

/// The GPU's answer on whether it takes a material's shader: no error, or why not.
type ShaderCheck = std::pin::Pin<Box<dyn std::future::Future<Output = Option<wgpu::Error>>>>;

/// The 2D path: sprites in the world ([`Stage::World`]), and sprites over the 3D scene
/// ([`Stage::Overlay`]).
struct Path2d {
    world: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    /// Particles in the world that add their light.
    glow: wgpu::RenderPipeline,
    /// Sprites' materials' pipelines by material key, in the world and over it; `None` for a
    /// material whose shader the GPU refused (its sprites draw as plain sprites).
    materials: HashMap<u64, Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>>,
    /// Why the last refused material shader was refused.
    material_error: Option<String>,
    /// Materials whose shader the GPU has not yet answered for; their pipelines draw meanwhile.
    checks: Vec<(u64, ShaderCheck)>,
}

impl Path2d {
    /// Its pipelines use the scene's layout: the frame's values in group 0, images in group 2.
    fn new(device: &wgpu::Device, layouts: &Layouts<'_>) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf sprite shader"),
            source: wgpu::ShaderSource::Wgsl(
                with_common(&format!("{}\n{}", include_str!("shaders/sprite_shared.wgsl"), include_str!("shaders/sprite.wgsl"))).into(),
            ),
        });
        let (layout, samples) = (layouts.scene, layouts.samples);
        Self {
            world: pipeline(device, layout, &shader, Blend::World, samples),
            overlay: pipeline(device, layout, &shader, Blend::Overlay, samples),
            glow: pipeline(device, layout, &shader, Blend::Glow, samples),
            materials: HashMap::new(),
            material_error: None,
            checks: Vec::new(),
        }
    }

    fn of(&self, item: &DrawItem) -> &wgpu::RenderPipeline {
        let blend = blend_of(item);
        if let Some(Some((world, overlay))) = self.materials.get(&material_key(item)) {
            match blend {
                Blend::Overlay => return overlay,
                Blend::World => return world,
                Blend::Glow => {}
            }
        }
        match blend {
            Blend::Overlay => &self.overlay,
            Blend::Glow => &self.glow,
            Blend::World => &self.world,
        }
    }

    /// Builds the pipelines of a sprite's material the first time it is drawn. A shader the GPU
    /// refuses is remembered as refused, so it is tried once.
    fn prepare_material(&mut self, device: &wgpu::Device, layouts: &Layouts<'_>, material: &CompiledMaterial) {
        if self.materials.contains_key(&material.key) {
            return;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf sprite material shader"),
            source: wgpu::ShaderSource::Wgsl(material_source(&material.surface).into()),
        });
        let (layout, samples) = (layouts.scene, layouts.samples);
        let pipelines = (pipeline(device, layout, &shader, Blend::World, samples), pipeline(device, layout, &shader, Blend::Overlay, samples));
        self.materials.insert(material.key, Some(pipelines));
        // Never waits for the answer: a browser gives it only after this frame.
        self.checks.push((material.key, Box::pin(scope.pop())));
    }

    /// Takes the GPU's answers that have come: a refused shader's sprites draw as plain sprites.
    fn settle_checks(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut refused = Vec::new();
        self.checks.retain_mut(|(key, check)| match check.as_mut().poll(&mut context) {
            std::task::Poll::Pending => true,
            std::task::Poll::Ready(answer) => {
                if let Some(error) = answer {
                    refused.push((*key, error.to_string()));
                }
                false
            }
        });
        for (key, why) in refused {
            self.materials.insert(key, None);
            self.material_error = Some(why);
        }
    }
}

/// The sprite shader with a material's `surface` in place of the sprite's colour times its image.
fn material_source(surface: &str) -> String {
    let own = include_str!("shaders/sprite_material.wgsl").replace("// @material", bayleaf_render::material::SURFACE_WGSL).replace("// @surface", surface);
    with_common(&format!("{}\n{own}", include_str!("shaders/sprite_shared.wgsl")))
}

fn material_key(item: &DrawItem) -> u64 {
    item.material.as_ref().map_or(0, |m| m.key)
}

/// How a sprite's colour meets what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blend {
    /// Over it, lit by the scene's 2D lights.
    World,
    /// Over the whole 3D scene, in its own colours.
    Overlay,
    /// Added to it (particles of fire and sparks).
    Glow,
}

fn blend_of(item: &DrawItem) -> Blend {
    if item.sprite.unwrap_or_default().overlay {
        Blend::Overlay
    } else if item.additive {
        Blend::Glow
    } else {
        Blend::World
    }
}

impl DrawPath for Path2d {
    fn prepare(&mut self, device: &wgpu::Device, _queue: &wgpu::Queue, layouts: &Layouts<'_>, frame: &Frame) {
        for material in frame.items.iter().filter(|i| i.sprite.is_some()).filter_map(|i| i.material.as_deref()) {
            self.prepare_material(device, layouts, material);
        }
        self.settle_checks();
    }

    fn material_error(&self) -> Option<&str> {
        self.material_error.as_deref()
    }

    fn refused(&self, material: &CompiledMaterial) -> bool {
        matches!(self.materials.get(&material.key), Some(None))
    }

    /// The scene's 2D lights, for sprites in the world.
    fn globals(&self, frame: &Frame, globals: &mut Globals) {
        globals.ambient2d = frame.ambient2d.map_or([0.0; 4], |light| light.extend(1.0).to_array());
        for (slot, light) in globals.lights2d.iter_mut().zip(&frame.lights2d) {
            *slot = Light2dRaw {
                place: [light.position.x, light.position.y, light.radius, light.falloff],
                aim: [light.direction.x, light.direction.y, light.cos_outer, light.cos_inner],
                radiance: light.radiance.extend(shadow_mode(light.shadows, light.size)).to_array(),
            };
        }
        for (slot, [from, to]) in globals.shadow_edges2d.iter_mut().zip(&frame.shadow_edges2d) {
            *slot = [from.x, from.y, to.x, to.y];
        }
        for (i, opacity) in frame.shadow_opacity2d.iter().take(MAX_SHADOW_EDGES_2D).enumerate() {
            globals.shadow_opacity2d[i / 4][i % 4] = opacity.clamp(0.0, 1.0);
        }
        let edges = frame.shadow_edges2d.len().min(MAX_SHADOW_EDGES_2D);
        globals.lights2d_count = [frame.lights2d.len().min(MAX_LIGHTS_2D) as f32, edges as f32, 0.0, 0.0];
    }

    fn items<'a>(&self, stage: Stage, frame: &'a Frame) -> Vec<&'a DrawItem> {
        let overlay = match stage {
            Stage::World => false,
            Stage::Overlay => true,
            Stage::Background | Stage::Opaque | Stage::Transparent => return Vec::new(),
        };
        let items = frame.items.iter().filter(|i| i.sprite.is_some_and(|s| s.overlay == overlay));
        sorted(items, frame.camera.position)
    }

    /// Runs of the same image, shape, material and pipeline are one instanced call. Sprites are
    /// squares; particles may be other shapes.
    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, shared: &Shared<'_>, sprites: &[&DrawItem], first: u32, drawn: &mut Drawn) {
        let key = |item: &DrawItem| (texture_key(item), mesh_key(item), blend_of(item), material_key(item));
        let mut bound = None;
        let mut start = 0usize;
        while start < sprites.len() {
            let head = sprites[start];
            let head_key = key(head);
            let run = sprites[start..].iter().take_while(|i| key(i) == head_key).count();
            if let (Some(group), Some(mesh)) = (shared.images.get(&head_key.0), shared.mesh(head)) {
                if bound != Some(head_key.1) {
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    bound = Some(head_key.1);
                }
                pass.set_pipeline(self.of(head));
                pass.set_bind_group(2, group, &[]);
                let at = first + start as u32;
                pass.draw_indexed(indices(head, mesh), 0, at..at + run as u32);
                drawn.0 += 1;
                drawn.1 += u64::from(indices(head, mesh).len() as u32 / 3) * run as u64;
            }
            start += run;
        }
    }
}

/// Sprites in the order they draw: those in the world first, then overlays; within each, by layer,
/// then order in the layer, then a Tile Map's tile layer and row, then farthest from `eye` first.
fn sorted<'a>(items: impl Iterator<Item = &'a DrawItem>, eye: Vec3) -> Vec<&'a DrawItem> {
    let mut sprites: Vec<&DrawItem> = items.filter(|i| i.sprite.is_some()).collect();
    sprites.sort_by(|a, b| draw_order(a, b, eye));
    sprites
}

fn draw_order(a: &DrawItem, b: &DrawItem, eye: Vec3) -> Ordering {
    let (x, y) = (a.sprite.unwrap_or_default(), b.sprite.unwrap_or_default());
    let far = |item: &DrawItem| item.model.w_axis.truncate().distance_squared(eye);
    (x.overlay, x.layer, x.order, x.tile_order).cmp(&(y.overlay, y.layer, y.order, y.tile_order)).then_with(|| far(b).total_cmp(&far(a)))
}

/// Light added to what is behind, weighted by the item's opacity.
const ADDED: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};

fn pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, blend: Blend, samples: u32) -> wgpu::RenderPipeline {
    let overlay = blend == Blend::Overlay;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(match blend {
            Blend::World => "bayleaf sprite",
            Blend::Overlay => "bayleaf sprite overlay",
            Blend::Glow => "bayleaf sprite glow",
        }),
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
            entry_point: Some(if blend == Blend::World { "fs_lit" } else { "fs_main" }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: Some(if blend == Blend::Glow { ADDED } else { wgpu::BlendState::ALPHA_BLENDING }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use bayleaf_core::math::DVec3;
    use bayleaf_render::{CameraView, Effects, FrameOptions, NoAssets, ShadowSettings};
    use bayleaf_scene::Scene;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_tile_map_s_back_rows_and_lower_layers_draw_first_whatever_their_distance() {
        let mut scene = Scene::new();
        let map = scene.create_object(None, "Map").unwrap();
        scene.add_component(map, "tileMap").unwrap();
        // Two isometric cells, the one farther up nearer the eye, and a second layer's cell farthest.
        let layers = json!([{"name": "Ground", "cells": [[0, 0, 0], [3, 3, 0]]}, {"name": "Top", "cells": [[-9, -9, 0]]}]);
        let value = json!({"tileSet": "", "cellSize": [2, 1], "color": [1, 1, 1, 1], "grid": "isometric", "tileLayers": layers});
        scene.set_component(map, "tileMap", value).unwrap();
        let options = FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: ShadowSettings::DEFAULT, effects: Effects::DEFAULT };
        let frame = bayleaf_render::extract_with(&scene, CameraView::flat(DVec3::new(0.0, 4.0, 0.0), 10.0, 1.0), options, &mut NoAssets);
        let heights: Vec<f32> = sorted(frame.items.iter(), frame.camera.position).iter().map(|i| i.model.w_axis.y).collect();
        assert_eq!(heights.len(), 3);
        assert!(heights[0] > heights[1], "the row farther up first, though it is nearer the eye: {heights:?}");
        assert!(heights[2] < heights[1], "the top layer's cell last, though it is the farthest: {heights:?}");
    }
}

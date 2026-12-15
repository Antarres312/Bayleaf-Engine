//! The wireframe drawing modes ([`crate::DrawMode::Wireframe`], [`crate::DrawMode::LitWireframe`]):
//! the edges of every drawn shape's triangles as lines. Each mesh gets a line list of its own the
//! first time a wireframe frame draws it, three lines a triangle in the triangles' order, so an
//! item drawing part of a mesh draws the same part of its lines. Line lists are drawn by every GPU
//! and on the web, unlike polygons filled as lines.

use std::collections::{HashMap, HashSet};

use wgpu::util::DeviceExt;

use crate::extract::{DrawItem, Frame};
use crate::gpu::{DEPTH_FORMAT, HDR_FORMAT, INSTANCE_ATTRIBUTES, InstanceRaw, VERTEX_ATTRIBUTES, mesh_key};
use crate::mesh::Vertex;
use crate::path::{Drawn, Meshes};

/// The edges of `triangles` (three indices each) as a line list: for each triangle its three
/// edges, in order, so triangle `t`'s lines are entries `6t` to `6t + 6`.
pub fn edges(triangles: &[u32]) -> Vec<u32> {
    triangles.as_chunks::<3>().0.iter().flat_map(|t| [t[0], t[1], t[1], t[2], t[2], t[0]]).collect()
}

/// The lines of the part `range` of a mesh's triangle indices draws.
pub fn line_range(range: std::ops::Range<u32>) -> std::ops::Range<u32> {
    range.start.saturating_mul(2)..range.end.saturating_mul(2)
}

/// The wireframe pass: its pipeline and each mesh's lines.
pub(crate) struct Wires {
    pipeline: wgpu::RenderPipeline,
    /// Line indices by mesh key, with the model's version they were made from.
    lines: HashMap<u64, (wgpu::Buffer, u64)>,
}

impl Wires {
    pub fn new(device: &wgpu::Device, layout: &wgpu::PipelineLayout, samples: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf wire shader"),
            source: wgpu::ShaderSource::Wgsl(crate::gpu::with_common(include_str!("shaders/wire.wgsl")).into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bayleaf wireframe"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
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
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::LineList, cull_mode: None, ..wgpu::PrimitiveState::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState { count: samples, ..wgpu::MultisampleState::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, lines: HashMap::new() }
    }

    /// Makes the lines of the meshes the frame's shapes draw that have none yet (or whose model
    /// changed), and lets go of those no shape draws now. Nothing when the frame draws no lines.
    pub fn prepare(&mut self, device: &wgpu::Device, frame: &Frame) {
        if !frame.mode.wires() {
            self.lines.clear();
            return;
        }
        let mut used = HashSet::new();
        for item in frame.items.iter().filter(|i| wired(i)) {
            let key = mesh_key(item);
            used.insert(key);
            let version = item.mesh.as_ref().map_or(0, |m| m.version);
            if self.lines.get(&key).is_some_and(|(_, v)| *v == version) {
                continue;
            }
            let triangles = match &item.mesh {
                Some(mesh) => edges(&mesh.indices),
                None => edges(&crate::mesh::build(item.shape).indices),
            };
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bayleaf wire lines"),
                contents: bytemuck::cast_slice(&triangles),
                usage: wgpu::BufferUsages::INDEX,
            });
            self.lines.insert(key, (buffer, version));
        }
        self.lines.retain(|key, _| used.contains(key));
    }

    /// Draws the lines of `ordered` (the frame's items in their instances' order) into the scene
    /// pass, each with its own instance.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, frame: &Frame, meshes: &Meshes, ordered: &[&DrawItem], drawn: &mut Drawn) {
        if !frame.mode.wires() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        for (index, item) in ordered.iter().enumerate().filter(|(_, i)| wired(i)) {
            let (Some(mesh), Some((lines, _))) = (meshes.of(item), self.lines.get(&mesh_key(item))) else { continue };
            let range = line_range(crate::gpu::indices(item, mesh));
            let at = index as u32;
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(lines.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(range, 0, at..at + 1);
            drawn.0 += 1;
        }
    }
}

/// Whether an item's triangles are drawn as lines: shapes and sprites, not the glyphs of text.
fn wired(item: &DrawItem) -> bool {
    item.text.is_none()
}

#[cfg(test)]
mod tests {
    use super::{edges, line_range};

    #[test]
    fn each_triangle_gives_its_three_edges_where_its_part_of_the_lines_starts() {
        let triangles = [0, 1, 2, 2, 1, 3];
        let lines = edges(&triangles);
        assert_eq!(lines.len(), triangles.len() * 2);
        // The second triangle's part of the indices (3..6) is its three edges in the lines.
        let second = line_range(3..6);
        let part = &lines[second.start as usize..second.end as usize];
        let mut pairs: Vec<[u32; 2]> = part.chunks(2).map(|p| [p[0].min(p[1]), p[0].max(p[1])]).collect();
        pairs.sort_unstable();
        assert_eq!(pairs, [[1, 2], [1, 3], [2, 3]]);
    }
}

//! What a frame draws of Terrains and Scatters. A terrain's chunks are made once and again only
//! where brushes changed them; each frame draws those the camera sees, each at the level of detail
//! its size on screen calls for, with the splat material blending its layers. Scattered things are
//! kept in cells, and only cells within their fade distance and in view are drawn, each thing an
//! item sharing its layer's mesh, so the renderer draws them instanced.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat4, Quat, Vec3, Vec4};
use bayleaf_render::assets::MeshData;
use bayleaf_render::{AssetSource, CameraView, CompiledMaterial, DrawItem, Look, WHOLE_IMAGE};
use bayleaf_scene::components::Shape;
use bayleaf_scene::terrain::{Scatter, Terrain};

use crate::scatter::{Placed, Surface, mix, painted, scattered};
use crate::{Ground, HeightMap, mesh};

/// A terrain's height map as the session holds it: the map, and a number that changes whenever
/// the map is replaced as a whole (read again, or put back by undo).
#[derive(Clone, Copy, Debug)]
pub struct MapRef<'a> {
    pub map: &'a HeightMap,
    pub generation: u64,
}

/// World units along the side of the cells scattered things are kept in.
pub const CELL: f32 = 16.0;

/// Where a module's items go: the object placed in the frame's coordinates, the camera, the files
/// and the frame's items.
pub struct Out<'a> {
    pub world: Mat4,
    pub camera: &'a CameraView,
    pub assets: &'a mut dyn AssetSource,
    pub items: &'a mut Vec<DrawItem>,
}

/// What earlier frames made, by object: chunk meshes, splat materials and scattered places.
pub struct DrawCache {
    terrains: HashMap<StableId, TerrainEntry>,
    scatters: HashMap<StableId, ScatterEntry>,
    /// What a terrain without a height map file shows.
    flat: HeightMap,
}

impl Default for DrawCache {
    fn default() -> Self {
        Self { terrains: HashMap::new(), scatters: HashMap::new(), flat: HeightMap::flat_default() }
    }
}

struct TerrainEntry {
    /// The map's generation and the chunking the chunks were made for.
    key: (u64, u32, u32, [u32; 2], [u32; 2]),
    chunks: Vec<ChunkEntry>,
    material_key: String,
    material: Arc<CompiledMaterial>,
}

struct ChunkEntry {
    from: [u32; 2],
    to: [u32; 2],
    stamp: u64,
    mesh: Arc<MeshData>,
}

struct ScatterEntry {
    key: u64,
    /// The density-scattered things in cells, each with the box round them.
    cells: Vec<(Vec3, Vec3, Vec<Placed>)>,
}

/// A number naming `id`'s things in caches.
fn object_key(id: StableId) -> u64 {
    let v = id.as_u128();
    mix(&[v as u64, (v >> 64) as u64])
}

/// Whether the box from `min` to `max`, placed by `world`, is wholly outside the view.
fn outside(view_proj: Mat4, world: Mat4, min: Vec3, max: Vec3) -> bool {
    let clip = view_proj * world;
    let corners = (0..8).map(|i| {
        let p = Vec3::new(if i & 1 == 0 { min.x } else { max.x }, if i & 2 == 0 { min.y } else { max.y }, if i & 4 == 0 { min.z } else { max.z });
        clip * p.extend(1.0)
    });
    let corners: Vec<Vec4> = corners.collect();
    let all = |test: &dyn Fn(&Vec4) -> bool| corners.iter().all(test);
    all(&|c| c.x < -c.w) || all(&|c| c.x > c.w) || all(&|c| c.y < -c.w) || all(&|c| c.y > c.w) || all(&|c| c.z < 0.0) || all(&|c| c.z > c.w)
}

impl DrawCache {
    /// Forgets what was made for objects not in `keep`.
    pub fn retain(&mut self, keep: impl Fn(StableId) -> bool) {
        self.terrains.retain(|id, _| keep(*id));
        self.scatters.retain(|id, _| keep(*id));
    }

    /// Adds `terrain`'s chunks the camera sees to the frame; `map` is its height map (`None`: flat).
    pub fn terrain_items(&mut self, id: StableId, terrain: &Terrain, map: Option<MapRef>, out: &mut Out) {
        let Self { terrains, flat, .. } = self;
        let map = map.unwrap_or(MapRef { map: flat, generation: 0 });
        let (world, camera) = (out.world, out.camera);
        let ground = Ground::new(map.map, terrain);
        let size_bits = [terrain.size[0].to_bits(), terrain.size[1].to_bits()];
        let key = (map.generation, map.map.resolution(), terrain.chunk_cells, size_bits, [terrain.height.to_bits(), 0]);
        let material_key = format!("{:?}", terrain.layers);
        let entry = terrains.entry(id).or_insert_with(|| TerrainEntry {
            key,
            chunks: Vec::new(),
            material_key: String::new(),
            material: Arc::new(bayleaf_render::splat::splat_material(&terrain.layers)),
        });
        if entry.key != key || entry.chunks.is_empty() {
            entry.key = key;
            entry.chunks.clear();
            let spans = mesh::spans(map.map.resolution(), terrain.chunk_cells);
            for (cz, z) in spans.iter().enumerate() {
                for (cx, x) in spans.iter().enumerate() {
                    let (from, to) = ([x[0], z[0]], [x[1], z[1]]);
                    let chunk_id = mix(&[object_key(id), cx as u64, cz as u64, map.generation]) | 1;
                    let stamp = map.map.stamp_in(from, to);
                    entry.chunks.push(ChunkEntry { from, to, stamp, mesh: mesh::chunk(&ground, from, to, chunk_id, stamp) });
                }
            }
        }
        // Only the chunks brushes changed since are made again.
        for chunk in &mut entry.chunks {
            let stamp = map.map.stamp_in(chunk.from, chunk.to);
            if stamp != chunk.stamp {
                chunk.stamp = stamp;
                chunk.mesh = mesh::chunk(&ground, chunk.from, chunk.to, chunk.mesh.id, stamp);
            }
        }
        if entry.material_key != material_key {
            entry.material = Arc::new(bayleaf_render::splat::splat_material(&terrain.layers));
            entry.material_key = material_key;
        }
        let textures: Vec<_> = terrain.layers.iter().map(|l| if l.image.is_empty() { None } else { out.assets.image(&l.image) }).collect();
        let view_proj = camera.view_proj();
        for chunk in &entry.chunks {
            if outside(view_proj, world, Vec3::from(chunk.mesh.min), Vec3::from(chunk.mesh.max)) {
                continue;
            }
            out.items.push(DrawItem {
                object: id,
                shape: Shape::Cube,
                model: world,
                color: Vec4::ONE,
                metallic: 0.0,
                roughness: 1.0,
                unlit: false,
                material: Some(entry.material.clone()),
                mesh: Some(bayleaf_render::at_detail(chunk.mesh.clone(), world, camera)),
                textures: textures.clone(),
                part: None,
                additive: false,
                look: Look::PLAIN,
                uv_rect: WHOLE_IMAGE,
                skin: None,
                sprite: None,
                fade: None,
            });
        }
    }

    /// Adds the things `scatter` places that the camera sees, within their fade distance, to the
    /// frame. `ground` is the object's Terrain and its map, when it has one.
    pub fn scatter_items(&mut self, id: StableId, scatter: &Scatter, ground: Option<(&Terrain, Option<MapRef>)>, out: &mut Out) {
        let Self { scatters, flat, .. } = self;
        let (world, camera) = (out.world, out.camera);
        let (surface, generation) = match ground {
            Some((terrain, Some(map))) => (Surface::Terrain(Ground::new(map.map, terrain), terrain), mix(&[map.generation, map.map.edits()])),
            Some((terrain, None)) => (Surface::Terrain(Ground::new(flat, terrain), terrain), 0),
            None => (Surface::Flat(scatter.area), 0),
        };
        let terrain_key = ground.map_or(String::new(), |(t, _)| format!("{:?}{:?}{:?}", t.size, t.height.to_bits(), t.layers));
        let key = mix(&[generation, u64::from(scatter.seed), hash_text(&format!("{:?}{:?}{terrain_key}", scatter.layers, scatter.area))]);
        let entry = scatters.entry(id).or_insert_with(|| ScatterEntry { key: !key, cells: Vec::new() });
        if entry.key != key {
            entry.key = key;
            entry.cells = into_cells(scattered(scatter, &surface));
        }
        let models: Vec<Option<Arc<MeshData>>> = scatter.layers.iter().map(|l| if l.model.is_empty() { None } else { out.assets.model(&l.model) }).collect();
        let view_proj = camera.view_proj();
        let eye = camera.position;
        let scale = world.x_axis.truncate().length().max(world.y_axis.truncate().length()).max(world.z_axis.truncate().length());
        let draw = |placed: &Placed, items: &mut Vec<DrawItem>| {
            let Some(settings) = scatter.layers.get(placed.layer) else { return };
            let at = world.transform_point3(Vec3::from(placed.position));
            if at.distance(eye) > settings.fade[1] {
                return;
            }
            let model = models[placed.layer].clone();
            let (lo, hi) = model.as_ref().map_or((Vec3::splat(-0.5), Vec3::splat(0.5)), |m| (Vec3::from(m.min), Vec3::from(m.max)));
            let radius = lo.abs().max(hi.abs()).length() * placed.scale * scale;
            let clip = view_proj * at.extend(1.0);
            if clip.w < -radius
                || clip.x < -clip.w - radius * 2.0
                || clip.x > clip.w + radius * 2.0
                || clip.y < -clip.w - radius * 2.0
                || clip.y > clip.w + radius * 2.0
            {
                return;
            }
            let up = Vec3::from(placed.up).normalize_or(Vec3::Y);
            let rotation = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(placed.turn);
            // A shape stands on the ground rather than half in it.
            let lift = if model.is_none() { Vec3::Y * 0.5 } else { Vec3::ZERO };
            let local = Mat4::from_scale_rotation_translation(Vec3::splat(placed.scale), rotation, Vec3::from(placed.position)) * Mat4::from_translation(lift);
            let model_matrix = world * local;
            let mesh = model.map(|m| bayleaf_render::at_detail(m, model_matrix, camera));
            let item = DrawItem {
                object: id,
                shape: settings.shape,
                model: model_matrix,
                color: Vec4::from(settings.color),
                metallic: 0.0,
                roughness: 0.9,
                unlit: false,
                material: None,
                mesh: mesh.clone(),
                textures: Vec::new(),
                part: None,
                additive: false,
                look: Look::PLAIN,
                uv_rect: WHOLE_IMAGE,
                skin: None,
                sprite: None,
                fade: Some(settings.fade),
            };
            bayleaf_render::push_parts(items, item, mesh.as_ref());
        };
        for (min, max, placed) in &entry.cells {
            // The nearest point of the cell's box, for the farthest fade of its layers.
            let farthest = placed.iter().filter_map(|p| scatter.layers.get(p.layer)).map(|l| l.fade[1]).fold(0.0f32, f32::max);
            let centre = world.transform_point3((*min + *max) * 0.5);
            let half = (*max - *min).length() * 0.5 * scale;
            if centre.distance(eye) - half > farthest || outside(view_proj, world, *min - Vec3::splat(2.0), *max + Vec3::splat(2.0)) {
                continue;
            }
            for p in placed {
                draw(p, out.items);
            }
        }
        for p in &scatter.painted {
            if let Some(placed) = painted(p, scatter, Some(&surface)) {
                draw(&placed, out.items);
            }
        }
    }
}

fn hash_text(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// `placed` sorted into [`CELL`]-wide cells, each with the box round its things (a unit of their
/// size round each, enough for a shape and most small models).
fn into_cells(placed: Vec<Placed>) -> Vec<(Vec3, Vec3, Vec<Placed>)> {
    let mut cells: HashMap<(i64, i64), Vec<Placed>> = HashMap::new();
    for p in placed {
        let key = ((p.position[0] / CELL).floor() as i64, (p.position[2] / CELL).floor() as i64);
        cells.entry(key).or_default().push(p);
    }
    let mut out: Vec<_> = cells
        .into_iter()
        .map(|(key, placed)| {
            let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for p in &placed {
                let at = Vec3::from(p.position);
                min = min.min(at - Vec3::splat(p.scale));
                max = max.max(at + Vec3::splat(p.scale * 2.0));
            }
            (key, (min, max, placed))
        })
        .collect();
    // In a steady order, so frames list the same things the same way.
    out.sort_by_key(|(key, _)| *key);
    out.into_iter().map(|(_, cell)| cell).collect()
}

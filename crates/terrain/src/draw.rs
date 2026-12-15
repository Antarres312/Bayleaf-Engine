//! What a frame draws of Terrains and Scatters. A terrain's chunks are made once and again only
//! where brushes changed them; each frame draws those the camera sees, each at the level of detail
//! its size on screen calls for, with the splat material blending its layers (and their normal
//! maps, put together into one image). Scattered things are kept in cells, and only cells within
//! their fade distance and in view are drawn, each thing an item sharing its layer's mesh, so the
//! renderer draws them instanced; they sway as their layer's wind says, and past its card distance
//! each is a flat card turned to the camera instead of its model.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat4, Quat, Vec3, Vec4};
use bayleaf_render::assets::{Image, MeshData};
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

/// Most items one Scatter adds to a frame, each part of a model with several counted: the
/// renderer draws every item as an instance, and a buffer of them holds only so many.
pub const MAX_DRAWN: usize = crate::scatter::MAX_SCATTERED;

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
    /// Most items one Scatter adds to a frame ([`MAX_DRAWN`]).
    max_drawn: usize,
    /// Far cards' pictures made from models ([`crate::card`]), by the model's id and version.
    cards: HashMap<(u64, u64), Arc<Image>>,
}

impl Default for DrawCache {
    fn default() -> Self {
        Self { terrains: HashMap::new(), scatters: HashMap::new(), flat: HeightMap::flat_default(), max_drawn: MAX_DRAWN, cards: HashMap::new() }
    }
}

impl DrawCache {
    /// How many far cards' pictures have been made from models and are kept.
    pub fn card_pictures(&self) -> usize {
        self.cards.len()
    }
}

struct TerrainEntry {
    /// The map's generation and the chunking, size and height the chunks were made for.
    key: (u64, u32, u32, [u32; 2], [u32; 2]),
    chunks: Vec<ChunkEntry>,
    material_key: String,
    material: Arc<CompiledMaterial>,
    /// The layers' normal maps as one image, and the ids of the maps it was made from.
    normals: Option<(Vec<u64>, Arc<Image>)>,
}

struct ChunkEntry {
    from: [u32; 2],
    to: [u32; 2],
    stamp: u64,
    mesh: Arc<MeshData>,
}

struct ScatterEntry {
    key: u64,
    /// The density-scattered things in cells.
    cells: Vec<Cell>,
}

/// Scattered things kept together: the box round where they stand, and the largest of their sizes.
struct Cell {
    min: Vec3,
    max: Vec3,
    scale: f32,
    placed: Vec<Placed>,
}

/// A number naming `id`'s things in caches.
fn object_key(id: StableId) -> u64 {
    let v = id.as_u128();
    mix(&[v as u64, (v >> 64) as u64])
}

/// The id of chunk (`cx`, `cz`) of the object `key` names. It stays the same while the chunk is
/// made again (by brushes, another map, size or chunking), so the renderer's copy of the chunk is
/// written over rather than another one kept beside it; its version tells the copies apart.
fn chunk_id(key: u64, cx: usize, cz: usize) -> u64 {
    mix(&[key, cx as u64, cz as u64]) | 1
}

/// A chunk's version: what it was made from (the terrain's `key`) and the latest edit in it.
fn chunk_version(key: (u64, u32, u32, [u32; 2], [u32; 2]), stamp: u64) -> u64 {
    let (generation, resolution, cells, [w, d], [height, _]) = key;
    mix(&[generation, u64::from(resolution), u64::from(cells), u64::from(w), u64::from(d), u64::from(height), stamp])
}

/// How far from where it stands a scattered thing of size 1 reaches: round the model's box, or,
/// for a basic shape (`standing`) or a model that cannot be read, a unit cube standing on the
/// ground.
fn reach(model: Option<&MeshData>, standing: bool) -> f32 {
    let (lo, hi) = match model.filter(|_| !standing) {
        Some(m) => (Vec3::from(m.min), Vec3::from(m.max)),
        None => (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5)),
    };
    lo.abs().max(hi.abs()).length()
}

/// For each side of the view (left, right, bottom, top), the length of the normal of the plane
/// through it that `view_proj`'s rows give: a point is more than `r` outside the left side when
/// `clip.w + clip.x` is below `-r` times it, and likewise for the others.
fn side_scales(view_proj: Mat4) -> [f32; 4] {
    let (x, y, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(3));
    [w + x, w - x, w + y, w - y].map(|plane| plane.truncate().length())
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
            normals: None,
        });
        if entry.key != key || entry.chunks.is_empty() {
            entry.key = key;
            entry.chunks.clear();
            let spans = mesh::spans(map.map.resolution(), terrain.chunk_cells);
            for (cz, z) in spans.iter().enumerate() {
                for (cx, x) in spans.iter().enumerate() {
                    let (from, to) = ([x[0], z[0]], [x[1], z[1]]);
                    let stamp = map.map.stamp_in(from, to);
                    let mesh = mesh::chunk(&ground, from, to, chunk_id(object_key(id), cx, cz), chunk_version(key, stamp));
                    entry.chunks.push(ChunkEntry { from, to, stamp, mesh });
                }
            }
        }
        // Only the chunks brushes changed since are made again.
        for chunk in &mut entry.chunks {
            let stamp = map.map.stamp_in(chunk.from, chunk.to);
            if stamp != chunk.stamp {
                chunk.stamp = stamp;
                chunk.mesh = mesh::chunk(&ground, chunk.from, chunk.to, chunk.mesh.id, chunk_version(key, stamp));
            }
        }
        if entry.material_key != material_key {
            entry.material = Arc::new(bayleaf_render::splat::splat_material(&terrain.layers));
            entry.material_key = material_key;
        }
        let mut textures: Vec<_> = terrain.layers.iter().map(|l| if l.image.is_empty() { None } else { out.assets.image(&l.image) }).collect();
        // The layers' normal maps, in slot 4 as one image of four quarters.
        if terrain.layers.iter().any(|l| !l.normal.is_empty()) {
            let maps: Vec<Option<Arc<Image>>> = terrain.layers.iter().map(|l| if l.normal.is_empty() { None } else { out.assets.image(&l.normal) }).collect();
            let ids: Vec<u64> = maps.iter().map(|m| m.as_ref().map_or(0, |m| m.id)).collect();
            if entry.normals.as_ref().is_none_or(|(made_from, _)| *made_from != ids) {
                let borrowed: Vec<Option<&Image>> = maps.iter().map(|m| m.as_deref()).collect();
                let atlas = bayleaf_render::splat::normal_atlas(&borrowed, mix(&ids) ^ object_key(id));
                entry.normals = Some((ids, Arc::new(atlas)));
            }
            textures.resize(bayleaf_scene::terrain::MAX_LAYERS, None);
            textures.push(entry.normals.as_ref().map(|(_, atlas)| atlas.clone()));
        } else {
            entry.normals = None;
        }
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
                text: None,
            });
        }
    }

    /// Adds the things `scatter` places that the camera sees, within their fade distance, to the
    /// frame, at most [`MAX_DRAWN`] items (a model's parts each one). `ground` is the object's
    /// Terrain and its map, when it has one.
    pub fn scatter_items(&mut self, id: StableId, scatter: &Scatter, ground: Option<(&Terrain, Option<MapRef>)>, out: &mut Out) {
        let Self { scatters, flat, max_drawn, cards: pictures, .. } = self;
        let limit = out.items.len().saturating_add(*max_drawn);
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
        // A basic shape (its file, or the engine's own where the project lacks it), centred on its
        // origin, stands on the ground rather than half in it; so does what stands in for a model
        // that cannot be read.
        let standing: Vec<bool> = scatter.layers.iter().zip(&models).map(|(l, m)| m.is_none() || Shape::of_model(&l.model).is_some()).collect();
        let reaches: Vec<f32> = models.iter().zip(&standing).map(|(m, s)| reach(m.as_deref(), *s)).collect();
        let boxes: Vec<(Vec3, Vec3)> = models.iter().zip(&standing).map(|(m, s)| model_box(m.as_deref(), *s)).collect();
        // A card shows the layer's picture, or else pictures taken round its model, made once.
        let cards: Vec<Option<CardPicture>> = scatter
            .layers
            .iter()
            .zip(&models)
            .zip(standing.iter().zip(&boxes))
            .map(|((l, model), (standing, (lo, hi)))| {
                if l.card_distance <= 0.0 {
                    return None;
                }
                if !l.card_image.is_empty() {
                    return out.assets.image(&l.card_image).map(CardPicture::Given);
                }
                let model = model.as_ref()?;
                let made = pictures.entry((model.id, model.version)).or_insert_with(|| {
                    // A basic shape stands on the ground: its picture is of it lifted half a unit.
                    let source = if *standing {
                        let mut lifted = (**model).clone();
                        lifted.positions.iter_mut().for_each(|p| p[1] += 0.5);
                        std::borrow::Cow::Owned(lifted)
                    } else {
                        std::borrow::Cow::Borrowed(&**model)
                    };
                    Arc::new(crate::card::picture(mix(&[model.id, model.version, 0xca4d]), &source, *lo, *hi))
                });
                Some(CardPicture::Made(made.clone()))
            })
            .collect();
        let farthest_reach = reaches.iter().copied().fold(0.0f32, f32::max);
        let view_proj = camera.view_proj();
        let sides = side_scales(view_proj);
        let eye = camera.position;
        let scale = world.x_axis.truncate().length().max(world.y_axis.truncate().length()).max(world.z_axis.truncate().length());
        // Whether there is room for more: false once one would pass the limit, drawing nothing.
        let draw = |placed: &Placed, items: &mut Vec<DrawItem>| -> bool {
            let Some(settings) = scatter.layers.get(placed.layer) else { return true };
            let at = world.transform_point3(Vec3::from(placed.position));
            if at.distance(eye) > settings.fade[1] {
                return true;
            }
            let model = models[placed.layer].clone();
            // Outside a side of the view by more than the sphere round the thing, turned any way.
            let radius = reaches[placed.layer] * placed.scale * scale;
            let clip = view_proj * at.extend(1.0);
            let past = [clip.w + clip.x, clip.w - clip.x, clip.w + clip.y, clip.w - clip.y];
            if clip.w < -radius || past.iter().zip(sides).any(|(past, side)| *past < -radius * side) {
                return true;
            }
            let up = Vec3::from(placed.up).normalize_or(Vec3::Y);
            if settings.card_distance > 0.0 && at.distance(eye) >= settings.card_distance {
                if items.len() >= limit {
                    return false;
                }
                items.push(card(id, settings, placed, world, eye, boxes[placed.layer], cards[placed.layer].clone()));
                return true;
            }
            let rotation = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(placed.turn);
            let lift = if standing[placed.layer] { Vec3::Y * 0.5 } else { Vec3::ZERO };
            let local = Mat4::from_scale_rotation_translation(Vec3::splat(placed.scale), rotation, Vec3::from(placed.position)) * Mat4::from_translation(lift);
            let model_matrix = world * local;
            let mesh = model.map(|m| bayleaf_render::at_detail(m, model_matrix, camera));
            // `push_parts` adds an item for each of a model's parts.
            let pieces = mesh.as_ref().map_or(1, |m| m.parts.len().max(1));
            if items.len().saturating_add(pieces) > limit {
                return false;
            }
            let item = DrawItem {
                object: id,
                shape: Shape::of_model(&settings.model).unwrap_or_default(),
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
                look: Look { wind: settings.wind, ..Look::PLAIN },
                uv_rect: WHOLE_IMAGE,
                skin: None,
                sprite: None,
                fade: Some(settings.fade),
                text: None,
            };
            bayleaf_render::push_parts(items, item, mesh.as_ref());
            true
        };
        for cell in &entry.cells {
            // The nearest point of the cell's box, for the farthest fade of its layers.
            let farthest = cell.placed.iter().filter_map(|p| scatter.layers.get(p.layer)).map(|l| l.fade[1]).fold(0.0f32, f32::max);
            let centre = world.transform_point3((cell.min + cell.max) * 0.5);
            let half = (cell.max - cell.min).length() * 0.5 * scale;
            // The box round the things themselves: as far round where they stand as the largest
            // of them reaches.
            let round = Vec3::splat(farthest_reach * cell.scale);
            if centre.distance(eye) - half > farthest || outside(view_proj, world, cell.min - round, cell.max + round) {
                continue;
            }
            for p in &cell.placed {
                if !draw(p, out.items) {
                    return;
                }
            }
        }
        for i in 0..scatter.painted.len() {
            if let Some(placed) = painted(scatter, i, Some(&surface))
                && !draw(&placed, out.items)
            {
                return;
            }
        }
    }
}

/// The box round a scattered thing of size 1, where it stands: the model's, or for a basic shape
/// (`standing`) or a model that cannot be read, a unit cube standing on the ground.
fn model_box(model: Option<&MeshData>, standing: bool) -> (Vec3, Vec3) {
    match model.filter(|_| !standing) {
        Some(m) => (Vec3::from(m.min), Vec3::from(m.max)),
        None => (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5)),
    }
}

/// What a far card shows.
#[derive(Clone)]
enum CardPicture {
    /// The picture the layer names, whole.
    Given(Arc<Image>),
    /// Pictures taken round the model ([`crate::card::picture`]): the one from nearest the way
    /// the card is seen.
    Made(Arc<Image>),
}

/// A far scattered thing as a flat card: a quad as wide and tall as its box (`model_box`, at its
/// size), standing upright on the object's up axis over where the box's middle is, turned about
/// that axis to face `eye`; showing `picture` (its see-through parts left out) or the layer's colour.
fn card(
    id: StableId,
    settings: &bayleaf_scene::terrain::ScatterLayer,
    placed: &Placed,
    world: Mat4,
    eye: Vec3,
    (lo, hi): (Vec3, Vec3),
    picture: Option<CardPicture>,
) -> DrawItem {
    let size = (hi - lo) * placed.scale;
    let width = size.x.max(size.z).max(1e-3);
    let middle = Vec3::from(placed.position) + Vec3::Y * ((lo.y + hi.y) * 0.5 * placed.scale);
    // Facing the eye as seen in the object's own space, turned only about its up axis.
    let to_eye = world.inverse().transform_point3(eye) - middle;
    let turn = to_eye.x.atan2(to_eye.z);
    let turn = if turn.is_finite() { turn } else { 0.0 };
    let local = Mat4::from_scale_rotation_translation(Vec3::new(width, size.y.max(1e-3), 1.0), Quat::from_rotation_y(turn), middle);
    let (image, uv_rect) = match picture {
        Some(CardPicture::Given(image)) => (Some(image), WHOLE_IMAGE),
        Some(CardPicture::Made(image)) => (Some(image), crate::card::view_rect(crate::card::view_for(turn, placed.turn))),
        None => (None, WHOLE_IMAGE),
    };
    let alpha = image.as_ref().map(|_| bayleaf_render::assets::AlphaMode::Mask(0.5));
    DrawItem {
        object: id,
        shape: Shape::Quad,
        model: world * local,
        color: Vec4::from(settings.color),
        metallic: 0.0,
        roughness: 0.9,
        unlit: false,
        material: None,
        mesh: None,
        textures: vec![image],
        part: None,
        additive: false,
        look: Look { alpha, ..Look::PLAIN },
        uv_rect,
        skin: None,
        sprite: None,
        fade: Some(settings.fade),
        text: None,
    }
}

fn hash_text(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// `placed` sorted into [`CELL`]-wide cells, each with the box round where its things stand and
/// the largest of their sizes (how far round that the things reach depends on their models).
fn into_cells(placed: Vec<Placed>) -> Vec<Cell> {
    let mut cells: HashMap<(i64, i64), Vec<Placed>> = HashMap::new();
    for p in placed {
        let key = ((p.position[0] / CELL).floor() as i64, (p.position[2] / CELL).floor() as i64);
        cells.entry(key).or_default().push(p);
    }
    let mut out: Vec<_> = cells
        .into_iter()
        .map(|(key, placed)| {
            let (mut min, mut max, mut scale) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0.0f32);
            for p in &placed {
                let at = Vec3::from(p.position);
                (min, max, scale) = (min.min(at), max.max(at), scale.max(p.scale));
            }
            (key, Cell { min, max, scale, placed })
        })
        .collect();
    // In a steady order, so frames list the same things the same way.
    out.sort_by_key(|(key, _)| *key);
    out.into_iter().map(|(_, cell)| cell).collect()
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;

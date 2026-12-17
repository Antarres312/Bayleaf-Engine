//! What frames draw of Terrains and Scatters: chunk meshes the renderer can keep by id and
//! version, how many chunks and scattered things there can be, and culling that leaves nothing
//! out that the view still shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat4, Vec3, Vec4};
use bayleaf_render::assets::MeshData;
use bayleaf_render::{AssetSource, CameraView, CompiledMaterial, DrawItem, NoAssets};
use bayleaf_scene::components::Shape;
use bayleaf_scene::terrain::{Scatter, ScatterLayer, Terrain};

use super::{DrawCache, MapRef, Out};
use crate::brush::{Brush, Tool, apply};
use crate::scatter::{MAX_SCATTERED, Surface, scattered};
use crate::{Ground, HeightMap, mesh};

const ID: StableId = StableId::from_u128(0x7e44a1);

/// The chunk meshes a frame draws of `terrain` (seen whole from above), by id and version.
fn chunk_meshes(cache: &mut DrawCache, terrain: &Terrain, map: MapRef) -> Vec<Arc<MeshData>> {
    let camera = CameraView::look_at(Vec3::new(0.0, 400.0, 1.0), Vec3::ZERO, 60.0, 1.0);
    let mut items = Vec::new();
    let mut out = Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut NoAssets, items: &mut items };
    cache.terrain_items(ID, terrain, Some(map), &mut out);
    items.into_iter().filter_map(|i| i.mesh).collect()
}

#[test]
fn a_chunk_made_again_with_other_geometry_never_keeps_its_id_and_version() {
    let mut map = HeightMap::flat(65).unwrap();
    apply(&mut map, [64.0, 64.0], 16.0, &Brush { tool: Tool::Raise, radius: 20.0, strength: 4.0, falloff: 0.5 }, &[[0.0, 0.0]]);
    let mut cache = DrawCache::default();
    let base = Terrain { size: [64.0, 64.0], height: 16.0, chunk_cells: 16, ..Terrain::default() };
    let edits = [
        base.clone(),
        Terrain { size: [128.0, 96.0], ..base.clone() },
        Terrain { height: 40.0, ..base.clone() },
        Terrain { chunk_cells: 8, ..base.clone() },
        base,
    ];
    // What the renderer would hold: the geometry it was given for each id and version.
    let mut seen: HashMap<(u64, u64), Vec<[f32; 3]>> = HashMap::new();
    for terrain in &edits {
        let meshes = chunk_meshes(&mut cache, terrain, MapRef { map: &map, generation: 1 });
        assert!(!meshes.is_empty());
        for m in meshes {
            let earlier = seen.entry((m.id, m.version)).or_insert_with(|| m.positions.clone());
            assert!(*earlier == m.positions, "a chunk changed by {terrain:?} kept the id and version of its old geometry");
        }
    }
}

#[test]
fn a_new_map_generation_draws_its_chunks_under_the_ids_they_had() {
    let map = HeightMap::flat(65).unwrap();
    let mut cache = DrawCache::default();
    let terrain = Terrain { chunk_cells: 16, ..Terrain::default() };
    let ids = |meshes: Vec<Arc<MeshData>>| meshes.iter().map(|m| m.id).collect::<HashSet<u64>>();
    let first = ids(chunk_meshes(&mut cache, &terrain, MapRef { map: &map, generation: 1 }));
    // Undo, redo or reading the file again: the renderer writes over the chunks it has instead
    // of keeping another set beside them.
    for generation in 2..5 {
        let again = ids(chunk_meshes(&mut cache, &terrain, MapRef { map: &map, generation }));
        assert!(again.is_subset(&first), "generation {generation} drew chunks under new ids");
    }
}

#[test]
fn a_large_map_with_small_chunks_has_no_more_chunks_than_with_the_default_ones() {
    let largest = crate::RESOLUTION.1;
    let smallest = mesh::spans(largest, bayleaf_scene::terrain::CHUNK_CELLS.0);
    assert!(smallest.len() <= mesh::spans(largest, Terrain::default().chunk_cells).len(), "{} chunks a side", smallest.len());
    assert_eq!(smallest.first().map(|s| s[0]), Some(0));
    assert_eq!(smallest.last().map(|s| s[1]), Some(largest - 1));
    assert!(smallest.windows(2).all(|w| w[0][1] == w[1][0]));
    // A small map keeps the chunks it asks for.
    assert!(mesh::spans(65, 4).len() > mesh::spans(65, 32).len());
}

#[test]
fn the_layers_of_a_scatter_together_place_no_more_than_the_most() {
    let layer = |name: &str| ScatterLayer { density: 10_000.0, ..ScatterLayer::new(name, &Shape::Cube.model(), [1.0; 4]) };
    let scatter = Scatter { layers: vec![layer("A"), layer("B"), layer("C")], area: [600.0, 600.0], seed: 3, ..Scatter::default() };
    let placed = scattered(&scatter, &Surface::Flat(scatter.area));
    assert!(placed.len() <= MAX_SCATTERED, "{} placed", placed.len());
    // Every layer keeps its share.
    let counts: Vec<usize> = (0..3).map(|l| placed.iter().filter(|p| p.layer == l).count()).collect();
    assert!(counts.iter().all(|c| *c * 2 > placed.len() / 3), "layers placed {counts:?}");
}

/// Whether some point of the box from `min` to `max` shows in the view.
fn partly_in_view(view_proj: Mat4, min: Vec3, max: Vec3) -> bool {
    const STEPS: usize = 8;
    let at = |i: usize| i as f32 / STEPS as f32;
    (0..=STEPS).any(|i| {
        (0..=STEPS).any(|j| {
            (0..=STEPS).any(|k| {
                let p = min + (max - min) * Vec3::new(at(i), at(j), at(k));
                let c: Vec4 = view_proj * p.extend(1.0);
                c.w > 0.0 && c.x.abs() <= c.w && c.y.abs() <= c.w && (0.0..=c.w).contains(&c.z)
            })
        })
    })
}

/// Where the things a frame draws are placed.
fn drawn_at(items: &[DrawItem]) -> Vec<Vec3> {
    items.iter().map(|i| i.model.w_axis.truncate()).collect()
}

fn is_drawn(drawn: &[Vec3], at: Vec3) -> bool {
    drawn.iter().any(|d| d.distance(at) < 1e-3)
}

#[test]
fn a_scattered_shape_partly_on_screen_is_drawn_with_a_narrow_lens() {
    let size = 4.0;
    let layer = ScatterLayer { density: 0.0, scale: [size, size], fade: [1000.0, 1000.0], ..ScatterLayer::new("Boxes", &Shape::Cube.model(), [1.0; 4]) };
    let mut scatter = Scatter { layers: vec![layer], area: [1.0, 1.0], seed: 1, ..Scatter::default() };
    // Across the left and right edges at mid height, and across the bottom and top in the middle.
    for n in 0..=400 {
        let t = -20.0 + n as f32 * 0.1;
        scatter.painted.push([0.0, t, -size * 0.5, 0.0, 0.0, size]);
        scatter.painted.push([0.0, 0.0, t, 0.0, 0.0, size]);
    }
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, 40.0, 1.0);
    let mut items = Vec::new();
    let mut cache = DrawCache::default();
    cache.scatter_items(ID, &scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut NoAssets, items: &mut items });
    let drawn = drawn_at(&items);
    let view_proj = camera.view_proj();
    let mut showing = 0;
    for p in &scatter.painted {
        // A shape stands on the ground: its cube is lifted by half its size.
        let base = Vec3::new(p[1], p[2], p[3]);
        let half = Vec3::new(size * 0.5, 0.0, size * 0.5);
        if partly_in_view(view_proj, base - half, base + half + Vec3::Y * size) {
            showing += 1;
            assert!(is_drawn(&drawn, base + Vec3::Y * size * 0.5), "a box standing at {base} shows but was not drawn");
        }
    }
    assert!(showing > 0 && showing < scatter.painted.len(), "the boxes should cross the edges of the view");
}

/// Files with one tall model, a tree eight units high standing on its origin.
struct Trees(Arc<MeshData>);

impl AssetSource for Trees {
    fn material(&mut self, _path: &str) -> Option<Arc<CompiledMaterial>> {
        None
    }
    fn image(&mut self, _path: &str) -> Option<Arc<bayleaf_render::assets::Image>> {
        None
    }
    fn model(&mut self, _path: &str) -> Option<Arc<MeshData>> {
        Some(self.0.clone())
    }
    fn model_node(&mut self, _path: &str, _node: &str) -> Option<Arc<MeshData>> {
        Some(self.0.clone())
    }
}

#[test]
fn a_scatters_items_are_capped_counting_each_part_of_its_model() {
    const PARTS: usize = 4;
    let map = HeightMap::flat(3).unwrap();
    let ground = Ground { map: &map, size: [1.0, 1.0], height: 1.0 };
    let shape = mesh::chunk_mesh(&ground, [0, 0], [2, 2], 1, 99, 0);
    let third = shape.indices.len() as u32 / 3;
    let parts = (0..PARTS as u32).map(|i| bayleaf_render::assets::MeshPart { first: 0, count: third.min(3 * (i + 1)), material: None }).collect();
    let model = MeshData { parts, ..shape };
    let layer = ScatterLayer { density: 0.0, fade: [1000.0, 1000.0], ..ScatterLayer::new("Rocks", "rock.glb", [1.0; 4]) };
    let mut scatter = Scatter { layers: vec![layer], area: [16.0, 16.0], seed: 2, ..Scatter::default() };
    for i in 0..60 {
        scatter.painted.push([0.0, (i % 8) as f32 - 4.0, 0.0, (i / 8) as f32 - 4.0, 0.0, 0.2]);
    }
    let camera = CameraView::look_at(Vec3::new(0.0, 40.0, 1.0), Vec3::ZERO, 60.0, 1.0);
    let mut cache = DrawCache { max_drawn: 100, ..DrawCache::default() };
    let mut assets = Trees(Arc::new(model));
    let mut items = Vec::new();
    assert!(scatter.painted.len() * PARTS > 100, "the test should ask for more than the cap");
    // Two Scatters: what is already in the frame does not count toward the next one's share.
    for (n, id) in [ID, StableId::from_u128(0x7e44a2)].into_iter().enumerate() {
        let before = items.len();
        cache.scatter_items(id, &scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut assets, items: &mut items });
        let added = items.len() - before;
        assert!(added <= 100, "scatter {n}: {added} items for a cap of 100");
        assert!(added > 100 - PARTS, "scatter {n}: the cap is filled, {added} items");
    }
}

#[test]
fn tall_scattered_models_whose_tops_show_are_drawn() {
    let map = HeightMap::flat(3).unwrap();
    let ground = Ground { map: &map, size: [1.0, 1.0], height: 1.0 };
    let tree = MeshData { min: [-0.5, 0.0, -0.5], max: [0.5, 8.0, 0.5], ..mesh::chunk_mesh(&ground, [0, 0], [2, 2], 1, 99, 0) };
    let layer = ScatterLayer { density: 5.0, scale: [1.0, 1.0], fade: [1000.0, 1000.0], ..ScatterLayer::new("Trees", "tree.glb", [1.0; 4]) };
    let scatter = Scatter { layers: vec![layer], area: [32.0, 32.0], seed: 5, ..Scatter::default() };
    // Looking up, so the trees' feet are below the view and only their upper parts show.
    let eye = Vec3::new(0.0, 2.0, 40.0);
    let camera = CameraView::look_at(eye, eye + Vec3::new(0.0, 0.5, -0.866), 40.0, 1.0);
    let mut items = Vec::new();
    let mut cache = DrawCache::default();
    cache.scatter_items(ID, &scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut Trees(Arc::new(tree)), items: &mut items });
    let drawn = drawn_at(&items);
    let view_proj = camera.view_proj();
    let mut showing = 0;
    for p in scattered(&scatter, &Surface::Flat(scatter.area)) {
        let base = Vec3::from(p.position);
        assert!(!partly_in_view(view_proj, base, base), "a tree's foot at {base} shows; the view should look over them");
        if partly_in_view(view_proj, base - Vec3::new(0.5, 0.0, 0.5), base + Vec3::new(0.5, 8.0, 0.5)) {
            showing += 1;
            assert!(is_drawn(&drawn, base), "the top of a tree at {base} shows but it was not drawn");
        }
    }
    assert!(showing > 0, "no tree shows; the test sees nothing");
}

#[test]
fn a_basic_shape_stands_on_the_ground_from_its_file_or_the_engine_s_own_copy() {
    let layer = ScatterLayer { density: 0.0, fade: [1000.0, 1000.0], ..ScatterLayer::new("Rocks", &Shape::Sphere.model(), [1.0; 4]) };
    let scatter = Scatter { layers: vec![layer], area: [1.0, 1.0], seed: 1, painted: vec![[0.0, 2.0, 0.0, -1.0, 0.0, 2.0]], painted_up: Vec::new() };
    let camera = CameraView::look_at(Vec3::new(0.0, 5.0, 20.0), Vec3::ZERO, 40.0, 1.0);
    // Lifted by half its size of 2.
    let stands = Vec3::new(2.0, 1.0, -1.0);
    // The project's file for the shape, then none (the engine's own sphere stands in).
    let mut file = Trees(bayleaf_render::assets::shapes::mesh("Sphere").unwrap());
    for assets in [&mut file as &mut dyn AssetSource, &mut NoAssets] {
        let mut items = Vec::new();
        DrawCache::default().scatter_items(ID, &scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets, items: &mut items });
        assert_eq!(items.len(), 1);
        assert!(items[0].model.w_axis.truncate().distance(stands) < 1e-4, "{:?}", items[0].model.w_axis);
        assert_eq!(items[0].shape, Shape::Sphere);
    }
}

#[test]
fn far_things_are_flat_cards_facing_the_camera_and_near_ones_sway_as_their_layer_says() {
    let layer =
        ScatterLayer { density: 0.0, fade: [1000.0, 1000.0], wind: 0.4, card_distance: 30.0, ..ScatterLayer::new("Trees", &Shape::Cube.model(), [1.0; 4]) };
    // One near the camera and one past the card distance, both in view.
    let scatter = Scatter {
        layers: vec![layer],
        area: [1.0, 1.0],
        seed: 1,
        painted: vec![[0.0, 0.0, 0.0, 10.0, 0.0, 2.0], [0.0, 0.0, 0.0, -40.0, 0.0, 2.0]],
        painted_up: Vec::new(),
    };
    let eye = Vec3::new(0.0, 3.0, 25.0);
    let camera = CameraView::look_at(eye, Vec3::new(0.0, 0.0, -10.0), 60.0, 1.0);
    let mut items = Vec::new();
    DrawCache::default().scatter_items(ID, &scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut NoAssets, items: &mut items });
    assert_eq!(items.len(), 2);
    let near = items.iter().find(|i| i.model.w_axis.z > 0.0).unwrap();
    let far = items.iter().find(|i| i.model.w_axis.z < 0.0).unwrap();
    assert_eq!(near.shape, Shape::Cube);
    assert!(near.look.wind > 0.0, "the model sways");
    assert_eq!(far.shape, Shape::Quad, "past the card distance it is a card");
    // The card's face (the quad's +Z) turns toward the camera, and it is as tall as the thing.
    let facing = far.model.transform_vector3(Vec3::Z).normalize();
    let to_eye = (eye - far.model.w_axis.truncate()).normalize();
    assert!(facing.dot(Vec3::new(to_eye.x, 0.0, to_eye.z).normalize()) > 0.99, "the card faces {facing}, the eye is toward {to_eye}");
    assert!((far.model.transform_vector3(Vec3::Y).length() - 2.0).abs() < 1e-3);
    // Without a card distance the far one keeps its model.
    let mut whole = scatter.clone();
    whole.layers[0].card_distance = 0.0;
    let mut items = Vec::new();
    DrawCache::default().scatter_items(ID, &whole, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut NoAssets, items: &mut items });
    assert!(items.iter().all(|i| i.shape == Shape::Cube));
}

/// Gives every image asked for as a small picture of its own.
struct Pictures;

impl AssetSource for Pictures {
    fn material(&mut self, _path: &str) -> Option<Arc<CompiledMaterial>> {
        None
    }
    fn image(&mut self, path: &str) -> Option<Arc<bayleaf_render::assets::Image>> {
        let id = path.len() as u64 * 2 + 1;
        Some(Arc::new(bayleaf_render::assets::Image::new(id, 2, 2, vec![200; 16])))
    }
    fn model(&mut self, _path: &str) -> Option<Arc<MeshData>> {
        None
    }
    fn model_node(&mut self, _path: &str, _node: &str) -> Option<Arc<MeshData>> {
        None
    }
}

#[test]
fn a_terrain_with_normal_maps_gives_its_chunks_their_image_in_the_fifth_slot() {
    let map = HeightMap::flat(17).unwrap();
    let mut terrain = Terrain { chunk_cells: 16, ..Terrain::default() };
    let camera = CameraView::look_at(Vec3::new(0.0, 100.0, 1.0), Vec3::ZERO, 60.0, 1.0);
    let draw = |terrain: &Terrain| {
        let mut items = Vec::new();
        let mut out = Out { world: Mat4::IDENTITY, camera: &camera, assets: &mut Pictures, items: &mut items };
        DrawCache::default().terrain_items(ID, terrain, Some(MapRef { map: &map, generation: 1 }), &mut out);
        items
    };
    assert!(draw(&terrain).iter().all(|i| i.textures.len() <= bayleaf_scene::terrain::MAX_LAYERS), "no normal maps, no fifth image");
    terrain.layers[1].normal = "rock-normal.png".to_owned();
    let items = draw(&terrain);
    assert!(!items.is_empty());
    for item in &items {
        let atlas = item.textures.get(4).cloned().flatten().expect("the normal maps' image in slot 4");
        assert!(atlas.data, "read as numbers, not colours");
        assert!(item.material.as_ref().is_some_and(|m| m.surface.contains("SPLAT_NORMALS")));
    }
}

/// A flat plate facing +Z, 1 wide and 2 tall, standing on y 0 (a model, not a basic shape).
fn plate() -> Arc<MeshData> {
    let mut quad = (*bayleaf_render::assets::shapes::mesh("Quad").unwrap()).clone();
    quad.positions.iter_mut().for_each(|p| p[1] = p[1] * 2.0 + 1.0);
    quad.min = [-0.5, 0.0, 0.0];
    quad.max = [0.5, 2.0, 0.0];
    quad.id = 4242;
    Arc::new(quad)
}

/// How many of the picture's pixels in view `view` show something.
fn covered(image: &bayleaf_render::assets::Image, view: u32) -> usize {
    let side = crate::card::SIDE as usize;
    (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .filter(|(x, y)| image.rgba[((y * image.width as usize) + view as usize * side + x) * 4 + 3] > 0)
        .count()
}

#[test]
fn pictures_taken_round_a_model_show_it_from_each_side() {
    let model = plate();
    let image = crate::card::picture(7, &model, Vec3::new(-0.5, 0.0, 0.0), Vec3::new(0.5, 2.0, 0.0));
    assert_eq!((image.width, image.height), (crate::card::SIDE * crate::card::VIEWS, crate::card::SIDE));
    let all = (crate::card::SIDE * crate::card::SIDE) as usize;
    // Face on (from +Z and from -Z) the plate fills its picture; edge on (from +X) it is a line.
    for view in [0, crate::card::VIEWS / 2] {
        assert!(covered(&image, view) > all * 9 / 10, "view {view}: {}", covered(&image, view));
    }
    assert!(covered(&image, crate::card::VIEWS / 4) < all / 10);
    // Seen at a slant it is narrower than face on.
    assert!(covered(&image, 1) < covered(&image, 0));
    // The views follow the way the thing is seen, turned with it.
    use crate::card::view_for;
    assert_eq!(view_for(0.0, 0.0), 0);
    assert_eq!(view_for(std::f32::consts::FRAC_PI_2, 0.0), crate::card::VIEWS / 4);
    assert_eq!(view_for(0.0, std::f32::consts::FRAC_PI_2), crate::card::VIEWS * 3 / 4);
    assert_eq!(view_for(f32::NAN, 0.0), 0);
}

#[test]
fn a_far_card_without_a_picture_shows_pictures_taken_round_its_model_made_once() {
    let layer = ScatterLayer { density: 0.0, fade: [1000.0, 1000.0], card_distance: 30.0, ..ScatterLayer::new("Trees", "models/plate.glb", [1.0; 4]) };
    let scatter = Scatter { layers: vec![layer], area: [1.0, 1.0], seed: 1, painted: vec![[0.0, 0.0, 0.0, -40.0, 0.0, 1.0]], painted_up: Vec::new() };
    let camera = CameraView::look_at(Vec3::new(0.0, 3.0, 25.0), Vec3::new(0.0, 0.0, -10.0), 60.0, 1.0);
    let mut cache = DrawCache::default();
    let mut assets = Trees(plate());
    let draw = |cache: &mut DrawCache, scatter: &Scatter, assets: &mut dyn AssetSource| {
        let mut items = Vec::new();
        cache.scatter_items(ID, scatter, None, &mut Out { world: Mat4::IDENTITY, camera: &camera, assets, items: &mut items });
        items
    };
    let first = draw(&mut cache, &scatter, &mut assets);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].shape, Shape::Quad);
    let picture = first[0].textures[0].clone().expect("a picture of the model");
    assert_eq!(picture.width, crate::card::SIDE * crate::card::VIEWS);
    // Seen from the front (+Z) it shows the front picture, a part of the image.
    assert_eq!(first[0].uv_rect, crate::card::view_rect(0));
    // Drawn again, the same picture: made once.
    let again = draw(&mut cache, &scatter, &mut assets);
    assert!(Arc::ptr_eq(&picture, again[0].textures[0].as_ref().unwrap()));
    assert_eq!(cache.card_pictures(), 1);
    // A picture the layer names is shown whole instead.
    let mut given = scatter.clone();
    given.layers[0].card_image = "card.png".to_owned();
    let named = draw(&mut cache, &given, &mut Pictures);
    assert_eq!(named[0].uv_rect, bayleaf_render::WHOLE_IMAGE);
    assert_eq!(named[0].textures[0].as_ref().map(|i| i.width), Some(2));
}

use bayleaf_scene::terrain::{Scatter, ScatterLayer, Terrain};

use crate::brush::{Brush, Tool, apply};
use crate::scatter::{Surface, erase, paint, scattered};
use crate::{Ground, HeightMap, mesh};

const SIZE: [f32; 2] = [64.0, 64.0];
const HEIGHT: f32 = 16.0;

fn brush(tool: Tool, strength: f32) -> Brush {
    Brush { tool, radius: 8.0, strength, falloff: 0.5 }
}

fn distance_of(map: &HeightMap, k: usize, at: [f32; 2]) -> f32 {
    let n = map.resolution();
    let ground = Ground { map, size: SIZE, height: HEIGHT };
    let p = ground.position(k as u32 % n, k as u32 / n);
    ((p[0] - at[0]).powi(2) + (p[2] - at[1]).powi(2)).sqrt()
}

#[test]
fn raising_lifts_heights_inside_the_radius_and_nothing_outside_it() {
    let mut map = HeightMap::flat(65).unwrap();
    let at = [5.0, -3.0];
    let changed = apply(&mut map, SIZE, HEIGHT, &brush(Tool::Raise, 2.0), &[at]);
    assert!(changed > 0);
    for (k, h) in map.heights().iter().enumerate() {
        let d = distance_of(&map, k, at);
        if d > 8.0 {
            assert_eq!(*h, 0.0, "a sample {d} away, past the radius, moved");
        } else if d < 3.0 {
            assert!(*h > 0.0, "a sample {d} away, inside the hard part, stayed down");
        }
    }
    // The middle rose further than the soft edge.
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    assert!(ground.height_at(at[0], at[1]) > ground.height_at(at[0] + 7.0, at[1]));
}

#[test]
fn lowering_undoes_raising_and_heights_stay_within_the_terrain() {
    let mut map = HeightMap::flat(33).unwrap();
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Raise, 100.0), &[[0.0, 0.0]]);
    assert!(map.heights().iter().all(|h| (0.0..=1.0).contains(h)), "raised past the top");
    assert!(map.heights().contains(&1.0));
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Lower, 100.0), &[[0.0, 0.0]]);
    assert!(map.heights().iter().all(|h| *h == 0.0));
}

#[test]
fn smoothing_and_flattening_pull_heights_together() {
    let mut map = HeightMap::flat(65).unwrap();
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Raise, radius: 0.5, strength: 4.0, falloff: 0.0 }, &[[0.0, 0.0]]);
    let peak = |m: &HeightMap| m.heights().iter().copied().fold(0.0f32, f32::max);
    let before = peak(&map);
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Smooth, 1.0), &[[0.0, 0.0]]);
    assert!(peak(&map) < before, "smoothing left the peak as high");
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Flatten(8.0), radius: 30.0, strength: 1.0, falloff: 0.0 }, &[[0.0, 0.0]]);
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    assert!((ground.height_at(0.0, 0.0) - 8.0).abs() < 1e-3);
    assert!((ground.height_at(10.0, -10.0) - 8.0).abs() < 1e-3);
}

#[test]
fn painting_keeps_each_samples_weights_adding_up_to_one() {
    let mut map = HeightMap::flat(33).unwrap();
    let strokes = [(Tool::Paint(1), 0.7), (Tool::Paint(2), 0.3), (Tool::Paint(3), 1.0), (Tool::Paint(1), 0.05)];
    for (n, (tool, strength)) in strokes.into_iter().enumerate() {
        apply(&mut map, SIZE, HEIGHT, &brush(tool, strength), &[[n as f32 * 3.0, 1.0], [n as f32 * -2.0, 4.0]]);
    }
    for w in map.weights() {
        let sum: f32 = w.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5, "weights {w:?} add up to {sum}");
        assert!(w.iter().all(|v| (0.0..=1.0).contains(v)));
    }
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    // Mostly the last full-strength stroke's layer where it was; untouched far away.
    assert!(ground.weights_at(6.0, 1.0)[3] > 0.9);
    assert!(ground.weights_at(-30.0, -30.0)[0] > 0.999);
}

#[test]
fn a_map_reads_back_as_written_and_broken_files_are_refused() {
    let mut map = HeightMap::flat(17).unwrap();
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Raise, 3.0), &[[1.0, 2.0]]);
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Paint(2), 0.5), &[[1.0, 2.0]]);
    let bytes = map.to_bytes();
    assert_eq!(HeightMap::from_bytes(&bytes).unwrap(), map);
    assert!(HeightMap::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(HeightMap::from_bytes(&longer).is_err());
    let mut newer = bytes.clone();
    newer[4] = crate::VERSION as u8 + 1;
    assert!(HeightMap::from_bytes(&newer).unwrap_err().contains("version"));
    let mut tall = bytes;
    tall[16..20].copy_from_slice(&2.0f32.to_le_bytes());
    assert!(HeightMap::from_bytes(&tall).is_err());
}

#[test]
fn hostile_files_are_refused_without_panicking() {
    let mut huge = b"BTRN".to_vec();
    for word in [1u32, u32::MAX, 4] {
        huge.extend_from_slice(&word.to_le_bytes());
    }
    let mut nan = HeightMap::flat(2).unwrap().to_bytes();
    nan[16..20].copy_from_slice(&f32::NAN.to_le_bytes());
    for bytes in [Vec::new(), b"BTRN".to_vec(), huge, nan, vec![0xff; 64]] {
        assert!(HeightMap::from_bytes(&bytes).is_err());
    }
}

#[test]
fn chunks_cover_the_map_and_meet_without_gaps() {
    let mut map = HeightMap::flat(41).unwrap();
    apply(&mut map, SIZE, HEIGHT, &brush(Tool::Raise, 5.0), &[[3.0, 3.0]]);
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    let spans = mesh::spans(41, 16);
    assert_eq!(spans.first().map(|s| s[0]), Some(0));
    assert_eq!(spans.last().map(|s| s[1]), Some(40));
    assert!(spans.windows(2).all(|w| w[0][1] == w[1][0]), "chunks {spans:?} do not share their edges");
    // Neighbours put the same vertex at their shared edge.
    let a = mesh::chunk_mesh(&ground, [0, 0], [16, 16], 1, 1, 0);
    let b = mesh::chunk_mesh(&ground, [16, 0], [32, 16], 1, 3, 0);
    let edge = |m: &bayleaf_render::assets::MeshData, x: f32| m.positions.iter().filter(|p| (p[0] - x).abs() < 1e-4 && p[1] > -1.0).count();
    let shared = ground.position(16, 0)[0];
    assert_eq!(edge(&a, shared), edge(&b, shared));
    // Simpler copies have fewer vertices, and the same corners.
    let chunk = mesh::chunk(&ground, [0, 0], [16, 16], 1, 0);
    assert!(!chunk.levels.is_empty());
    assert!(chunk.levels.iter().all(|l| l.positions.len() < chunk.positions.len()));
    assert!(chunk.levels.iter().all(|l| l.positions.contains(&ground.position(16, 16))));
}

#[test]
fn edits_mark_only_the_blocks_they_touch() {
    let mut map = HeightMap::flat(129).unwrap();
    apply(&mut map, [128.0, 128.0], HEIGHT, &Brush { tool: Tool::Raise, radius: 3.0, strength: 1.0, falloff: 0.0 }, &[[-60.0, -60.0]]);
    assert!(map.stamp_in([0, 0], [16, 16]) > 0);
    assert_eq!(map.stamp_in([64, 64], [128, 128]), 0);
}

#[test]
fn a_ray_finds_the_surface_and_misses_past_it() {
    let mut map = HeightMap::flat(65).unwrap();
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Raise, radius: 10.0, strength: 6.0, falloff: 0.0 }, &[[0.0, 0.0]]);
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    let hit = ground.raycast([0.0, 50.0, 0.0], [0.0, -1.0, 0.0], 100.0).unwrap();
    assert!((hit[1] - 6.0).abs() < 1e-2, "hit at {hit:?}");
    let slanted = ground.raycast([-40.0, 30.0, 0.0], [1.0, -0.5, 0.0], 200.0).unwrap();
    assert!((slanted[1] - ground.height_at(slanted[0], slanted[2])).abs() < 1e-2);
    assert!(ground.raycast([100.0, 50.0, 0.0], [0.0, -1.0, 0.0], 100.0).is_none());
    assert!(ground.raycast([0.0, 50.0, 0.0], [0.0, 1.0, 0.0], 100.0).is_none());
}

fn grass(density: f32) -> Scatter {
    let mut layer = ScatterLayer::new("Grass", &bayleaf_scene::components::Shape::Cube.model(), [0.2, 0.6, 0.2, 1.0]);
    layer.density = density;
    Scatter { layers: vec![layer], area: [40.0, 20.0], seed: 7, painted: Vec::new() }
}

#[test]
fn density_scattering_places_about_as_many_as_asked_the_same_each_time() {
    let scatter = grass(25.0);
    let placed = scattered(&scatter, &Surface::Flat(scatter.area));
    // 800 square units at 25 a hundred.
    assert!((150..=250).contains(&placed.len()), "{} placed", placed.len());
    assert!(placed.iter().all(|p| p.position[0].abs() <= 20.0 && p.position[2].abs() <= 10.0));
    assert_eq!(placed, scattered(&scatter, &Surface::Flat(scatter.area)));
    let other = Scatter { seed: 8, ..scatter.clone() };
    assert_ne!(placed, scattered(&other, &Surface::Flat(other.area)));
}

#[test]
fn scattering_over_a_terrain_stands_on_it_and_keeps_off_steep_ground_and_unpainted_layers() {
    let mut map = HeightMap::flat(65).unwrap();
    // A steep pillar in one corner, and the second layer painted in another.
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Raise, radius: 6.0, strength: 16.0, falloff: 0.6 }, &[[20.0, 20.0]]);
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Paint(1), radius: 10.0, strength: 1.0, falloff: 0.0 }, &[[-20.0, -20.0]]);
    let terrain = Terrain { size: SIZE, height: HEIGHT, ..Terrain::default() };
    let ground = Ground::new(&map, &terrain);
    let mut scatter = grass(20.0);
    scatter.layers[0].max_slope = 20.0;
    let surface = Surface::Terrain(ground, &terrain);
    let placed = scattered(&scatter, &surface);
    assert!(!placed.is_empty());
    for p in &placed {
        assert!((p.position[1] - ground.height_at(p.position[0], p.position[2])).abs() < 1e-4);
        assert!(ground.normal_at(p.position[0], p.position[2])[1] >= 20f32.to_radians().cos() - 1e-3);
    }
    scatter.layers[0].on_layer = "Rock".to_owned();
    let on_rock = scattered(&scatter, &surface);
    assert!(!on_rock.is_empty());
    assert!(on_rock.iter().all(|p| ground.weights_at(p.position[0], p.position[2])[1] > 0.0));
}

#[test]
fn painting_places_things_within_the_brush_and_erasing_takes_them_away() {
    let mut scatter = grass(0.0);
    let placed = paint(&mut scatter, Some(&Surface::Flat([1000.0, 1000.0])), 0, &[[3.0, 2.0, -4.0]], 5.0, 30, 1);
    assert_eq!(placed, 30);
    assert!(scatter.painted.iter().all(|p| ((p[1] - 3.0).powi(2) + (p[3] + 4.0).powi(2)).sqrt() <= 5.0 + 1e-4));
    assert!(scatter.painted.iter().all(|p| p[2] == 0.0));
    let gone = erase(&mut scatter, Some(0), &[[3.0, 0.0, -4.0]], 2.0);
    assert!(gone > 0 && gone < 30);
    assert!(scatter.painted.iter().all(|p| ((p[1] - 3.0).powi(2) + (p[3] + 4.0).powi(2)).sqrt() > 2.0));
    assert_eq!(erase(&mut scatter, None, &[[3.0, 0.0, -4.0]], 10.0), 30 - gone);
}

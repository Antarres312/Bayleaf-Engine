//! Holes cut into a map, older map files, and heights read from pictures.

use bayleaf_scene::terrain::Terrain;

use crate::brush::{Brush, Tool, apply};
use crate::scatter::Surface;
use crate::{Ground, HeightMap, import, mesh};

const SIZE: [f32; 2] = [64.0, 64.0];
const HEIGHT: f32 = 16.0;

fn hole_brush(cut: bool) -> Brush {
    Brush { tool: Tool::Hole(cut), radius: 6.0, strength: 1.0, falloff: 0.0 }
}

fn triangles(map: &HeightMap) -> usize {
    let ground = Ground { map, size: SIZE, height: HEIGHT };
    mesh::chunk_mesh(&ground, [0, 0], [64, 64], 1, 1, 0).indices.len() / 3
}

#[test]
fn a_hole_leaves_out_the_ground_there_and_filling_puts_it_back() {
    let mut map = HeightMap::flat(65).unwrap();
    let whole = triangles(&map);
    assert!(apply(&mut map, SIZE, HEIGHT, &hole_brush(true), &[[0.0, 0.0]]) > 0);
    assert!(map.has_holes());
    assert!(triangles(&map) < whole, "the hole's cells are still drawn");
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    assert!(ground.hole_at(0.0, 0.0) && !ground.hole_at(20.0, 20.0));
    // A ray down through the hole finds no ground; beside it, the ground.
    assert!(ground.raycast([0.0, 30.0, 0.0], [0.0, -1.0, 0.0], 100.0).is_none());
    assert!(ground.raycast([20.0, 30.0, 20.0], [0.0, -1.0, 0.0], 100.0).is_some());
    // Nothing stands in it.
    let terrain = Terrain { size: SIZE, height: HEIGHT, ..Terrain::default() };
    let surface = Surface::Terrain(ground, &terrain);
    assert!(surface.at(0.0, 0.0).is_none() && surface.at(20.0, 20.0).is_some());
    // Each simpler copy leaves out its larger cells round the hole too.
    let chunk = mesh::chunk(&ground, [0, 0], [64, 64], 1, 0);
    let flat_chunk = mesh::chunk(&Ground { map: &HeightMap::flat(65).unwrap(), size: SIZE, height: HEIGHT }, [0, 0], [64, 64], 1, 0);
    for (with, without) in chunk.levels.iter().zip(&flat_chunk.levels) {
        assert!(with.indices.len() < without.indices.len());
    }
    apply(&mut map, SIZE, HEIGHT, &hole_brush(false), &[[0.0, 0.0]]);
    assert!(!map.has_holes());
    assert_eq!(triangles(&map), whole);
}

#[test]
fn holes_are_kept_in_the_file_and_an_older_file_reads_without_any() {
    let mut map = HeightMap::flat(17).unwrap();
    apply(&mut map, SIZE, HEIGHT, &hole_brush(true), &[[10.0, -10.0]]);
    let bytes = map.to_bytes();
    let read = HeightMap::from_bytes(&bytes).unwrap();
    assert_eq!(read, map);
    assert!(read.has_holes());
    // Version 1: the same header and samples, with no hole bytes after them.
    let count = 17 * 17;
    let mut older = bytes[..bytes.len() - count].to_vec();
    older[4..8].copy_from_slice(&1u32.to_le_bytes());
    let old = HeightMap::from_bytes(&older).unwrap();
    assert!(!old.has_holes());
    assert_eq!(old.heights(), map.heights());
    // A hole byte other than 0 or 1 is refused.
    let mut odd = bytes;
    let last = odd.len() - 1;
    odd[last] = 7;
    assert!(HeightMap::from_bytes(&odd).is_err());
}

/// A PNG of `width` by `height` grey pixels of `bits` (8 or 16), from 0 to 1 by `value`.
fn grey_png(width: u32, height: u32, bits: png::BitDepth, value: impl Fn(u32, u32) -> f32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(bits);
    let mut writer = encoder.write_header().unwrap();
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let v = value(x, y).clamp(0.0, 1.0);
            if bits == png::BitDepth::Sixteen {
                data.extend_from_slice(&((v * 65535.0).round() as u16).to_be_bytes());
            } else {
                data.push((v * 255.0).round() as u8);
            }
        }
    }
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn a_grey_picture_sets_the_heights_stretched_over_the_map() {
    // Brighter to the right (more X) and further down (more Z).
    let ramp = |x: u32, y: u32| (x + y) as f32 / 14.0;
    let mut map = HeightMap::flat(33).unwrap();
    apply(&mut map, SIZE, HEIGHT, &Brush { tool: Tool::Paint(2), radius: 4.0, strength: 1.0, falloff: 0.0 }, &[[0.0, 0.0]]);
    let weights = map.weights().to_vec();
    let picture = import::decode_png(&grey_png(8, 8, png::BitDepth::Eight, ramp)).unwrap();
    import::apply(&mut map, &picture).unwrap();
    assert_eq!(map.resolution(), 33, "the map keeps its samples");
    assert_eq!(map.weights(), &weights[..], "and its painting");
    let ground = Ground { map: &map, size: SIZE, height: HEIGHT };
    assert!(ground.height_at(-31.0, -31.0) < 0.5, "the picture's dark top left is the low corner");
    assert!(ground.height_at(31.0, 31.0) > HEIGHT - 0.5);
    assert!(ground.height_at(10.0, 0.0) > ground.height_at(-10.0, 0.0));
    assert!(ground.height_at(0.0, 10.0) > ground.height_at(0.0, -10.0));
}

#[test]
fn a_sixteen_bit_picture_keeps_steps_finer_than_eight_bits() {
    // A gentle slope: 8 bits make it stairs, 16 bits keep it smooth.
    let slope = |x: u32, _: u32| 0.5 + x as f32 / 255.0 / 64.0;
    let fine = import::decode_png(&grey_png(64, 2, png::BitDepth::Sixteen, slope)).unwrap();
    let coarse = import::decode_png(&grey_png(64, 2, png::BitDepth::Eight, slope)).unwrap();
    let distinct = |h: &import::Heights| {
        let mut v: Vec<u32> = h.values.iter().map(|v| v.to_bits()).collect();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    assert!(distinct(&fine) > distinct(&coarse) * 4, "{} levels against {}", distinct(&fine), distinct(&coarse));
}

#[test]
fn what_is_not_a_picture_is_refused_without_panicking() {
    for bytes in [Vec::new(), b"\x89PNG\r\n\x1a\n".to_vec(), vec![0xff; 64], grey_png(4, 4, png::BitDepth::Eight, |_, _| 0.5)[..40].to_vec()] {
        assert!(import::decode_png(&bytes).is_err());
    }
}

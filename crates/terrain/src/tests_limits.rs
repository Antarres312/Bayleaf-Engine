//! What a brush or a file may cost: points that are not numbers, brushes over too much of the map,
//! and files larger than any map.

use crate::brush::{Brush, MAX_WORK, Tool, apply, work};
use crate::{HeightMap, MAX_FILE_BYTES};

const SIZE: [f32; 2] = [64.0, 64.0];

#[test]
fn a_point_that_is_not_a_number_changes_nothing() {
    for tool in [Tool::Raise, Tool::Smooth, Tool::Flatten(4.0), Tool::Paint(2)] {
        let mut map = HeightMap::flat(33).unwrap();
        let before = map.clone();
        let brush = Brush { tool, radius: 4.0, strength: 0.5, falloff: 0.5 };
        let changed = apply(&mut map, SIZE, 16.0, &brush, &[[f32::NAN, 0.0], [0.0, f32::NAN], [f32::INFINITY, 1.0]]);
        assert_eq!(changed, 0, "{tool:?}");
        assert_eq!(map, before, "{tool:?} changed the map");
        assert_eq!(work(&map, SIZE, &brush, &[[f32::NAN, 0.0]]), 0);
    }
}

#[test]
fn a_brushs_work_grows_with_its_points_and_radius_and_a_whole_map_request_is_over_the_limit() {
    let map = HeightMap::flat(1025).unwrap();
    let dab = Brush { tool: Tool::Smooth, radius: 2.0, strength: 0.5, falloff: 0.5 };
    let one = work(&map, SIZE, &dab, &[[0.0, 0.0]]);
    assert!(one > 0);
    assert!(work(&map, SIZE, &dab, &[[0.0, 0.0], [3.0, 3.0]]) > one);
    let wide = Brush { radius: 20.0, ..dab };
    assert!(work(&map, SIZE, &wide, &[[0.0, 0.0]]) > one);
    assert!(one <= MAX_WORK, "an ordinary dab is allowed");
    // Past the map's edge it reaches nothing.
    assert_eq!(work(&map, SIZE, &dab, &[[1000.0, 1000.0]]), 0);
    let everything = Brush { radius: 100_000.0, ..dab };
    assert!(work(&map, SIZE, &everything, &vec![[0.0, 0.0]; 4096]) > MAX_WORK);
}

#[test]
fn a_file_larger_than_any_map_is_refused_before_it_is_read() {
    let path = std::env::temp_dir().join(format!("bayleaf-terrain-oversized-{}.bterrain", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    // A small map's header, then (sparse, so nothing is written) one byte past the largest map.
    std::io::Write::write_all(&mut &file, &HeightMap::flat(2).unwrap().to_bytes()).unwrap();
    file.set_len(MAX_FILE_BYTES + 1).unwrap();
    drop(file);
    let refused = HeightMap::load(&path);
    std::fs::remove_file(&path).ok();
    assert!(refused.unwrap_err().contains("too large"), "refused for its size, not after reading it");
}

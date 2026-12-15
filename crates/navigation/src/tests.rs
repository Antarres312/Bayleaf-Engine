use bayleaf_core::math::{DVec2, DVec3};

use crate::bake::{BakeSettings, Geometry, Shape2, bake};
use crate::crowd::{AgentParams, Crowd, Status};
use crate::grid::NavGrid;
use crate::path::{Link, LinkKind, find_path, length};

fn settings() -> BakeSettings {
    BakeSettings {
        flat: false,
        agent_radius: 0.4,
        agent_height: 1.8,
        max_slope: 40.0,
        step_height: 0.35,
        cell_size: 0.2,
        turn: 0.0,
        side: false,
        jump_height: 2.0,
        jump_distance: 3.0,
        gravity: 9.81,
    }
}

/// A box's triangles, from its centre and half size, turned about X by `tilt` degrees.
fn block(centre: DVec3, half: DVec3, tilt: f64) -> Vec<[DVec3; 3]> {
    let turn = bayleaf_core::math::DQuat::from_rotation_x(tilt.to_radians());
    crate::gather::cuboid(half).into_iter().map(|t| t.map(|p| centre + turn * p)).collect()
}

fn floor_20() -> Vec<[DVec3; 3]> {
    block(DVec3::new(0.0, -0.5, 0.0), DVec3::new(10.0, 0.5, 10.0), 0.0)
}

fn baked(triangles: Vec<[DVec3; 3]>, s: &BakeSettings) -> NavGrid {
    bake(s, DVec3::new(-10.0, -1.0, -10.0), DVec3::new(10.0, 5.0, 10.0), &Geometry { triangles, ..Geometry::default() }).unwrap()
}

/// How far the plane point `p` is inside the rectangle from `lo` to `hi` (0 or less: outside).
fn inside(p: DVec2, lo: DVec2, hi: DVec2) -> f64 {
    (p.x - lo.x).min(hi.x - p.x).min(p.y - lo.y).min(hi.y - p.y)
}

/// How far the plane point `p` is from the rectangle from `lo` to `hi` (0 inside).
fn apart(p: DVec2, lo: DVec2, hi: DVec2) -> f64 {
    (lo - p).max(p - hi).max(DVec2::ZERO).length()
}

/// Whether any stretch of the path passes into the rectangle grown by `grow`.
fn crosses(points: &[DVec2], lo: DVec2, hi: DVec2, grow: f64) -> bool {
    let (lo, hi) = (lo - DVec2::splat(grow), hi + DVec2::splat(grow));
    points.windows(2).any(|w| (0..=50).any(|i| inside(w[0].lerp(w[1], f64::from(i) / 50.0), lo, hi) > 0.0))
}

#[test]
fn a_path_goes_around_a_wall_and_keeps_the_agent_radius_from_it() {
    let mut tris = floor_20();
    // A wall across the middle, open at both ends.
    tris.extend(block(DVec3::new(0.0, 1.0, 0.0), DVec3::new(6.0, 1.0, 0.25), 0.0));
    let grid = baked(tris, &settings());
    let (from, to) = (DVec3::new(0.0, 0.0, -5.0), DVec3::new(0.0, 0.0, 5.0));
    let path = find_path(std::slice::from_ref(&grid), from, to, &[]).expect("a way round the wall");
    let flat: Vec<DVec2> = path.iter().map(|w| DVec2::new(w.position.x, w.position.z)).collect();
    let (lo, hi) = (DVec2::new(-6.0, -0.25), DVec2::new(6.0, 0.25));
    assert!(!crosses(&flat, lo, hi, 0.3), "the path keeps clear of the wall: {flat:?}");
    assert!(length(&path) > from.distance(to) + 6.0, "it goes round an end of the wall");
    assert!(path.first().unwrap().position.distance(from) < 0.3 && path.last().unwrap().position.distance(to) < 0.3);
    // No walkable cell is nearer the wall than the agent's radius (a little less, for the cells' size).
    for cell in 0..grid.cells.len() {
        let p = grid.position(cell);
        if p.y < 0.5 {
            assert!(apart(DVec2::new(p.x, p.z), lo, hi) >= 0.3, "cell at {p} is within the radius of the wall");
        }
    }
}

#[test]
fn ground_steeper_than_max_slope_is_not_walkable() {
    // A ramp from the floor up to a platform.
    let ramp = |degrees: f64| {
        let mut tris = floor_20();
        let half = DVec3::new(1.5, 0.05, 3.0);
        let rise = 3.0 * degrees.to_radians().sin();
        tris.extend(block(DVec3::new(0.0, rise, 0.0), half, -degrees));
        let top = rise * 2.0;
        tris.extend(block(DVec3::new(0.0, top - 0.5, 3.0 * degrees.to_radians().cos() + 1.4), DVec3::new(2.0, 0.5, 1.5), 0.0));
        (tris, top)
    };
    let reach_top = |degrees: f64| {
        let (tris, top) = ramp(degrees);
        let grid = baked(tris, &settings());
        let on_ramp = (0..grid.cells.len()).any(|c| {
            let p = grid.position(c);
            p.y > 0.4 && p.y < top - 0.4 && p.x.abs() < 1.0
        });
        let goal = DVec3::new(0.0, top, 3.0 * degrees.to_radians().cos() + 1.4);
        let path = find_path(std::slice::from_ref(&grid), DVec3::new(0.0, 0.0, -6.0), goal, &[]);
        (on_ramp, path.is_some_and(|p| (p.last().unwrap().position.y - top).abs() < 0.3))
    };
    assert_eq!(reach_top(20.0), (true, true), "a gentle ramp is walked up");
    assert_eq!(reach_top(50.0), (false, false), "a ramp steeper than Max Slope is not");
}

#[test]
fn a_ledge_higher_than_the_step_height_is_not_climbed_but_a_low_step_is() {
    let reachable = |height: f64| {
        let mut tris = floor_20();
        tris.extend(block(DVec3::new(0.0, height / 2.0, 5.0), DVec3::new(10.0, height / 2.0, 5.0), 0.0));
        let grid = baked(tris, &settings());
        find_path(std::slice::from_ref(&grid), DVec3::new(0.0, 0.0, -5.0), DVec3::new(0.0, height, 5.0), &[])
            .is_some_and(|p| (p.last().unwrap().position.y - height).abs() < 0.2)
    };
    assert!(reachable(0.2));
    assert!(!reachable(0.8));
}

#[test]
fn a_link_joins_ground_baking_left_apart_and_a_path_crosses_it() {
    // Two platforms with a gap between them.
    let mut tris = block(DVec3::new(0.0, -0.5, -5.0), DVec3::new(4.0, 0.5, 4.0), 0.0);
    tris.extend(block(DVec3::new(0.0, -0.5, 5.0), DVec3::new(4.0, 0.5, 4.0), 0.0));
    let grid = baked(tris, &settings());
    let grids = std::slice::from_ref(&grid);
    let (from, to) = (DVec3::new(0.0, 0.0, -5.0), DVec3::new(0.0, 0.0, 5.0));
    assert!(find_path(grids, from, to, &[]).is_none(), "the gap parts them");
    let jump = Link { from: DVec3::new(0.0, 0.0, -0.5), to: DVec3::new(0.0, 0.0, 0.5), both_ways: false, kind: LinkKind::Jump };
    let path = find_path(grids, from, to, &[jump]).expect("across the link");
    assert!(path.iter().any(|w| w.link == Some(LinkKind::Jump)));
    assert!(find_path(grids, to, from, &[jump]).is_none(), "a one-way link is not crossed back");
}

#[test]
fn flat_ground_goes_around_2d_colliders() {
    let s = BakeSettings { flat: true, ..settings() };
    let wall = Shape2::Polygon(vec![DVec2::new(-6.0, -0.25), DVec2::new(6.0, -0.25), DVec2::new(6.0, 0.25), DVec2::new(-6.0, 0.25)]);
    let geometry = Geometry { shapes: vec![wall, Shape2::Circle(DVec2::new(8.0, 0.0), 0.5)], ..Geometry::default() };
    let grid = bake(&s, DVec3::new(-10.0, -10.0, 0.0), DVec3::new(10.0, 10.0, 1.0), &geometry).unwrap();
    let path = find_path(std::slice::from_ref(&grid), DVec3::new(0.0, -5.0, 0.0), DVec3::new(0.0, 5.0, 0.0), &[]).expect("a way round");
    let flat: Vec<DVec2> = path.iter().map(|w| w.position.truncate()).collect();
    assert!(!crosses(&flat, DVec2::new(-6.0, -0.25), DVec2::new(6.0, 0.25), 0.3), "{flat:?}");
    assert!(path.iter().all(|w| w.position.z == 0.0), "flat paths stay on the plane");
}

fn walk(crowd: &mut Crowd<u32>, grids: &[NavGrid], seconds: f64) -> f64 {
    let mut nearest = f64::INFINITY;
    for _ in 0..(seconds * 60.0) as usize {
        crowd.step(grids, 1.0 / 60.0);
        let a = crowd.agents[&1].position;
        let b = crowd.agents[&2].position;
        nearest = nearest.min(DVec2::new(a.x - b.x, a.z - b.z).length());
    }
    nearest
}

#[test]
fn agents_walking_at_each_other_step_aside_and_both_arrive() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let run = |avoid: bool| {
        let params = AgentParams { speed: 3.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: avoid };
        let mut crowd = Crowd::new();
        crowd.place(1u32, params, DVec3::new(0.0, 0.0, -6.0));
        crowd.place(2u32, params, DVec3::new(0.0, 0.0, 6.0));
        assert!(crowd.move_to(1, DVec3::new(0.0, 0.0, 6.0), grids, &[]));
        assert!(crowd.move_to(2, DVec3::new(0.0, 0.0, -6.0), grids, &[]));
        let nearest = walk(&mut crowd, grids, 12.0);
        (nearest, crowd.agents[&1].status, crowd.agents[&2].status, crowd.agents[&1].position)
    };
    let (nearest, one, two, at) = run(true);
    assert!(nearest > 0.6, "they kept apart (nearest {nearest})");
    assert_eq!((one, two), (Status::Arrived, Status::Arrived));
    assert!(at.distance(DVec3::new(0.0, 0.0, 6.0)) < 0.3);
    let (through, ..) = run(false);
    assert!(through < nearest, "without avoidance they come closer");
}

#[test]
fn an_agent_follows_its_path_round_a_wall_and_stays_on_the_ground() {
    let mut tris = floor_20();
    tris.extend(block(DVec3::new(0.0, 1.0, 0.0), DVec3::new(6.0, 1.0, 0.25), 0.0));
    let grid = baked(tris, &settings());
    let grids = std::slice::from_ref(&grid);
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, DVec3::new(0.0, 0.0, -5.0));
    assert!(crowd.move_to(1, DVec3::new(0.0, 0.0, 5.0), grids, &[]));
    for _ in 0..(15 * 60) {
        crowd.step(grids, 1.0 / 60.0);
        let p = crowd.agents[&1].position;
        assert!(inside(DVec2::new(p.x, p.z), DVec2::new(-6.0, -0.25), DVec2::new(6.0, 0.25)) < 0.0, "it walked into the wall at {p}");
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
}

#[test]
fn a_baked_file_reads_back_the_same_and_damaged_files_are_refused() {
    let mut tris = floor_20();
    tris.extend(block(DVec3::new(2.0, 1.0, 0.0), DVec3::new(1.0, 1.0, 1.0), 0.0));
    let grid = baked(tris, &settings());
    let bytes = grid.to_bytes();
    assert_eq!(NavGrid::from_bytes(&bytes).unwrap(), grid);
    for cut in [0, 3, 10, 40, bytes.len() / 2, bytes.len() - 1] {
        assert!(NavGrid::from_bytes(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(NavGrid::from_bytes(&longer).is_err());
    // Hostile bytes: every single changed byte reads or is refused without a crash, and what
    // reads can be searched.
    for at in (0..bytes.len()).step_by(97) {
        for value in [0u8, 0x7f, 0xff] {
            let mut bad = bytes.clone();
            bad[at] = value;
            if let Ok(read) = NavGrid::from_bytes(&bad) {
                let _ = find_path(std::slice::from_ref(&read), DVec3::new(-5.0, 0.0, -5.0), DVec3::new(5.0, 0.0, 5.0), &[]);
            }
        }
    }
}

#[test]
fn flat_paths_and_agents_keep_their_own_z_not_the_areas_back_face() {
    let s = BakeSettings { flat: true, ..settings() };
    // An area as deep along Z as a 3D box would be, around a 2D scene at Z = 0.
    let grid = bake(&s, DVec3::new(-10.0, -3.0, -10.0), DVec3::new(10.0, 3.0, 10.0), &Geometry::default()).unwrap();
    let grids = std::slice::from_ref(&grid);
    // The agent stands off the area's middle along Z (and the point it goes to is elsewhere again),
    // so keeping its own Z is told apart from taking the area's.
    let (from, to) = (DVec3::new(-6.0, 0.0, 2.5), DVec3::new(6.0, 1.0, -4.0));
    assert!((from.z - grid.origin.z).abs() > 1.0, "the agent's Z differs from the area's middle");
    let path = find_path(grids, from, to, &[]).expect("open ground");
    assert!(path.iter().all(|w| (w.position.z - from.z).abs() < 1e-9), "{path:?}");
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, from);
    assert!(crowd.move_to(1, to, grids, &[]));
    for _ in 0..(6 * 60) {
        crowd.step(grids, 1.0 / 60.0);
        let p = crowd.agents[&1].position;
        assert!((p.z - from.z).abs() < 1e-9, "the agent left its plane: {p}");
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
}

#[test]
fn an_agent_starting_closer_to_a_wall_than_its_radius_does_not_walk_along_inside_it() {
    let mut tris = floor_20();
    tris.extend(block(DVec3::new(0.0, 1.0, 0.0), DVec3::new(6.0, 1.0, 0.25), 0.0));
    let grid = baked(tris, &settings());
    let grids = std::slice::from_ref(&grid);
    let radius = 0.4;
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius, stopping_distance: 0.1, avoid_others: true };
    let (lo, hi) = (DVec2::new(-6.0, -0.25), DVec2::new(6.0, 0.25));
    // Starts 0.3 from the wall's face, inside the ground worn away for its radius, and is sent along it.
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, DVec3::new(-4.0, 0.0, 0.55));
    assert!(crowd.move_to(1, DVec3::new(4.0, 0.0, 0.55), grids, &[]));
    for _ in 0..(6 * 60) {
        crowd.step(grids, 1.0 / 60.0);
        let p = crowd.agents[&1].position;
        assert!(apart(DVec2::new(p.x, p.z), lo, hi) >= radius, "it walks within its radius of the wall at {p}");
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
}

#[test]
fn huge_or_broken_points_find_no_path_and_do_not_crash() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let near = DVec3::ZERO;
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    for far in [1.0e30, -1.0e30, f64::MAX, f64::MIN, f64::INFINITY, f64::NAN, 1.0e18] {
        for p in [DVec3::new(far, 0.0, 0.0), DVec3::new(0.0, far, 0.0), DVec3::new(0.0, 0.0, far), DVec3::splat(far)] {
            assert!(find_path(grids, near, p, &[]).is_none(), "to {p}");
            assert!(find_path(grids, p, near, &[]).is_none(), "from {p}");
            let link = Link { from: near, to: p, both_ways: true, kind: LinkKind::Jump };
            let _ = find_path(grids, near, DVec3::new(5.0, 0.0, 5.0), &[link]);
            let mut crowd = Crowd::new();
            crowd.place(1u32, params, near);
            crowd.place(2u32, params, p);
            let _ = crowd.move_to(1, p, grids, &[]);
            let _ = crowd.move_to(2, near, grids, &[]);
            crowd.step(grids, 1.0 / 60.0);
        }
    }
}

/// Two platforms with a gap, a one-way jump across it, and an agent sent from one to the other.
fn jumping() -> (NavGrid, Link, Crowd<u32>) {
    let mut tris = block(DVec3::new(0.0, -0.5, -5.0), DVec3::new(4.0, 0.5, 4.0), 0.0);
    tris.extend(block(DVec3::new(0.0, -0.5, 5.0), DVec3::new(4.0, 0.5, 4.0), 0.0));
    let grid = baked(tris, &settings());
    let jump = Link { from: DVec3::new(0.0, 0.0, -0.5), to: DVec3::new(0.0, 0.0, 0.5), both_ways: false, kind: LinkKind::Jump };
    let params = AgentParams { speed: 3.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, DVec3::new(0.0, 0.0, -5.0));
    assert!(crowd.move_to(1, DVec3::new(0.0, 0.0, 5.0), std::slice::from_ref(&grid), &[jump]));
    (grid, jump, crowd)
}

/// Steps until the agent is up in the air over the gap.
fn until_mid_air(crowd: &mut Crowd<u32>, grids: &[NavGrid]) {
    for _ in 0..(10 * 60) {
        crowd.step(grids, 1.0 / 60.0);
        if crowd.agents[&1].position.y > 0.2 {
            return;
        }
    }
    panic!("the agent never jumped");
}

#[test]
fn an_agent_stopped_or_sent_elsewhere_mid_jump_lands_instead_of_hanging_in_the_air() {
    // Stopped halfway: it lands, then stands still on the ground.
    let (grid, jump, mut crowd) = jumping();
    let grids = std::slice::from_ref(&grid);
    until_mid_air(&mut crowd, grids);
    crowd.stop(1);
    assert_eq!(crowd.agents[&1].status, Status::Idle);
    for _ in 0..(3 * 60) {
        crowd.step(grids, 1.0 / 60.0);
    }
    let a = &crowd.agents[&1];
    assert!(a.position.y.abs() < 0.05 && a.position.z > 0.0, "it landed across the gap: {}", a.position);
    assert_eq!(a.status, Status::Idle);

    // Sent elsewhere halfway: it lands, then goes on to the new point.
    let (grid, jump2, mut crowd) = jumping();
    assert_eq!(jump, jump2);
    let grids = std::slice::from_ref(&grid);
    until_mid_air(&mut crowd, grids);
    let elsewhere = DVec3::new(2.0, 0.0, 4.0);
    assert!(crowd.move_to(1, elsewhere, grids, &[jump]));
    for _ in 0..(8 * 60) {
        crowd.step(grids, 1.0 / 60.0);
    }
    let a = &crowd.agents[&1];
    assert_eq!(a.status, Status::Arrived);
    assert!(a.position.distance(elsewhere) < 0.3, "it went on to the new point: {}", a.position);

    // Sent back the way it cannot go (the jump is one way): it lands and has no way.
    let (grid, _, mut crowd) = jumping();
    let grids = std::slice::from_ref(&grid);
    until_mid_air(&mut crowd, grids);
    assert!(!crowd.move_to(1, DVec3::new(0.0, 0.0, -5.0), grids, &[jump]));
    for _ in 0..(3 * 60) {
        crowd.step(grids, 1.0 / 60.0);
    }
    let a = &crowd.agents[&1];
    assert!(a.position.y.abs() < 0.05, "it landed: {}", a.position);
    assert_eq!(a.status, Status::NoPath);
}

#[test]
fn an_agent_sent_from_well_off_the_ground_walks_onto_it_instead_of_jumping_there() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    // Beyond the floor's edge, about 2.5 from the nearest walkable cell (within reach of it).
    let from = DVec3::new(12.2, 0.0, 0.0);
    let edge = (0..grid.cells.len()).map(|c| grid.position(c).x).fold(f64::MIN, f64::max);
    assert!(from.x - edge > 2.3, "the agent starts well off the ground ({edge})");
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, from);
    let to = DVec3::new(0.0, 0.0, 0.0);
    assert!(crowd.move_to(1, to, grids, &[]));
    let dt = 1.0 / 60.0;
    let mut last = crowd.agents[&1].position;
    assert!(last.distance(from) < 1e-9, "sending it does not move it");
    for _ in 0..(6 * 60) {
        crowd.step(grids, dt);
        let p = crowd.agents[&1].position;
        assert!(p.distance(last) <= params.speed * dt + 1e-6, "it jumped from {last} to {p}");
        last = p;
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    assert!(last.distance(to) < 0.3, "it walked on to the point: {last}");
}

#[test]
fn flat_ground_goes_around_the_solid_tiles_of_tile_map_layers_that_collide() {
    use bayleaf_scene::components::{TileGrid, TileLayer, TileMap, Transform};
    use bayleaf_scene::tiles::TileSet;
    let set = TileSet { solid: vec![1], ..TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    let mut scene = bayleaf_scene::Scene::new();
    let id = scene.create_object(None, "Map").unwrap();
    scene.set(id, Transform { position: [-6.0, -0.5, 0.0], ..Transform::default() }).unwrap();
    // A row of solid tiles from x -6 to 6 (with a tile that is not solid in it, too narrow for an
    // agent), and a row across the whole area at y 3 on a layer that does not collide.
    let mut map = TileMap { tile_set: "tiles.btileset".to_owned(), ..TileMap::default() };
    map.tile_layers[0].cells = (0..12).map(|x| [x, 0, if x == 6 { 0 } else { 1 }]).collect();
    map.tile_layers.push(TileLayer { collides: false, ..TileLayer::new("Decor", (-10..10).map(|x| [x, 3, 1]).collect()) });
    scene.set(id, map.clone()).unwrap();
    let area = crate::gather::PlacedArea {
        id,
        min: DVec3::new(-10.0, -10.0, -1.0),
        max: DVec3::new(10.0, 10.0, 1.0),
        settings: BakeSettings { flat: true, ..settings() },
        area: Default::default(),
    };
    let sources = crate::gather::Sources { tile_sets: [("tiles.btileset".to_owned(), std::sync::Arc::new(set))].into(), ..Default::default() };
    let way = |scene: &bayleaf_scene::Scene| {
        let grid = bake(&area.settings, area.min, area.max, &crate::gather::geometry(scene, &area, &sources)).unwrap();
        find_path(std::slice::from_ref(&grid), DVec3::new(0.0, -5.0, 0.0), DVec3::new(0.0, 5.0, 0.0), &[]).expect("a way")
    };
    let path = way(&scene);
    let flat: Vec<DVec2> = path.iter().map(|w| w.position.truncate()).collect();
    assert!(!crosses(&flat, DVec2::new(-6.0, -0.5), DVec2::new(6.0, 0.5), 0.3), "round the solid tiles: {flat:?}");
    assert!(length(&path) > 14.0, "round an end of the row, through the row that does not collide");
    // On an isometric grid the same cells are diamonds in other places: the way changes with them.
    let mut turned = map;
    turned.grid = TileGrid::Isometric;
    scene.set(id, turned).unwrap();
    assert_ne!(way(&scene), path, "the diamonds are in the way, not the squares");
}

#[test]
fn an_agent_whose_door_shuts_on_its_way_takes_another_or_stops_with_no_path() {
    // A wall right across the floor, with a door through it on each side.
    let mut tris = floor_20();
    tris.extend(block(DVec3::new(0.0, 1.0, 0.0), DVec3::new(10.0, 1.0, 0.25), 0.0));
    let grid = baked(tris, &settings());
    let grids = std::slice::from_ref(&grid);
    let door = |x: f64| Link { from: DVec3::new(x, 0.0, -1.0), to: DVec3::new(x, 0.0, 1.0), both_ways: true, kind: LinkKind::Door };
    let (west, east) = (door(-4.0), door(4.0));
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, DVec3::new(-4.0, 0.0, -6.0));
    let goal = DVec3::new(-4.0, 0.0, 6.0);
    assert!(crowd.move_to(1, goal, grids, &[west, east]));
    assert!(crowd.agents[&1].path.iter().any(|w| w.via == Some(west)), "it goes through the near door");
    // The near door shuts while it walks to it: it goes round by the other.
    let mut crossed_at = None;
    for i in 0..(20 * 60) {
        let open: &[Link] = if i < 30 { &[west, east] } else { &[east] };
        crowd.reroute(grids, open);
        let before = crowd.agents[&1].position;
        crowd.step(grids, 1.0 / 60.0);
        let after = crowd.agents[&1].position;
        if before.z < 0.0 && after.z >= 0.0 {
            crossed_at = Some(after.x);
        }
    }
    assert!(crossed_at.is_some_and(|x| x > 2.0), "it went through the door still open, not the shut one: {crossed_at:?}");
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    // Sent back, the last door shuts on its way: it stops, saying there is no way.
    assert!(crowd.move_to(1, DVec3::new(4.0, 0.0, -6.0), grids, &[east]));
    for _ in 0..10 {
        crowd.step(grids, 1.0 / 60.0);
    }
    assert_eq!(crowd.reroute(grids, &[]), vec![1]);
    assert_eq!(crowd.agents[&1].status, Status::NoPath);
    assert!(crowd.agents[&1].position.z > 0.5, "it stayed on its side of the wall");
}

#[test]
fn a_turned_area_bakes_the_ground_inside_its_turned_box() {
    use bayleaf_scene::components::{Collider, NavigationArea, Transform};
    // A walkway 30 long and 2 wide running diagonally, and an area the same shape turned with it.
    let mut scene = bayleaf_scene::Scene::new();
    let walkway = scene.create_object(None, "Walkway").unwrap();
    scene.set(walkway, Transform { position: [0.0, -0.5, 0.0], rotation: [0.0, 45.0, 0.0], scale: [30.0, 1.0, 2.0] }).unwrap();
    scene.set(walkway, Collider::default()).unwrap();
    let area_id = scene.create_object(None, "Area").unwrap();
    scene.set(area_id, NavigationArea { size: [30.0, 4.0, 3.0], ..NavigationArea::default() }).unwrap();
    let way = |scene: &bayleaf_scene::Scene| {
        let area = crate::gather::areas(scene).remove(0);
        let grid = bake(&area.settings, area.min, area.max, &crate::gather::geometry(scene, &area, &Default::default())).unwrap();
        let along = DVec3::new(1.0, 0.0, -1.0).normalize();
        let path = find_path(std::slice::from_ref(&grid), along * -13.0, along * 13.0, &[]);
        (grid, path)
    };
    let (_, unturned) = way(&scene);
    assert!(unturned.is_none(), "a box that does not turn holds only the middle of the walkway");
    scene.set(area_id, Transform { rotation: [0.0, 45.0, 0.0], ..Transform::default() }).unwrap();
    let (grid, turned) = way(&scene);
    let path = turned.expect("the turned box holds the whole walkway");
    assert!(length(&path) > 25.0);
    // An agent walks it end to end.
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    let along = DVec3::new(1.0, 0.0, -1.0).normalize();
    crowd.place(1u32, params, along * -13.0);
    assert!(crowd.move_to(1, along * 13.0, std::slice::from_ref(&grid), &[]));
    for _ in 0..(10 * 60) {
        crowd.step(std::slice::from_ref(&grid), 1.0 / 60.0);
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    assert!(crowd.agents[&1].position.distance(along * 13.0) < 0.3);
    // Every cell is on the walkway, in from its sides by the agent's radius.
    for cell in 0..grid.cells.len() {
        let p = grid.position(cell);
        let across = DVec3::new(1.0, 0.0, 1.0).normalize().dot(p);
        assert!(across.abs() < 1.0 - 0.3, "cell at {p} is off the walkway");
    }
    // The file keeps the turn; a file from before turns were kept reads as not turned.
    let bytes = grid.to_bytes();
    assert_eq!(NavGrid::from_bytes(&bytes).unwrap(), grid);
    let mut old = bytes.clone();
    old[4..8].copy_from_slice(&1u32.to_le_bytes());
    // The turn follows the agent: magic, version, flat, origin, cell, step, width, depth, agent.
    let at = 4 + 4 + 4 + 8 * 3 + 8 * 2 + 4 * 2 + 8 * 3;
    old.drain(at..at + 8);
    // Nor did it have the count of jumps at the end (none here).
    old.truncate(old.len() - 4);
    let read = NavGrid::from_bytes(&old).unwrap();
    assert_eq!(read.turn, 0.0);
    assert_eq!(read.cells, grid.cells);
}

fn crate_at(centre: DVec3, velocity: DVec3, cuts: bool) -> crate::Obstacle {
    crate::Obstacle { centre, half: DVec3::new(3.0, 1.0, 0.5), rotation: bayleaf_core::math::DQuat::IDENTITY, round: false, velocity, cuts }
}

/// A tilted obstacle held above the ground cuts the ground under where its shape is, not where its
/// own turned axes would put a box: its centre's height is not taken for a sideways offset.
#[test]
fn a_tilted_raised_obstacle_cuts_the_ground_under_its_shape() {
    use bayleaf_core::math::DQuat;
    let grid = baked(floor_20(), &settings());
    // A cube 1 on a side, its centre 1.4 above the floor at (3, 3), turned 55 degrees about X: its
    // lowest corner comes within an agent's height of the floor.
    let centre = DVec3::new(3.0, 1.4, 3.0);
    let cube = crate::Obstacle {
        centre,
        half: DVec3::splat(0.5),
        rotation: DQuat::from_rotation_x(55f64.to_radians()),
        round: false,
        velocity: DVec3::ZERO,
        cuts: true,
    };
    let cut = crate::obstacle::blocked(&grid, &[cube]);
    assert!(!cut.is_empty(), "it is low enough to be in the way");
    let points: Vec<DVec3> = cut.iter().map(|&c| grid.position(c)).collect();
    let middle = points.iter().copied().sum::<DVec3>() / points.len() as f64;
    assert!((middle.x - 3.0).abs() < 0.3 && (middle.z - 3.0).abs() < 0.3, "the cut is centred under it: {middle}");
    // Its shadow is no wider than the cube turned (at most its diagonal across), grown by the agent.
    let far = points.iter().map(|p| DVec2::new(p.x - 3.0, p.z - 3.0).length()).fold(0.0, f64::max);
    assert!(far < 0.5 * 2f64.sqrt() * 1.3 + grid.agent.radius + grid.cell, "{far}");
    // Raised past an agent's height, it is not in the way at all.
    let high = crate::Obstacle { centre: DVec3::new(3.0, 3.5, 3.0), ..cube };
    assert!(crate::obstacle::blocked(&grid, &[high]).is_empty());
}

#[test]
fn an_obstacle_that_cuts_paths_is_gone_round_where_it_is_now_without_baking_again() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let (from, to) = (DVec3::new(0.0, 0.0, -6.0), DVec3::new(0.0, 0.0, 6.0));
    let (lo, hi) = (DVec2::new(-3.0, -0.5), DVec2::new(3.0, 0.5));
    let ground = |path: &[crate::Waypoint]| path.iter().map(|w| DVec2::new(w.position.x, w.position.z)).collect::<Vec<_>>();
    let cutting = [crate_at(DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO, true)];
    let round = crate::find_path_avoiding(grids, from, to, &[], &cutting).expect("a way round");
    assert!(!crosses(&ground(&round), lo, hi, 0.3), "round the obstacle: {round:?}");
    let through = crate::find_path_avoiding(grids, from, to, &[], &[crate_at(DVec3::new(0.0, 1.0, 0.0), DVec3::ZERO, false)]).unwrap();
    assert!(crosses(&ground(&through), lo, hi, 0.0), "one that does not cut paths is not gone round");
    let overhead = [crate_at(DVec3::new(0.0, 4.0, 0.0), DVec3::ZERO, true)];
    assert!(crosses(&ground(&crate::find_path_avoiding(grids, from, to, &[], &overhead).unwrap()), lo, hi, 0.0), "one high above is not in the way");

    // Put in its way after an agent set off: it finds a new way and never walks into it.
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, from);
    assert!(crowd.move_to(1, to, grids, &[]));
    for i in 0..(10 * 60) {
        if i == 20 {
            crowd.set_obstacles(grids, cutting.to_vec());
        }
        crowd.reroute(grids, &[]);
        crowd.step(grids, 1.0 / 60.0);
        let p = crowd.agents[&1].position;
        assert!(inside(DVec2::new(p.x, p.z), lo, hi) < 0.0, "it walked into the obstacle at {p}");
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
}

#[test]
fn agents_step_aside_for_an_obstacle_coming_at_them() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let params = AgentParams { speed: 3.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, DVec3::new(0.0, 0.0, -6.0));
    assert!(crowd.move_to(1, DVec3::new(0.0, 0.0, 6.0), grids, &[]));
    let speed = DVec3::new(0.0, 0.0, -3.0);
    let mut cart = crate::Obstacle { half: DVec3::splat(0.5), round: true, ..crate_at(DVec3::new(0.0, 0.5, 6.0), speed, false) };
    let mut nearest = f64::INFINITY;
    for _ in 0..(6 * 60) {
        crowd.set_obstacles(grids, vec![cart]);
        crowd.step(grids, 1.0 / 60.0);
        cart.centre += speed / 60.0;
        let p = crowd.agents[&1].position;
        nearest = nearest.min(DVec2::new(p.x - cart.centre.x, p.z - cart.centre.z).length());
    }
    assert!(nearest > 0.7, "it kept clear of the cart (nearest {nearest})");
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
}

#[test]
fn an_agent_whose_body_something_else_moves_goes_on_from_where_the_body_is() {
    let grid = baked(floor_20(), &settings());
    let grids = std::slice::from_ref(&grid);
    let params = AgentParams { speed: 3.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let (from, to) = (DVec3::new(0.0, 0.0, -6.0), DVec3::new(0.0, 0.0, 6.0));
    // A body that follows the velocity the agent wants, slowly, while a wind pushes it sideways.
    let run = |told: bool| {
        let mut crowd = Crowd::new();
        crowd.place(1u32, params, from);
        assert!(crowd.move_to(1, to, grids, &[]));
        let mut body = from;
        for _ in 0..(12 * 60) {
            if told {
                crowd.moved_to(1, body);
            }
            crowd.step(grids, 1.0 / 60.0);
            if crowd.agents[&1].status == Status::Arrived {
                break;
            }
            body += (crowd.agents[&1].velocity * 0.8 + DVec3::new(0.6, 0.0, 0.0)) / 60.0;
        }
        (body, crowd.agents[&1].status)
    };
    let (body, status) = run(true);
    assert!(DVec2::new(body.x - to.x, body.z - to.z).length() < 0.5, "the body was brought to the point: {body} ({status:?})");
    let (adrift, _) = run(false);
    assert!(adrift.distance(to) > body.distance(to) + 1.0, "untold, the agent goes on as if the body were where it put it: {adrift}");
}

#[test]
fn a_path_goes_from_one_area_onto_the_next_where_their_edges_meet() {
    // One floor, baked as two areas side by side (the second a little higher, a step up) and a
    // third far off that meets neither.
    let mut tris = floor_20();
    tris.extend(block(DVec3::new(5.0, 0.1, 0.0), DVec3::new(5.0, 0.1, 10.0), 0.0));
    let geometry = Geometry { triangles: tris, ..Geometry::default() };
    let west = bake(&settings(), DVec3::new(-10.0, -1.0, -10.0), DVec3::new(0.0, 5.0, 10.0), &geometry).unwrap();
    let east = bake(&settings(), DVec3::new(0.0, -1.0, -10.0), DVec3::new(10.0, 5.0, 10.0), &geometry).unwrap();
    let grids = [west, east];
    let (from, to) = (DVec3::new(-6.0, 0.0, 2.0), DVec3::new(6.0, 0.2, -3.0));
    let path = find_path(&grids, from, to, &[]).expect("across the edge between the areas");
    assert_eq!(path.first().map(|w| w.area), Some(0));
    assert_eq!(path.last().map(|w| w.area), Some(1));
    assert!(path.iter().all(|w| w.link.is_none()), "stepping across is not a link");
    assert!(length(&path) < from.distance(to) + 1.0, "about straight: {path:?}");
    assert!(find_path(&grids[..1], from, to, &[]).is_none_or(|p| p.last().unwrap().position.distance(to) > 1.0), "one area alone does not reach");
    // Areas whose edges do not meet are not joined.
    let apart = bake(&settings(), DVec3::new(3.0, -1.0, -10.0), DVec3::new(10.0, 5.0, 10.0), &geometry).unwrap();
    let gap = [grids[0].clone(), apart];
    assert!(find_path(&gap, from, to, &[]).is_none(), "three units apart, the edges do not meet");

    // An agent walks it from one area onto the other.
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, from);
    assert!(crowd.move_to(1, to, &grids, &[]));
    for _ in 0..(8 * 60) {
        crowd.step(&grids, 1.0 / 60.0);
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    assert!(crowd.agents[&1].position.distance(to) < 0.3, "{}", crowd.agents[&1].position);
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape2 {
    Shape2::Polygon(vec![DVec2::new(x0, y0), DVec2::new(x1, y0), DVec2::new(x1, y1), DVec2::new(x0, y1)])
}

/// A level seen from the side: ground along y 0, a raised block (top 1.5) on the right, a high
/// ledge (top 3.5) on the left out of reach from the ground, and a one-way platform (top 1.8)
/// beside it that it can be jumped to from.
fn platformer(jump_height: f64) -> NavGrid {
    let s = BakeSettings { flat: true, side: true, jump_height, jump_distance: 3.0, ..settings() };
    let geometry = Geometry {
        shapes: vec![rect(-10.0, -1.0, 10.0, 0.0), rect(2.0, 0.0, 6.0, 1.5), rect(-10.0, 3.0, -7.0, 3.5)],
        one_way: vec![rect(-7.0, 1.6, -2.0, 1.8)],
        ..Geometry::default()
    };
    bake(&s, DVec3::new(-10.0, -1.0, -1.0), DVec3::new(10.0, 6.0, 1.0), &geometry).unwrap()
}

#[test]
fn seen_from_the_side_agents_walk_on_top_of_things_and_jump_between_ledges() {
    let grid = platformer(2.0);
    assert!(grid.side && !grid.jumps.is_empty());
    let grids = [grid];
    let on = |x: f64, y: f64| DVec3::new(x, y, 0.0);
    // Up onto the raised block: higher than a step, so only by a jump.
    let up = find_path(&grids, on(8.0, 0.0), on(4.0, 1.5), &[]).expect("a jump up onto the block");
    assert!(up.iter().any(|w| w.link == Some(LinkKind::Jump)));
    assert!((up.last().unwrap().position.y - 1.5).abs() < 0.11, "{up:?}");
    // The high ledge: from the ground to the one-way platform, then up to the ledge.
    let high = find_path(&grids, on(8.0, 0.0), on(-8.5, 3.5), &[]).expect("by the one-way platform");
    assert!(high.iter().filter(|w| w.link == Some(LinkKind::Jump)).count() >= 2, "{high:?}");
    assert!(high.last().unwrap().position.distance(on(-8.5, 3.5)) < 0.3);
    // Every corner on the ground is on a floor, not inside something solid.
    assert!(high.iter().all(|w| w.position.y > -0.05));
    // Through the one-way platform: straight up from under it and straight down from on it.
    let through_up = find_path(&grids, on(-4.0, 0.0), on(-4.0, 1.8), &[]).unwrap();
    let through_down = find_path(&grids, on(-4.0, 1.8), on(-4.0, 0.0), &[]).unwrap();
    assert!(length(&through_up) < 2.5 && length(&through_down) < 2.5, "{through_up:?} {through_down:?}");
    // Jumping lower, the block and the ledges are out of reach.
    let low = [platformer(1.0)];
    for to in [on(4.0, 1.5), on(-8.5, 3.5)] {
        assert!(find_path(&low, on(8.0, 0.0), to, &[]).is_none_or(|p| p.last().unwrap().position.distance(to) > 1.0), "{to}");
    }

    // An agent goes the whole way: walking, jumping and landing on each ledge.
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, on(8.0, 0.0));
    assert!(crowd.move_to(1, on(-8.5, 3.5), &grids, &[]));
    let mut lowest = f64::INFINITY;
    for _ in 0..(20 * 60) {
        crowd.step(&grids, 1.0 / 60.0);
        lowest = lowest.min(crowd.agents[&1].position.y);
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    assert!(crowd.agents[&1].position.distance(on(-8.5, 3.5)) < 0.3, "{}", crowd.agents[&1].position);
    assert!(lowest > -0.05, "it never sank into the ground: {lowest}");
}

#[test]
fn a_side_view_file_keeps_its_jumps_and_older_files_still_read() {
    let grid = platformer(2.0);
    let bytes = grid.to_bytes();
    assert_eq!(NavGrid::from_bytes(&bytes).unwrap(), grid);
    // A jump to a cell it does not have, or a cut-off list of jumps, is refused.
    let mut wrong = bytes.clone();
    let n = wrong.len();
    wrong[n - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(NavGrid::from_bytes(&wrong).is_err());
    assert!(NavGrid::from_bytes(&bytes[..n - 3]).is_err());
    // Version 2 had no side view and no jumps: a grid from above reads back as it was.
    let from_above = baked(floor_20(), &settings());
    let mut old = from_above.to_bytes();
    old[4..8].copy_from_slice(&2u32.to_le_bytes());
    old.truncate(old.len() - 4);
    let read = NavGrid::from_bytes(&old).unwrap();
    assert!(!read.side && read.jumps.is_empty());
    assert_eq!(read, from_above);
}

#[test]
fn a_side_view_area_takes_its_settings_from_the_scene_and_one_way_colliders_facing_up_as_stood_on() {
    use bayleaf_scene::components::{Collider2d, NavigationArea, Transform};
    let mut scene = bayleaf_scene::Scene::new();
    let area_id = scene.create_object(None, "Area").unwrap();
    scene.set(area_id, NavigationArea { flat: true, side_view: true, jump_height: 1.25, size: [20.0, 8.0, 2.0], ..NavigationArea::default() }).unwrap();
    let mut add = |name: &str, y: f64, c: Collider2d| {
        let id = scene.create_object(None, name).unwrap();
        scene.set(id, Transform { position: [0.0, y, 0.0], ..Transform::default() }).unwrap();
        scene.set(id, c).unwrap();
    };
    add("Ground", -3.5, Collider2d { size: [20.0, 1.0], ..Collider2d::default() });
    add("Ledge", 0.0, Collider2d { size: [4.0, 0.2], one_way: true, ..Collider2d::default() });
    add("Wall", 0.0, Collider2d { size: [0.5, 4.0], one_way: true, one_way_angle: 90.0, ..Collider2d::default() });
    let area = crate::gather::areas(&scene).remove(0);
    assert!(area.settings.side && area.settings.jump_height == 1.25);
    let geometry = crate::gather::geometry(&scene, &area, &Default::default());
    // The ledge is stood on and passed through; one solid only from its side is in the way.
    assert_eq!((geometry.shapes.len(), geometry.one_way.len()), (2, 1));
}

#[test]
fn a_tile_map_s_one_way_tiles_facing_up_are_stood_on_and_its_other_solid_tiles_are_in_the_way() {
    use bayleaf_scene::components::{NavigationArea, TileMap};
    use bayleaf_scene::tiles::{OneWayTile, TileSet};
    let mut scene = bayleaf_scene::Scene::new();
    let area_id = scene.create_object(None, "Area").unwrap();
    scene.set(area_id, NavigationArea { flat: true, side_view: true, size: [20.0, 8.0, 2.0], ..NavigationArea::default() }).unwrap();
    let mut map = TileMap { tile_set: "tiles.btileset".to_owned(), ..TileMap::default() };
    // A solid run, a run facing up and one facing sideways.
    map.tile_layers[0].cells = vec![[0, -3, 0], [1, -3, 0], [0, 0, 1], [1, 0, 1], [4, 0, 2]];
    let map_id = scene.create_object(None, "Map").unwrap();
    scene.set(map_id, map).unwrap();
    let ways = vec![OneWayTile { tile: 1, angle: 0.0 }, OneWayTile { tile: 2, angle: 90.0 }];
    let set = TileSet { solid: vec![0, 1, 2], one_way: ways, ..TileSet::cut("tiles.png", 48, 16, [16, 16]).unwrap() };
    let sources = crate::gather::Sources { tile_sets: [("tiles.btileset".to_owned(), std::sync::Arc::new(set))].into(), ..Default::default() };
    let area = crate::gather::areas(&scene).remove(0);
    let geometry = crate::gather::geometry(&scene, &area, &sources);
    assert_eq!((geometry.shapes.len(), geometry.one_way.len()), (2, 1));
}

/// A scene with a Navigation Area 20 wide and deep round the origin, from y -2 to 4.
fn scene_with_area() -> (bayleaf_scene::Scene, crate::gather::PlacedArea) {
    use bayleaf_scene::components::{NavigationArea, Transform};
    let mut scene = bayleaf_scene::Scene::new();
    let id = scene.create_object(None, "Area").unwrap();
    scene.set(id, Transform { position: [0.0, 1.0, 0.0], ..Transform::default() }).unwrap();
    let s = settings();
    let area = NavigationArea {
        size: [20.0, 6.0, 20.0],
        agent_radius: s.agent_radius as f32,
        cell_size: s.cell_size as f32,
        step_height: s.step_height as f32,
        ..NavigationArea::default()
    };
    scene.set(id, area).unwrap();
    let placed = crate::gather::areas(&scene).remove(0);
    (scene, placed)
}

fn way(
    scene: &bayleaf_scene::Scene,
    area: &crate::gather::PlacedArea,
    sources: &crate::gather::Sources,
    from: DVec3,
    to: DVec3,
) -> Option<(NavGrid, Vec<crate::Waypoint>)> {
    let grid = bake(&area.settings, area.min, area.max, &crate::gather::geometry(scene, area, sources)).unwrap();
    let path = find_path(std::slice::from_ref(&grid), from, to, &[])?;
    Some((grid, path))
}

/// A flat square surface 20 a side on y 0.
fn flat_surface() -> std::sync::Arc<bayleaf_assets::collision::ColliderMesh> {
    let corners = [[-10.0, 0.0, -10.0], [10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [-10.0, 0.0, 10.0]];
    bayleaf_assets::collision::ColliderMesh::surface(&corners, &[0, 1, 2, 0, 2, 3]).unwrap()
}

#[test]
fn a_terrains_ground_is_walked_on_and_its_holes_are_gone_round() {
    use crate::gather::{Ground, Sources};
    use bayleaf_scene::components::Transform;
    let (mut scene, area) = scene_with_area();
    let id = scene.create_object(None, "Terrain").unwrap();
    // 40 cells a side over 20 units, rising along X by half a unit.
    let n = 41usize;
    let heights: Vec<f32> = (0..n * n).map(|i| 0.25 * (i % n) as f32 / 40.0).collect();
    let ground = Ground { heights, samples: n as u32, size: [20.0, 2.0, 20.0], holes: Vec::new() };
    let mut sources = Sources { grounds: [(id, std::sync::Arc::new(ground.clone()))].into(), ..Sources::default() };
    let (from, to) = (DVec3::new(0.0, 0.25, -5.0), DVec3::new(0.0, 0.25, 5.0));
    assert!(way(&scene, &area, &Sources::default(), from, to).is_none(), "no ground without the Terrain");
    let (_, straight) = way(&scene, &area, &sources, from, to).expect("over the Terrain");
    assert!(length(&straight) < 10.5, "straight across: {straight:?}");
    // On the ground's height where it ends: half way along X stands a quarter unit up.
    assert!((straight.last().unwrap().position.y - 0.25).abs() < 0.15, "{straight:?}");
    // A hole across the middle, from the left edge to x 6: the way goes round its end.
    let holes = (0..32).flat_map(|x| [[x, 19], [x, 20]]).collect();
    sources.grounds.insert(id, std::sync::Arc::new(Ground { holes, ..ground }));
    let (_, round) = way(&scene, &area, &sources, from, to).expect("round the hole");
    let flat: Vec<DVec2> = round.iter().map(|w| DVec2::new(w.position.x, w.position.z)).collect();
    assert!(!crosses(&flat, DVec2::new(-10.0, -0.5), DVec2::new(6.0, 0.5), 0.1), "not over the hole: {flat:?}");
    assert!(length(&round) > length(&straight) + 5.0, "round the end");
    // Moved with its object, the ground goes with it: none is left under the area.
    scene.set(id, Transform { position: [40.0, 0.0, 0.0], ..Transform::default() }).unwrap();
    assert!(way(&scene, &area, &sources, from, to).is_none());
}

#[test]
fn a_bent_surface_stands_in_for_its_objects_collider() {
    use bayleaf_scene::components::{Collider, Transform};
    let (mut scene, area) = scene_with_area();
    let id = scene.create_object(None, "Road").unwrap();
    // Its own Collider is a block with its top at y 3.5; the surface made for it is a flat road.
    scene.set(id, Transform::default()).unwrap();
    scene.set(id, Collider { size: [20.0, 1.0, 20.0], offset: [0.0, 3.0, 0.0], ..Collider::default() }).unwrap();
    let sources = crate::gather::Sources { surfaces: [(id, flat_surface())].into(), ..Default::default() };
    let (alone, _) = way(&scene, &area, &Default::default(), DVec3::new(0.0, 3.5, 0.0), DVec3::new(1.0, 3.5, 0.0)).expect("on the block");
    assert!((0..alone.cells.len()).all(|c| alone.position(c).y > 3.0), "the Collider alone: its top");
    let (grid, path) = way(&scene, &area, &sources, DVec3::new(-5.0, 0.0, -5.0), DVec3::new(5.0, 0.0, 5.0)).expect("along the road");
    assert!(path.iter().all(|w| w.position.y.abs() < 0.15), "{path:?}");
    assert!((0..grid.cells.len()).all(|c| grid.position(c).y < 0.5), "the block is not baked as well");
}

#[test]
fn scattered_things_that_collide_are_gone_round() {
    use crate::gather::{Sources, Upright};
    let (mut scene, area) = scene_with_area();
    let floor = scene.create_object(None, "Floor").unwrap();
    let trees = scene.create_object(None, "Trees").unwrap();
    // A close row of trunks across the middle, from the left edge to x 6.
    let row: Vec<Upright> = (0..33).map(|i| Upright { foot: [-10.0 + 0.5 * i as f32, 0.0, 0.0], radius: 0.3, height: 2.0 }).collect();
    let mut sources = Sources { surfaces: [(floor, flat_surface())].into(), ..Sources::default() };
    let (from, to) = (DVec3::new(0.0, 0.0, -5.0), DVec3::new(0.0, 0.0, 5.0));
    let (_, straight) = way(&scene, &area, &sources, from, to).unwrap();
    assert!(length(&straight) < 10.5);
    sources.uprights.insert(trees, std::sync::Arc::new(row));
    let (_, round) = way(&scene, &area, &sources, from, to).expect("round the row");
    let flat: Vec<DVec2> = round.iter().map(|w| DVec2::new(w.position.x, w.position.z)).collect();
    assert!(!crosses(&flat, DVec2::new(-10.0, -0.3), DVec2::new(6.0, 0.3), 0.3), "between no trunks: {flat:?}");
    assert!(length(&round) > length(&straight) + 5.0, "round the end");
}

#[test]
fn a_jump_keeps_the_running_speed_it_needs_and_slower_agents_do_not_take_it() {
    use crate::path::find_path_at;
    let grid = platformer(2.0);
    assert_eq!(grid.jump_speeds.len(), grid.jumps.len());
    // Leaping farther across needs more speed; straight up through the one-way platform, none.
    let across = |i: usize| (grid.position(grid.jumps[i].0 as usize).x - grid.position(grid.jumps[i].1 as usize).x).abs();
    let (near, far) = (0..grid.jumps.len())
        .filter(|i| across(*i) > 0.0)
        .fold((0, 0), |(n, f), i| (if across(i) < across(n) || across(n) == 0.0 { i } else { n }, if across(i) > across(f) { i } else { f }));
    assert!(grid.jump_speed(far) > grid.jump_speed(near), "{} {}", grid.jump_speed(far), grid.jump_speed(near));
    assert!((0..grid.jumps.len()).any(|i| across(i) == 0.0 && grid.jump_speed(i) == 0.0));
    let grids = [grid];
    let on = |x: f64, y: f64| DVec3::new(x, y, 0.0);
    let reaches =
        |speed: f64| find_path_at(&grids, on(8.0, 0.0), on(4.0, 1.5), &[], &[], speed).is_some_and(|p| p.last().unwrap().position.distance(on(4.0, 1.5)) < 0.3);
    assert!(reaches(4.0), "running, it jumps up onto the block");
    assert!(!reaches(0.05), "barely moving, no jump onto the block is within its reach");
    assert!(find_path(&grids, on(8.0, 0.0), on(4.0, 1.5), &[]).is_some(), "a path for no agent in particular takes every jump");
    // A slow agent of the crowd finds no way up; a fast one does.
    let params = |speed| AgentParams { speed, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params(0.05), on(8.0, 0.0));
    crowd.place(2u32, params(4.0), on(7.0, 0.0));
    assert!(crowd.move_to(2, on(4.0, 1.5), &grids, &[]));
    assert!(!crowd.move_to(1, on(4.0, 1.5), &grids, &[]) || crowd.agents[&1].path.last().unwrap().position.distance(on(4.0, 1.5)) > 0.3);
}

#[test]
fn baked_jump_speeds_are_kept_in_the_file_and_older_files_take_every_jump() {
    let grid = platformer(2.0);
    let bytes = grid.to_bytes();
    assert_eq!(NavGrid::from_bytes(&bytes).unwrap(), grid);
    // Version 3 had each jump's two cells and no speed.
    let jumps = grid.jumps.len();
    let start = bytes.len() - jumps * 12;
    let mut old = bytes[..start].to_vec();
    old[4..8].copy_from_slice(&3u32.to_le_bytes());
    for entry in bytes[start..].chunks(12) {
        old.extend_from_slice(&entry[..8]);
    }
    let read = NavGrid::from_bytes(&old).unwrap();
    assert_eq!(read.jumps, grid.jumps);
    assert!(read.jump_speeds.is_empty() && (0..jumps).all(|i| read.jump_speed(i) == 0.0));
    let grids = [read];
    let on = |x: f64, y: f64| DVec3::new(x, y, 0.0);
    assert!(crate::path::find_path_at(&grids, on(8.0, 0.0), on(4.0, 1.5), &[], &[], 0.05).is_some(), "an old jump needs no speed");
    // A speed that is not a number is refused.
    let mut wrong = bytes.clone();
    let n = wrong.len();
    wrong[n - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(NavGrid::from_bytes(&wrong).is_err());
}

#[test]
fn a_leap_with_the_launch_it_gives_comes_down_where_it_should() {
    let g = 9.81;
    for (from, to) in [(DVec3::new(0.0, 0.0, 0.0), DVec3::new(2.0, 1.5, 0.0)), (DVec3::new(0.0, 3.0, 0.0), DVec3::new(-2.5, 0.0, 0.0))] {
        let (across, up) = crate::crowd::leap(from, to, g).unwrap();
        // Flown step by step: it rises above the higher end and comes down on the far one.
        let (mut p, mut v, dt) = (from, up, 1.0 / 600.0);
        let mut top = p.y;
        loop {
            p += across * dt + DVec3::Y * v * dt;
            v -= g * dt;
            top = top.max(p.y);
            if v < 0.0 && p.y <= to.y {
                break;
            }
        }
        assert!(p.distance(to) < 0.05, "{p} for {to}");
        assert!(top > from.y.max(to.y) + 0.3);
    }
    assert!(crate::crowd::leap(DVec3::ZERO, DVec3::X, 0.0).is_none(), "nothing falls without gravity");
}

#[test]
fn an_agent_whose_body_jumps_itself_is_not_carried_and_goes_on_when_it_lands() {
    let grids = [platformer(2.0)];
    let on = |x: f64, y: f64| DVec3::new(x, y, 0.0);
    let params = AgentParams { speed: 4.0, acceleration: 20.0, radius: 0.4, stopping_distance: 0.1, avoid_others: true };
    let mut crowd = Crowd::new();
    crowd.place(1u32, params, on(8.0, 0.0));
    crowd.set_jumps_by_body(1, true);
    assert!(crowd.move_to(1, on(4.0, 1.5), &grids, &[]));
    // It walks to the foot of the block; there it asks its body to jump instead of being carried.
    let mut jump = None;
    for _ in 0..600 {
        crowd.step(&grids, 1.0 / 60.0);
        jump = crowd.agents[&1].body_jump();
        if jump.is_some() {
            break;
        }
    }
    let (from, to) = jump.expect("it reached a jump");
    assert!(to.y > from.y + 1.0);
    let at = crowd.agents[&1].position;
    crowd.step(&grids, 0.2);
    assert_eq!(crowd.agents[&1].position, at, "not carried: the body moves it");
    // The body leaps: off the ground, up, and down on the far end; the agent goes on from there.
    crowd.set_on_ground(1, false);
    crowd.moved_to(1, from.lerp(to, 0.5) + DVec3::Y);
    crowd.step(&grids, 0.1);
    assert!(crowd.agents[&1].body_jump().is_some(), "still in the air");
    crowd.set_on_ground(1, true);
    crowd.moved_to(1, to);
    crowd.step(&grids, 0.1);
    assert!(crowd.agents[&1].body_jump().is_none());
    for _ in 0..300 {
        crowd.step(&grids, 1.0 / 60.0);
    }
    assert_eq!(crowd.agents[&1].status, Status::Arrived);
    assert!(crowd.agents[&1].position.distance(on(4.0, 1.5)) < 0.3);

    // A body that comes down short finds a new way from where it fell.
    crowd.moved_to(1, on(8.0, 0.0));
    assert!(crowd.move_to(1, on(4.0, 1.5), &grids, &[]));
    let mut jump = None;
    for _ in 0..600 {
        crowd.step(&grids, 1.0 / 60.0);
        jump = crowd.agents[&1].body_jump();
        if jump.is_some() {
            break;
        }
    }
    let (from, _) = jump.expect("at the jump again");
    crowd.set_on_ground(1, false);
    crowd.step(&grids, 0.05);
    crowd.set_on_ground(1, true);
    crowd.moved_to(1, from + DVec3::X * 1.5);
    crowd.step(&grids, 0.05);
    assert!(crowd.agents[&1].body_jump().is_none(), "the jump is given up");
    let sent = crowd.reroute(&grids, &[]);
    assert_eq!(sent, vec![1], "it finds a new way");
    assert_eq!(crowd.agents[&1].status, Status::Moving);
}

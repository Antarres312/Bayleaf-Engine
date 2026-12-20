use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::Transform;
use serde_json::json;

use super::{ContactKind, GRAVITY, Physics, Precision, STEP};

/// An object with the given components at `position`.
fn object(scene: &mut Scene, name: &str, components: serde_json::Value, position: [f32; 3], scale: [f32; 3]) -> StableId {
    let id = scene.create_object(None, name).unwrap();
    for (component, value) in components.as_object().unwrap() {
        scene.add_component(id, component).unwrap();
        scene.set_component(id, component, value.clone()).unwrap();
    }
    scene.set(id, Transform { position: position.map(f64::from), rotation: [0.0; 3], scale }).unwrap();
    id
}

fn y(scene: &Scene, id: StableId) -> f64 {
    scene.get::<Transform>(id).unwrap().position[1]
}

/// A wide static floor whose top is at y = 0.
fn floor(scene: &mut Scene) -> StableId {
    object(
        scene,
        "Floor",
        json!({"collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}}),
        [0.0, -0.5, 0.0],
        [20.0, 1.0, 20.0],
    )
}

fn crate_box(scene: &mut Scene, name: &str, height: f32) -> StableId {
    let body = json!({"rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}});
    object(scene, name, body, [0.0, height, 0.0], [1.0; 3])
}

#[test]
fn a_box_falls_lands_on_the_floor_and_says_so() {
    for precision in [Precision::Single, Precision::Double] {
        a_box_falls_lands_on_the_floor_and_says_so_in(precision);
    }
}

fn a_box_falls_lands_on_the_floor_and_says_so_in(precision: Precision) {
    let mut scene = Scene::new();
    let floor = floor(&mut scene);
    let crate_id = crate_box(&mut scene, "Crate", 3.0);
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    assert_eq!(physics.len(), 2);
    let mut contacts = Vec::new();
    for _ in 0..180 {
        contacts.extend(physics.step(&mut scene, STEP));
    }
    assert!((y(&scene, crate_id) - 0.5).abs() < 0.05, "it rests on the floor: y = {}", y(&scene, crate_id));
    assert!((y(&scene, floor) + 0.5).abs() < 1e-6, "the floor does not move");
    assert!(contacts.iter().any(|c| c.object == crate_id && c.other == floor && c.kind == ContactKind::CollisionStart));
    assert!(contacts.iter().any(|c| c.object == floor && c.other == crate_id), "both sides hear of it");
}

#[test]
fn triggers_notice_without_blocking_and_impulses_push() {
    for precision in [Precision::Single, Precision::Double] {
        triggers_notice_without_blocking_and_impulses_push_in(precision);
    }
}

fn triggers_notice_without_blocking_and_impulses_push_in(precision: Precision) {
    let mut scene = Scene::new();
    floor(&mut scene);
    let zone = object(
        &mut scene,
        "Zone",
        json!({"collider": {"shape": "box", "size": [4, 1, 4], "friction": 0.5, "restitution": 0, "trigger": true}}),
        [0.0, 2.0, 0.0],
        [1.0; 3],
    );
    let ball = crate_box(&mut scene, "Ball", 4.0);
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    let mut contacts = Vec::new();
    for _ in 0..120 {
        contacts.extend(physics.step(&mut scene, STEP));
    }
    assert!(y(&scene, ball) < 1.0, "it fell through the trigger");
    assert!(contacts.iter().any(|c| c.object == zone && c.other == ball && c.kind == ContactKind::TriggerEnter));
    assert!(contacts.iter().any(|c| c.object == zone && c.kind == ContactKind::TriggerExit));

    // An upward impulse lifts it; a spawned box joins on the next step.
    assert!(physics.apply_impulse(ball, [0.0, 8.0, 0.0]));
    assert!(!physics.apply_impulse(zone, [0.0, 8.0, 0.0]), "a static collider cannot be pushed");
    physics.step(&mut scene, STEP * 10.0);
    assert!(y(&scene, ball) > 1.0, "the impulse lifted it: y = {}", y(&scene, ball));
    let late = crate_box(&mut scene, "Late", 6.0);
    physics.step(&mut scene, STEP);
    assert!(physics.velocity(late).is_some_and(|v| v[1] < 0.0), "the new box falls");
    scene.delete_object(late).unwrap();
    physics.step(&mut scene, STEP);
    assert!(physics.velocity(late).is_none(), "a deleted object's body is gone");
}

#[test]
fn gravity_comes_from_the_caller() {
    for precision in [Precision::Single, Precision::Double] {
        gravity_comes_from_the_caller_in(precision);
    }
}

fn gravity_comes_from_the_caller_in(precision: Precision) {
    let mut scene = Scene::new();
    let up = crate_box(&mut scene, "Up", 0.0);
    let mut physics = Physics::build(&scene, [0.0, 5.0, 0.0], precision);
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    assert!(y(&scene, up) > 0.5, "upward gravity lifts it: y = {}", y(&scene, up));
}

#[test]
fn double_precision_keeps_a_box_exact_far_from_the_centre() {
    // 1000 km out, a resting box stays put to the millimetre in double precision.
    let far = 1.0e6;
    let mut scene = Scene::new();
    let ground = json!({"collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}});
    let floor = scene.create_object(None, "Floor").unwrap();
    scene.add_component(floor, "collider").unwrap();
    scene.set_component(floor, "collider", ground["collider"].clone()).unwrap();
    scene.set(floor, Transform { position: [far, -0.5, far], rotation: [0.0; 3], scale: [20.0, 1.0, 20.0] }).unwrap();
    let crate_id = crate_box(&mut scene, "Crate", 0.5);
    scene.set(crate_id, Transform { position: [far + 0.25, 0.5, far - 0.25], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Double);
    for _ in 0..120 {
        physics.step(&mut scene, STEP);
    }
    let p = scene.get::<Transform>(crate_id).unwrap().position;
    assert!((p[0] - (far + 0.25)).abs() < 1e-3 && (p[2] - (far - 0.25)).abs() < 1e-3, "it did not drift: {p:?}");
    assert!((p[1] - 0.5).abs() < 0.01, "it rests on the floor: {p:?}");
    assert!(!physics.out_of_range(), "double precision has no range limit");
    let single = Physics::build(&scene, GRAVITY, Precision::Single);
    assert!(single.out_of_range(), "single precision warns this far out");
}

fn character(scene: &mut Scene, x: f64) -> StableId {
    let body = json!({"characterBody": {"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3}});
    let id = object(scene, "Walker", body, [0.0, 1.5, 0.0], [1.0; 3]);
    scene.set(id, Transform { position: [x, 1.5, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    id
}

fn x(scene: &Scene, id: StableId) -> f64 {
    scene.get::<Transform>(id).unwrap().position[0]
}

#[test]
fn a_character_stands_walks_stops_at_a_wall_and_jumps() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        floor(&mut scene);
        let wall = json!({"collider": {"shape": "box", "size": [1, 4, 6], "friction": 0.5, "restitution": 0, "trigger": false}});
        object(&mut scene, "Wall", wall, [3.0, 2.0, 0.0], [1.0; 3]);
        let walker = character(&mut scene, 0.0);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..60 {
            physics.step(&mut scene, STEP);
        }
        assert!((y(&scene, walker) - 0.9).abs() < 0.1, "it stands on the floor: y = {}", y(&scene, walker));
        assert!(physics.grounded().contains(&walker));

        assert!(physics.walk(walker, [2.0, 0.0, 0.0]));
        for _ in 0..120 {
            physics.step(&mut scene, STEP);
        }
        let stopped = x(&scene, walker);
        assert!(stopped > 1.5 && stopped < 2.2, "it walked up to the wall and stopped there: x = {stopped}");

        assert!(physics.walk(walker, [0.0; 3]));
        assert!(physics.jump(walker, 5.0));
        for _ in 0..10 {
            physics.step(&mut scene, STEP);
        }
        assert!(y(&scene, walker) > 1.3, "the jump lifted it: y = {}", y(&scene, walker));
        assert!(!physics.jump(walker, 5.0), "no second jump in the air");
        assert!(!physics.walk(floor_id(&scene), [1.0, 0.0, 0.0]), "only characters walk");
    }
}

/// Steps from a jump at `speed` until the character stands again, with a ceiling a little above
/// its head or none, in the 2D world or the 3D one.
fn steps_to_land(two_d: bool, ceiling: bool, precision: Precision, speed: f32) -> u32 {
    let mut scene = Scene::new();
    let walker = if two_d {
        floor_2d(&mut scene, 0.0);
        if ceiling {
            object(&mut scene, "Ceiling 2D", json!({"collider2d": collider_2d(json!({}))}), [0.0, 1.9, 0.0], [6.0, 1.0, 1.0]);
        }
        let body = json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}});
        object(&mut scene, "Walker 2D", body, [0.0, 0.6, 0.0], [1.0; 3])
    } else {
        floor(&mut scene);
        if ceiling {
            let slab = json!({"collider": {"shape": "box", "size": [6, 1, 6], "friction": 0.5, "restitution": 0, "trigger": false}});
            object(&mut scene, "Ceiling", slab, [0.0, 2.8, 0.0], [1.0; 3]);
        }
        character(&mut scene, 0.0)
    };
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    assert!(physics.grounded().contains(&walker), "it stands before the jump");
    assert!(physics.jump(walker, speed));
    for steps in 1..600 {
        physics.step(&mut scene, STEP);
        if physics.grounded().contains(&walker) {
            return steps;
        }
    }
    panic!("it never landed");
}

#[test]
fn a_head_that_meets_a_ceiling_falls_at_once_instead_of_hanging_there() {
    for precision in [Precision::Single, Precision::Double] {
        for two_d in [false, true] {
            let open = steps_to_land(two_d, false, precision, 8.0);
            let capped = steps_to_land(two_d, true, precision, 8.0);
            assert!(capped * 2 < open, "under a ceiling it lands much sooner ({capped} steps, {open} in the open; 2D {two_d})");
        }
    }
}

/// A character standing on a floor at x = 0, with a wall whose near face is at x = 2.5, in the 2D
/// world or the 3D one; `body` changes the character's fields.
fn walled_character(two_d: bool, body: serde_json::Value) -> (Scene, StableId) {
    let mut scene = Scene::new();
    let walker = if two_d {
        floor_2d(&mut scene, 0.0);
        object(&mut scene, "Wall 2D", json!({"collider2d": collider_2d(json!({}))}), [3.0, 2.0, 0.0], [1.0, 4.0, 1.0]);
        let mut fields = json!({"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2});
        fields.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
        object(&mut scene, "Walker 2D", json!({"characterBody2d": fields}), [0.0, 0.6, 0.0], [1.0; 3])
    } else {
        floor(&mut scene);
        let wall = json!({"collider": {"shape": "box", "size": [1, 4, 6], "friction": 0.5, "restitution": 0, "trigger": false}});
        object(&mut scene, "Wall", wall, [3.0, 2.0, 0.0], [1.0; 3]);
        let mut fields = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
        fields.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
        object(&mut scene, "Walker", json!({"characterBody": fields}), [0.0, 1.0, 0.0], [1.0; 3])
    };
    (scene, walker)
}

#[test]
fn scripts_set_and_add_a_characters_carried_velocity_in_any_direction() {
    for precision in [Precision::Single, Precision::Double] {
        for two_d in [false, true] {
            let (mut scene, walker) = walled_character(two_d, json!({}));
            let mut physics = Physics::build(&scene, GRAVITY, precision);
            for _ in 0..30 {
                physics.step(&mut scene, STEP);
            }
            let standing = y(&scene, walker);
            assert_eq!(physics.character_velocity(walker), Some([0.0; 3]), "standing, it carries nothing (2D {two_d})");

            // Thrown up and toward the wall, without a jump.
            assert!(physics.set_character_velocity(walker, [3.0, 6.0, 0.0], false));
            assert!(!physics.grounded().contains(&walker), "upward speed lifts it off the ground");
            physics.step(&mut scene, STEP);
            let carried = physics.character_velocity(walker).unwrap();
            assert!(carried[1] > 0.0 && carried[1] < 6.0, "gravity takes from what it was given: {carried:?}");
            for _ in 0..10 {
                physics.step(&mut scene, STEP);
            }
            assert!(y(&scene, walker) > standing + 0.3, "it rose: y = {}", y(&scene, walker));
            for _ in 0..120 {
                physics.step(&mut scene, STEP);
            }
            let at = x(&scene, walker);
            assert!(at > 1.5 && at < 2.6, "it flew to the wall: x = {at}");
            assert_eq!(physics.character_velocity(walker).unwrap()[0], 0.0, "the wall took the push away");

            // Pushes add up; a 2D character keeps its depth.
            assert!(physics.set_character_velocity(walker, [-1.0, 0.0, 2.0], false));
            assert!(physics.set_character_velocity(walker, [-1.0, 0.0, 2.0], true));
            let pushed = physics.character_velocity(walker).unwrap();
            assert_eq!(pushed[0], -2.0, "two pushes, twice as fast");
            assert_eq!(pushed[2], if two_d { 0.0 } else { 4.0 }, "Z is carried in 3D only");
            assert_eq!(physics.character_velocities().get(&walker), Some(&pushed));
            assert!(!physics.set_character_velocity(floor_id_any(&scene), [1.0; 3], false), "only characters carry velocity");
        }
    }
}

#[test]
fn a_character_turned_or_flipped_every_frame_moves_as_smoothly_as_one_left_alone() {
    for precision in [Precision::Single, Precision::Double] {
        for two_d in [false, true] {
            let (mut still, still_walker) = walled_character(two_d, json!({}));
            let (mut turned, turned_walker) = walled_character(two_d, json!({}));
            let mut still_physics = Physics::build(&still, GRAVITY, precision);
            let mut turned_physics = Physics::build(&turned, GRAVITY, precision);
            assert!(still_physics.walk(still_walker, [1.0, 0.0, 0.0]) && turned_physics.walk(turned_walker, [1.0, 0.0, 0.0]));
            // Frames come more often than steps, so frames between steps show the walker between
            // its places.
            for frame in 0..40 {
                // A script turns one walker every frame (a mouse look); in 2D it faces the other way.
                let mut transform = turned.get::<Transform>(turned_walker).unwrap().clone();
                if two_d {
                    transform.scale[0] = if frame % 2 == 0 { -1.0 } else { 1.0 };
                } else {
                    transform.rotation[1] += 5.0;
                }
                turned.set(turned_walker, transform).unwrap();
                still_physics.step(&mut still, STEP * 0.3);
                turned_physics.step(&mut turned, STEP * 0.3);
                let (a, b) = (x(&still, still_walker), x(&turned, turned_walker));
                assert!((a - b).abs() < 1e-4, "frame {frame}: the turned walker is where the other is (2D {two_d}): {a} and {b}");
            }
            assert!(x(&turned, turned_walker) > 0.1, "it walked (2D {two_d})");
        }
    }
}

/// Steps until the character, dropped from a height, stands; and the fastest it fell.
fn fall(two_d: bool, body: serde_json::Value, precision: Precision) -> (u32, f32) {
    let (mut scene, walker) = walled_character(two_d, body);
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    assert!(physics.teleport(walker, bayleaf_core::math::DMat4::from_translation(bayleaf_core::math::DVec3::new(0.0, 12.0, 0.0))));
    let mut fastest = 0.0f32;
    for steps in 1..1200 {
        physics.step(&mut scene, STEP);
        fastest = fastest.max(-physics.character_velocity(walker).unwrap()[1]);
        if physics.grounded().contains(&walker) {
            return (steps, fastest);
        }
    }
    panic!("it never landed (2D {two_d})");
}

#[test]
fn a_characters_gravity_scale_and_fall_limit_shape_its_fall() {
    for precision in [Precision::Single, Precision::Double] {
        for two_d in [false, true] {
            let (plain, plain_fastest) = fall(two_d, json!({}), precision);
            let (heavy, _) = fall(two_d, json!({"gravityScale": 2}), precision);
            // Twice the pull falls the same height in 1/sqrt(2) of the time.
            let ratio = f64::from(heavy) / f64::from(plain);
            assert!((ratio - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.08, "twice the gravity: {heavy} steps against {plain} (2D {two_d})");
            let (capped, capped_fastest) = fall(two_d, json!({"maxFallSpeed": 4}), precision);
            assert!(capped_fastest <= 4.0 + 1e-3 && plain_fastest > 4.0, "the limit holds the fall: {capped_fastest} against {plain_fastest}");
            assert!(capped > plain, "so it lands later");
            assert!(fall_or_float(two_d, precision), "with no gravity it stays in the air");
        }
    }
}

/// True when a character with gravity scale 0, dropped from a height, is still in the air a second later.
fn fall_or_float(two_d: bool, precision: Precision) -> bool {
    let (mut scene, walker) = walled_character(two_d, json!({"gravityScale": 0}));
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    assert!(physics.teleport(walker, bayleaf_core::math::DMat4::from_translation(bayleaf_core::math::DVec3::new(0.0, 12.0, 0.0))));
    for _ in 0..60 {
        physics.step(&mut scene, STEP);
    }
    !physics.grounded().contains(&walker) && y(&scene, walker) > 11.0
}

/// The floor of either world.
fn floor_id_any(scene: &Scene) -> StableId {
    scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id).is_some_and(|n| n.starts_with("Floor"))).unwrap()
}

fn floor_id(scene: &Scene) -> StableId {
    scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some("Floor")).unwrap()
}

#[test]
fn rays_hit_colliders_but_not_triggers_or_the_caster() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let floor = floor(&mut scene);
        let zone = json!({"collider": {"shape": "box", "size": [4, 1, 4], "friction": 0.5, "restitution": 0, "trigger": true}});
        object(&mut scene, "Zone", zone, [0.0, 2.0, 0.0], [1.0; 3]);
        let ball = crate_box(&mut scene, "Ball", 4.0);
        let physics = Physics::build(&scene, GRAVITY, precision);
        let down = bayleaf_core::math::DVec3::NEG_Y;
        let hit = physics.raycast(bayleaf_core::math::DVec3::new(0.0, 10.0, 0.0), down, 100.0, super::Filter::skipping(ball)).unwrap();
        assert_eq!(hit.object, floor, "the trigger and the caster's own box are left out");
        assert!((hit.distance - 10.0).abs() < 1e-3 && hit.normal.y > 0.99, "{hit:?}");
        let blocked = physics.raycast(bayleaf_core::math::DVec3::new(0.0, 10.0, 0.0), down, 100.0, super::Filter::ALL).unwrap();
        assert_eq!(blocked.object, ball, "without leaving it out, the box is hit first");
        assert!(physics.raycast(bayleaf_core::math::DVec3::new(0.0, 10.0, 0.0), down, 3.0, super::Filter::ALL).is_none(), "nothing within 3 units");
    }
}

#[test]
fn a_plane_collider_turns_with_its_object_and_ends_at_its_edges() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        // An XY plane, 4 by 4, on an object turned to lie flat: a floor at y = 0.
        let plane = json!({"collider": {"shape": "plane", "plane": "xy", "size": [4, 4, 9], "friction": 0.5, "restitution": 0, "trigger": false}});
        let floor = object(&mut scene, "Floor", plane, [0.0; 3], [1.0; 3]);
        scene.set(floor, Transform { position: [0.0; 3], rotation: [-90.0, 0.0, 0.0], scale: [1.0; 3] }).unwrap();
        let on = crate_box(&mut scene, "On", 2.0);
        let past = crate_box(&mut scene, "Past", 2.0);
        scene.set(past, Transform { position: [3.0, 2.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..180 {
            physics.step(&mut scene, STEP);
        }
        assert!((y(&scene, on) - 0.5).abs() < 0.05, "a crate rests on the plane: y = {}", y(&scene, on));
        assert!(y(&scene, past) < -1.0, "one beside its edge falls past: y = {}", y(&scene, past));
        let down = physics.raycast(bayleaf_core::math::DVec3::new(1.0, 5.0, 1.0), bayleaf_core::math::DVec3::NEG_Y, 100.0, super::Filter::ALL);
        assert!(down.is_some_and(|hit| hit.object == floor && (hit.distance - 5.0).abs() < 1e-3), "a ray meets its face: {down:?}");
    }
}

#[test]
fn rays_meet_a_model_collider_in_its_dent_and_a_convex_one_over_it() {
    use bayleaf_assets::collision::ColliderMesh;
    // A unit cube with the corner facing the ray pulled in to its middle.
    let mut positions: Vec<[f32; 3]> = (0..8).map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1].map(|b| b as f32 - 0.5)).collect();
    positions[7] = [0.0; 3];
    let faces: [[u32; 4]; 6] = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    let indices: Vec<u32> = faces.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
    let mut models = super::ColliderModels::new();
    models.insert("mesh:dent.glb".to_owned(), ColliderMesh::surface(&positions, &indices).unwrap());
    models.insert("convex:dent.glb".to_owned(), ColliderMesh::convex(&positions).unwrap());
    let worlds = super::Worlds { three: true, two: false };
    for precision in [Precision::Single, Precision::Double] {
        let distance_as = |shape: &str, model: &str| -> f64 {
            let mut scene = Scene::new();
            let collider = json!({"collider": {"shape": shape, "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false, "model": model}});
            object(&mut scene, "Rock", collider, [0.0; 3], [2.0; 3]);
            let extras = super::Extras { models: models.clone(), ..Default::default() };
            let physics = Physics::build_with(&scene, GRAVITY, precision, worlds, extras);
            let along = bayleaf_core::math::DVec3::splat(-1.0);
            physics.raycast(bayleaf_core::math::DVec3::splat(3.0), along, 100.0, super::Filter::ALL).map_or(f64::INFINITY, |hit| hit.distance)
        };
        let (surface, convex, plain) = (distance_as("mesh", "dent.glb"), distance_as("convex", "dent.glb"), distance_as("box", ""));
        assert!(plain < convex && convex < surface, "the box's corner, then the convex shape over the dent, then the dent: {plain}, {convex}, {surface}");
        assert!((surface - 3.0 * 3f64.sqrt()).abs() < 1e-3, "the ray reaches the dent at the middle of the scaled model: {surface}");
        assert!((distance_as("mesh", "gone.glb") - plain).abs() < 1e-9, "a model collider without its model is a box of its size");
    }
}

#[test]
fn a_surface_made_for_an_object_is_fixed_ground_in_its_place_and_scale() {
    use bayleaf_assets::collision::ColliderMesh;
    // A square 2 across on the object's XZ plane, at its height 1.
    let positions = [[-1.0, 1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]];
    let surface = ColliderMesh::surface(&positions, &[0, 1, 2, 0, 2, 3]).unwrap();
    let worlds = super::Worlds { three: true, two: false };
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let road = object(&mut scene, "Road", json!({}), [5.0, 0.0, 0.0], [1.0, 2.0, 1.0]);
        let down = |physics: &Physics, x: f64| {
            physics.raycast(bayleaf_core::math::DVec3::new(x, 10.0, 0.0), bayleaf_core::math::DVec3::NEG_Y, 100.0, super::Filter::ALL)
        };
        let without = Physics::build_with(&scene, GRAVITY, precision, worlds, super::Extras::default());
        assert!(down(&without, 5.0).is_none(), "an object without a collider or a surface is not met");
        let mut extras = super::Extras::default();
        extras.surfaces.insert(road, surface.clone());
        let physics = Physics::build_with(&scene, GRAVITY, precision, worlds, extras);
        let hit = down(&physics, 5.5).unwrap();
        assert_eq!(hit.object, road);
        assert!((hit.point.y - 2.0).abs() < 1e-3, "at its height, scaled by the object: {hit:?}");
        assert!(down(&physics, 7.0).is_none(), "only as wide as its triangles");
    }
}

fn joint(kind: &str, connected: &str, anchor: [f32; 3], axis: [f32; 3]) -> serde_json::Value {
    json!({"kind": kind, "connected": connected, "anchor": anchor, "axis": axis, "limited": false, "lower": -45, "upper": 45, "motorSpeed": 0, "motorForce": 0})
}

/// A box with a Rigid Body, a Collider and `joint`, at `position`.
fn jointed(scene: &mut Scene, name: &str, joint: serde_json::Value, position: [f32; 3]) -> StableId {
    let body = json!({
        "rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false},
        "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false},
        "joint": joint,
    });
    object(scene, name, body, position, [1.0; 3])
}

fn world_point(scene: &Scene, id: StableId, local: [f64; 3]) -> bayleaf_core::math::DVec3 {
    scene.world_matrix(id).unwrap().transform_point3(local.into())
}

#[test]
fn a_hinge_to_the_world_keeps_its_anchor_while_the_box_swings_down() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        // Hinged at its left edge about Z, like a door on its side.
        let door = jointed(&mut scene, "Door", joint("hinge", "", [-0.5, 0.0, 0.0], [0.0, 0.0, 1.0]), [0.0, 2.0, 0.0]);
        let anchor = world_point(&scene, door, [-0.5, 0.0, 0.0]);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        let (mut lowest, mut drift) = (f64::MAX, 0.0f64);
        for _ in 0..60 {
            physics.step(&mut scene, STEP);
            lowest = lowest.min(y(&scene, door));
            drift = drift.max(world_point(&scene, door, [-0.5, 0.0, 0.0]).distance(anchor));
        }
        // A pendulum: it swings down through the bottom (centre 0.5 below the hinge) and back up.
        assert!(drift < 0.05, "the hinge holds: it moved {drift}");
        assert!(lowest < 1.6 && lowest > 1.3, "the box swings down about it, no further: lowest y = {lowest}");
    }
}

#[test]
fn a_fixed_joint_carries_one_box_with_another_and_a_slider_stops_at_its_limit() {
    let mut scene = Scene::new();
    // Weightless, so only the push moves them.
    let leader = object(
        &mut scene,
        "Leader",
        json!({"rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 0, "lockRotation": false}, "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}}),
        [0.0, 5.0, 0.0],
        [1.0; 3],
    );
    let follower = jointed(&mut scene, "Follower", joint("fixed", "Leader", [0.0; 3], [0.0, 1.0, 0.0]), [2.0, 5.0, 0.0]);
    scene.set_component(follower, "rigidBody", json!({"kind": "dynamic", "mass": 1, "gravityScale": 0, "lockRotation": false})).unwrap();
    // A slider hanging under gravity, free to slide down half a unit along Y.
    let mut slider = joint("slider", "", [0.0; 3], [0.0, 1.0, 0.0]);
    slider["limited"] = json!(true);
    slider["lower"] = json!(-0.5);
    slider["upper"] = json!(0.0);
    let drawer = jointed(&mut scene, "Drawer", slider, [10.0, 5.0, 0.0]);
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    physics.apply_impulse(leader, [3.0, 0.0, 0.0]);
    for _ in 0..60 {
        physics.step(&mut scene, STEP);
    }
    let leader_x = scene.get::<Transform>(leader).unwrap().position[0];
    let follower_x = scene.get::<Transform>(follower).unwrap().position[0];
    assert!(leader_x > 0.5, "the push moved the leader: x = {leader_x}");
    assert!((follower_x - leader_x - 2.0).abs() < 0.1, "the follower kept its place beside it: {leader_x} and {follower_x}");
    let drop = 5.0 - y(&scene, drawer);
    assert!(drop > 0.4 && drop < 0.6, "the drawer slid down to its limit: {drop}");
}

#[test]
fn a_hinge_motor_turns_the_box_and_follows_a_changed_speed() {
    let mut scene = Scene::new();
    let mut motorised = joint("hinge", "", [0.0; 3], [0.0, 1.0, 0.0]);
    motorised["motorSpeed"] = json!(90);
    motorised["motorForce"] = json!(100);
    let wheel = jointed(&mut scene, "Wheel", motorised, [0.0, 5.0, 0.0]);
    scene.set_component(wheel, "rigidBody", json!({"kind": "dynamic", "mass": 1, "gravityScale": 0, "lockRotation": false})).unwrap();
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    let yaw = |scene: &Scene| scene.get::<Transform>(wheel).unwrap().rotation[1];
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    let turned = yaw(&scene);
    assert!(turned > 20.0, "the motor turns it the way it says: {turned}");
    // Stopping the motor, while playing, is seen by the joint.
    let mut stopped: serde_json::Value = scene.component(wheel, "joint").unwrap();
    stopped["motorSpeed"] = json!(0);
    stopped["motorForce"] = json!(1000);
    scene.set_component(wheel, "joint", stopped).unwrap();
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    let before = yaw(&scene);
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    assert!((yaw(&scene) - before).abs() < 10.0, "at speed 0 the motor holds it still: {before} then {}", yaw(&scene));
}

/// Columns of boxes, a little off and turned, that fall over into each other, and a chain of
/// hinged boxes swinging through them: enough contacts and joints for Rapier's parallel stages.
fn tumbling_pile() -> bayleaf_scene::doc::SceneDoc {
    let mut scene = Scene::new();
    floor(&mut scene);
    for k in 0..400_usize {
        let (column, layer) = (k / 8, k % 8);
        let jitter = |seed: usize| ((seed * 7919) % 41) as f64 / 100.0 - 0.2;
        let id = crate_box(&mut scene, &format!("Box {k}"), 0.0);
        let position = [(column % 7) as f64 * 1.25 - 4.0 + jitter(k), 0.6 + layer as f64 * 1.1, (column / 7) as f64 * 1.25 - 4.0 + jitter(k + 17)];
        scene.set(id, Transform { position, rotation: [0.0, ((k * 37) % 90) as f32, 0.0], scale: [1.0; 3] }).unwrap();
    }
    for link in 0..6 {
        let connected = if link == 0 { String::new() } else { format!("Link {}", link - 1) };
        let hinge = joint("hinge", &connected, [-0.6, 0.0, 0.0], [0.0, 0.0, 1.0]);
        jointed(&mut scene, &format!("Link {link}"), hinge, [-3.0 + link as f32 * 1.2, 11.0, 0.0]);
    }
    // And in the 2D world, its own Rapier build: leaning columns of boxes and circles that topple.
    floor_2d(&mut scene, 0.0);
    for k in 0..120_usize {
        let shape = if k % 3 == 0 { json!({"shape": "circle"}) } else { json!({}) };
        let id = body_2d(&mut scene, &format!("Flat {k}"), shape, 0.6 + (k % 10) as f32 * 1.05, 0.0);
        let x = (k / 10) as f64 * 1.1 - 6.0 + (k % 10) as f64 * 0.12;
        scene.set(id, Transform { position: [x, 0.6 + (k % 10) as f64 * 1.05, 0.0], rotation: [0.0, 0.0, ((k * 23) % 40) as f32], scale: [1.0; 3] }).unwrap();
    }
    scene.to_doc()
}

/// Every object's place, as bits, and the contacts by object index, after `steps` steps on
/// `threads` workers (`None`: the shared pool).
fn run_pile(doc: &bayleaf_scene::doc::SceneDoc, precision: Precision, threads: Option<usize>, steps: usize) -> (Vec<u64>, Vec<(usize, usize, ContactKind)>) {
    let mut scene = Scene::from_doc(doc).unwrap();
    let order: Vec<StableId> = scene.world_matrices().into_iter().map(|(id, _)| id).collect();
    let index = |id: StableId| order.iter().position(|o| *o == id).unwrap();
    let mut physics = Physics::build(&scene, GRAVITY, precision);
    if let Some(threads) = threads {
        let made = physics.set_threads(threads);
        assert!(made == threads || (cfg!(target_arch = "wasm32") && made == 1), "asked for {threads} threads, got {made}");
    }
    let mut contacts = Vec::new();
    for _ in 0..steps {
        contacts.extend(physics.step(&mut scene, STEP).into_iter().map(|c| (index(c.object), index(c.other), c.kind)));
    }
    let places = order
        .iter()
        .flat_map(|id| {
            let t = scene.get::<Transform>(*id).unwrap();
            t.position.map(f64::to_bits).into_iter().chain(t.rotation.map(|r| u64::from(r.to_bits())))
        })
        .collect();
    (places, contacts)
}

#[test]
fn the_same_scene_steps_to_the_same_places_on_any_number_of_threads() {
    let doc = tumbling_pile();
    for precision in [Precision::Single, Precision::Double] {
        let first = run_pile(&doc, precision, None, 150);
        assert!(first.1.len() > 400, "the pile collides: {} contacts", first.1.len());
        assert_eq!(run_pile(&doc, precision, None, 150), first, "{precision:?}: a second run reads the same");
        for threads in [1, 3, 8] {
            assert!(run_pile(&doc, precision, Some(threads), 150) == first, "{precision:?}: {threads} threads read the same");
        }
    }
}

fn z(scene: &Scene, id: StableId) -> f64 {
    scene.get::<Transform>(id).unwrap().position[2]
}

/// A unit 2D box collider with the fields of `changes` changed.
fn collider_2d(changes: serde_json::Value) -> serde_json::Value {
    let mut collider = json!({"shape": "box", "size": [1, 1], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
    for (field, value) in changes.as_object().unwrap() {
        collider[field] = value.clone();
    }
    collider
}

/// A wide static 2D floor whose top is at y = 0, at depth `depth`.
fn floor_2d(scene: &mut Scene, depth: f32) -> StableId {
    object(scene, "Floor 2D", json!({"collider2d": collider_2d(json!({}))}), [0.0, -0.5, depth], [20.0, 1.0, 1.0])
}

/// A dynamic 2D body with a collider changed by `changes`, at height `height` and depth `depth`.
fn body_2d(scene: &mut Scene, name: &str, changes: serde_json::Value, height: f32, depth: f32) -> StableId {
    let components = json!({"rigidBody2d": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider2d": collider_2d(changes)});
    object(scene, name, components, [0.0, height, depth], [1.0; 3])
}

#[test]
fn bodies_in_2d_meet_whatever_their_depth_keep_it_and_leave_3d_bodies_alone() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let floor = floor_2d(&mut scene, -3.0);
        let ball = body_2d(&mut scene, "Ball", json!({"shape": "circle"}), 3.0, 5.0);
        let crate_id = crate_box(&mut scene, "Crate 3D", 3.0);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        let mut contacts = Vec::new();
        for _ in 0..180 {
            contacts.extend(physics.step(&mut scene, STEP));
        }
        assert!((y(&scene, ball) - 0.5).abs() < 0.05, "the ball rests on the floor at another depth: y = {}", y(&scene, ball));
        assert_eq!(z(&scene, ball), 5.0, "it keeps its depth");
        assert!(contacts.iter().any(|c| c.object == ball && c.other == floor && c.kind == ContactKind::CollisionStart));
        assert!(y(&scene, crate_id) < -1.0, "a 3D body falls through the 2D floor: y = {}", y(&scene, crate_id));
        assert!(physics.apply_impulse(ball, [0.0, 0.0, 50.0]), "2D bodies take pushes");
        for _ in 0..30 {
            physics.step(&mut scene, STEP);
        }
        assert_eq!(z(&scene, ball), 5.0, "a push along Z does not move it off its depth");
    }
}

#[test]
fn a_character_2d_stands_walks_along_x_stops_at_a_wall_and_jumps_keeping_its_depth() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        floor_2d(&mut scene, 0.0);
        object(&mut scene, "Wall 2D", json!({"collider2d": collider_2d(json!({}))}), [3.0, 2.0, 0.0], [1.0, 4.0, 1.0]);
        let body = json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}});
        let walker = object(&mut scene, "Walker 2D", body, [0.0, 1.5, 2.0], [1.0; 3]);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..60 {
            physics.step(&mut scene, STEP);
        }
        assert!((y(&scene, walker) - 0.5).abs() < 0.1, "it stands on the floor: y = {}", y(&scene, walker));
        assert!(physics.is_character(walker) && physics.grounded().contains(&walker));

        assert!(physics.walk(walker, [2.0, 0.0, 9.0]));
        for _ in 0..120 {
            physics.step(&mut scene, STEP);
        }
        let stopped = x(&scene, walker);
        assert!(stopped > 2.0 && stopped < 2.6, "it walked up to the wall and stopped there: x = {stopped}");
        assert_eq!(z(&scene, walker), 2.0, "it keeps its depth");

        assert!(physics.walk(walker, [0.0; 3]));
        assert!(physics.jump(walker, 5.0));
        for _ in 0..10 {
            physics.step(&mut scene, STEP);
        }
        assert!(y(&scene, walker) > 0.9, "the jump lifted it: y = {}", y(&scene, walker));
        assert!(!physics.jump(walker, 5.0), "no second jump in the air");
    }
}

/// A static 2D ledge 4 wide and 0.2 thick, its top at y = 2, solid from the side `angle` turns
/// its up to when `one_way`.
fn ledge_2d(scene: &mut Scene, one_way: bool, angle: f32) -> StableId {
    let collider = collider_2d(json!({"oneWay": one_way, "oneWayAngle": angle}));
    object(scene, "Ledge", json!({"collider2d": collider}), [0.0, 1.9, 0.0], [4.0, 0.2, 1.0])
}

#[test]
fn bodies_pass_up_through_a_one_way_ledge_and_land_on_its_top() {
    for precision in [Precision::Single, Precision::Double] {
        // Thrown up from under it: through a one-way ledge, it falls back onto its top; a plain one
        // stops it below.
        for one_way in [true, false] {
            let mut scene = Scene::new();
            floor_2d(&mut scene, 0.0);
            ledge_2d(&mut scene, one_way, 0.0);
            let ball = body_2d(&mut scene, "Ball", json!({"shape": "circle", "size": [0.5, 0.5]}), 0.25, 0.0);
            let mut physics = Physics::build(&scene, GRAVITY, precision);
            physics.step(&mut scene, STEP);
            assert!(physics.set_velocity(ball, [0.0, 10.0, 0.0]));
            for _ in 0..180 {
                physics.step(&mut scene, STEP);
            }
            if one_way {
                assert!((y(&scene, ball) - 2.25).abs() < 0.05, "it went through and rests on the ledge: y = {}", y(&scene, ball));
            } else {
                assert!(y(&scene, ball) < 1.0, "a plain ledge stops it from below: y = {}", y(&scene, ball));
            }
        }
    }
}

#[test]
fn a_one_way_ledge_is_solid_only_on_the_side_its_angle_turns_to() {
    // Turned half round, its solid side faces down: a ball dropped on it from above falls through.
    let mut scene = Scene::new();
    floor_2d(&mut scene, 0.0);
    ledge_2d(&mut scene, true, 180.0);
    let ball = body_2d(&mut scene, "Ball", json!({"shape": "circle", "size": [0.5, 0.5]}), 4.0, 0.0);
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    for _ in 0..180 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, ball) - 0.25).abs() < 0.05, "it fell through onto the floor: y = {}", y(&scene, ball));
}

#[test]
fn a_character_2d_jumps_up_through_a_one_way_ledge_and_stands_on_it() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        floor_2d(&mut scene, 0.0);
        ledge_2d(&mut scene, true, 0.0);
        let body = json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}});
        let walker = object(&mut scene, "Walker 2D", body, [0.0, 0.6, 0.0], [1.0; 3]);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..30 {
            physics.step(&mut scene, STEP);
        }
        assert!(physics.jump(walker, 9.0), "it stands on the floor first");
        for _ in 0..180 {
            physics.step(&mut scene, STEP);
        }
        assert!((y(&scene, walker) - 2.5).abs() < 0.1, "it went up through the ledge and stands on it: y = {}", y(&scene, walker));
        assert!(physics.grounded().contains(&walker));
    }
}

#[test]
fn a_character_2d_drops_down_through_a_one_way_ledge_when_asked_and_not_through_a_plain_one() {
    for precision in [Precision::Single, Precision::Double] {
        for one_way in [true, false] {
            let mut scene = Scene::new();
            floor_2d(&mut scene, 0.0);
            ledge_2d(&mut scene, one_way, 0.0);
            let body = json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}});
            let walker = object(&mut scene, "Walker 2D", body, [0.0, 2.6, 0.0], [1.0; 3]);
            let mut physics = Physics::build(&scene, GRAVITY, precision);
            for _ in 0..60 {
                physics.step(&mut scene, STEP);
            }
            assert!((y(&scene, walker) - 2.5).abs() < 0.1, "it stands on the ledge first: y = {}", y(&scene, walker));
            assert!(physics.drop_through(walker, 0.25));
            for _ in 0..120 {
                physics.step(&mut scene, STEP);
            }
            if one_way {
                assert!((y(&scene, walker) - 0.5).abs() < 0.1, "it dropped through onto the floor: y = {}", y(&scene, walker));
            } else {
                assert!((y(&scene, walker) - 2.5).abs() < 0.1, "a plain ledge holds it: y = {}", y(&scene, walker));
            }
        }
        // Without asking, it stays on the one-way ledge.
        let mut scene = Scene::new();
        floor_2d(&mut scene, 0.0);
        let ledge = ledge_2d(&mut scene, true, 0.0);
        let walker = object(
            &mut scene,
            "Walker 2D",
            json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}}),
            [0.0, 2.6, 0.0],
            [1.0; 3],
        );
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..180 {
            physics.step(&mut scene, STEP);
        }
        assert!((y(&scene, walker) - 2.5).abs() < 0.1, "y = {}", y(&scene, walker));
        assert!(!physics.drop_through(ledge, 0.25), "only a character drops through");
    }
}

#[test]
fn a_tile_maps_one_way_tiles_let_bodies_up_through_hold_them_on_top_and_let_a_character_drop_through() {
    use bayleaf_scene::tiles::{OneWayTile, TileSet};
    let tiles = TileSet { solid: vec![0, 1], one_way: vec![OneWayTile { tile: 1, angle: 0.0 }], ..TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    let mut scene = Scene::new();
    // A solid floor row at y = -1 to 0, and a one-way row at y = 2 to 3, both from x = -4 to 4.
    let cells: Vec<[i32; 3]> = [(-1, 0), (2, 1)].into_iter().flat_map(|(y, tile)| (-4..4).map(move |x| [x, y, tile])).collect();
    object(
        &mut scene,
        "Ground",
        json!({"tileMap": {"tileSet": "tiles/ground.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "cells": cells}}),
        [0.0; 3],
        [1.0; 3],
    );
    let ball = body_2d(&mut scene, "Ball", json!({"shape": "circle", "size": [0.5, 0.5]}), 0.25, 0.0);
    let walker = object(
        &mut scene,
        "Walker 2D",
        json!({"characterBody2d": {"height": 1.0, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}}),
        [2.0, 3.6, 0.0],
        [1.0; 3],
    );
    let only_2d = super::Worlds { three: false, two: true };
    let sets: super::TileSets = [("tiles/ground.btileset".to_owned(), std::sync::Arc::new(tiles))].into();
    let mut physics = Physics::build_with(&scene, GRAVITY, Precision::Single, only_2d, super::Extras { tile_sets: sets, ..Default::default() });
    physics.step(&mut scene, STEP);
    assert!(physics.set_velocity(ball, [0.0, 12.0, 0.0]));
    for _ in 0..180 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, ball) - 3.25).abs() < 0.05, "it went up through the one-way tiles and rests on them: y = {}", y(&scene, ball));
    assert!((y(&scene, walker) - 3.5).abs() < 0.1, "the character stands on them: y = {}", y(&scene, walker));
    assert!(physics.drop_through(walker, 0.25));
    for _ in 0..120 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, walker) - 0.5).abs() < 0.1, "and drops through them onto the solid row: y = {}", y(&scene, walker));
}

#[test]
fn polygons_and_offset_shapes_rest_where_their_outlines_touch_the_floor() {
    let mut scene = Scene::new();
    floor_2d(&mut scene, 0.0);
    floor(&mut scene);
    // A triangle with its base 0.5 below the object's place, and boxes whose centre is 1 above it.
    let triangle = body_2d(&mut scene, "Triangle", json!({"shape": "polygon", "points": [[-0.5, -0.5], [0.5, -0.5], [0, 0.5]]}), 3.0, 0.0);
    let raised = body_2d(&mut scene, "Raised", json!({"offset": [0, 1]}), 3.0, 0.0);
    let raised_3d = object(
        &mut scene,
        "Raised 3D",
        json!({"rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": true}, "collider": {"shape": "box", "size": [1, 1, 1], "offset": [0, 1, 0], "friction": 0.5, "restitution": 0, "trigger": false}}),
        [4.0, 3.0, 0.0],
        [1.0; 3],
    );
    scene.set(raised, Transform { position: [-4.0, 3.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    for _ in 0..240 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, triangle) - 0.5).abs() < 0.05, "the triangle stands on its base: y = {}", y(&scene, triangle));
    assert!((y(&scene, raised) + 0.5).abs() < 0.05, "the raised box rests on its shape, below its place: y = {}", y(&scene, raised));
    assert!((y(&scene, raised_3d) + 0.5).abs() < 0.05, "the same in 3D: y = {}", y(&scene, raised_3d));
}

#[test]
fn rays_in_2d_hit_shapes_at_any_depth_but_not_along_z() {
    let mut scene = Scene::new();
    let floor = floor_2d(&mut scene, -2.0);
    let physics = Physics::build_worlds(&scene, GRAVITY, Precision::Single, super::Worlds { three: false, two: true });
    let down = physics.raycast([0.0, 10.0, 7.0].into(), [0.0, -2.0, 0.0].into(), 100.0, super::Filter::ALL).expect("the floor is under the ray");
    assert_eq!(down.object, floor);
    assert!((down.distance - 10.0).abs() < 1e-3, "{}", down.distance);
    assert!(down.normal.y > 0.99, "{:?}", down.normal);
    let slanted = physics.raycast([0.0, 10.0, 0.0].into(), [0.0, -1.0, 1.0].into(), 100.0, super::Filter::ALL).expect("a slanted ray meets it too");
    assert!(slanted.distance > down.distance && (slanted.point.y).abs() < 1e-3, "the distance runs along the ray: {slanted:?}");
    assert!(
        physics.raycast([0.0, -0.5, 10.0].into(), [0.0, 0.0, -1.0].into(), 100.0, super::Filter::ALL).is_none(),
        "a ray along Z has no length on the plane"
    );
}

#[test]
fn cast_shapes_stop_where_they_first_touch_in_3d_and_on_the_plane() {
    use super::CastShape;
    use bayleaf_core::math::{DQuat, DVec3};
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        floor(&mut scene);
        let flat = floor_2d(&mut scene, -2.0);
        let three = Physics::build_worlds(&scene, GRAVITY, precision, super::Worlds { three: true, two: false });
        let down = DVec3::NEG_Y;
        let cast = |physics: &Physics, shape, origin: [f64; 3], turn| physics.shape_cast(shape, origin.into(), turn, down, 100.0, super::Filter::ALL);
        let ball = cast(&three, CastShape::Ball(0.5), [0.0, 10.0, 0.0], DQuat::IDENTITY).expect("the floor is under the ball");
        assert!((ball.distance - 9.5).abs() < 1e-3, "the ball stops with its side on the floor: {ball:?}");
        assert!(ball.point.y.abs() < 1e-3 && ball.normal.y > 0.99, "it touches the top: {ball:?}");
        let flat_box = cast(&three, CastShape::Box(DVec3::new(1.0, 0.25, 1.0)), [0.0, 10.0, 0.0], DQuat::IDENTITY).unwrap();
        let tipped = cast(&three, CastShape::Box(DVec3::new(1.0, 0.25, 1.0)), [0.0, 10.0, 0.0], DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4)).unwrap();
        assert!(tipped.distance < flat_box.distance - 0.5, "a box on its corner reaches lower: {tipped:?} {flat_box:?}");
        let inside = cast(&three, CastShape::Ball(0.5), [0.0, -0.2, 0.0], DQuat::IDENTITY).expect("it starts in the floor");
        assert!(inside.distance.abs() < 1e-6, "a shape that starts touching hits at once: {inside:?}");

        let two = Physics::build_worlds(&scene, GRAVITY, precision, super::Worlds { three: false, two: true });
        let circle = cast(&two, CastShape::Ball(0.5), [0.0, 10.0, 7.0], DQuat::IDENTITY).expect("the 2D floor is met at any depth");
        assert_eq!(circle.object, flat);
        assert!((circle.distance - ball.distance).abs() < 1e-3 && (circle.point.z - 7.0).abs() < 1e-6, "as in 3D, at the ball's depth: {circle:?}");
        let capsule = cast(&two, CastShape::Capsule(0.5, 0.25), [0.0, 10.0, 0.0], DQuat::IDENTITY).unwrap();
        assert!(capsule.distance < circle.distance, "the taller capsule touches sooner: {capsule:?}");
        let tipped_2d = cast(&two, CastShape::Box(DVec3::new(1.0, 0.25, 1.0)), [0.0, 10.0, 0.0], DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4)).unwrap();
        assert!((tipped_2d.distance - tipped.distance).abs() < 1e-2, "a box turned on the plane meets it by its outline: {tipped_2d:?}");
        assert!(
            two.shape_cast(CastShape::Ball(0.5), DVec3::new(0.0, 10.0, 7.0), DQuat::IDENTITY, DVec3::NEG_Z, 100.0, super::Filter::ALL).is_none(),
            "no length on the plane"
        );
        assert!(
            three.shape_cast(CastShape::Ball(-1.0), DVec3::Y, DQuat::IDENTITY, down, 100.0, super::Filter::ALL).is_none(),
            "a shape of no size casts nothing"
        );
    }
}

#[test]
fn areas_gather_every_collider_in_them_and_all_hits_come_nearest_first() {
    use super::CastShape;
    use bayleaf_core::math::{DQuat, DVec3};
    let solid = |size: [f32; 3], trigger: bool| json!({"collider": {"shape": "box", "size": size, "friction": 0.5, "restitution": 0, "trigger": trigger}});
    let flat = |trigger: bool| json!({"collider2d": collider_2d(json!({"trigger": trigger}))});
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let floor = floor(&mut scene);
        let near = object(&mut scene, "Near", solid([1.0; 3], false), [0.0, 2.0, 0.0], [1.0; 3]);
        let far = object(&mut scene, "Far", solid([1.0; 3], false), [0.0, 5.0, 0.0], [1.0; 3]);
        object(&mut scene, "Zone", solid([3.0; 3], true), [0.0, 3.0, 0.0], [1.0; 3]);
        let aside = object(&mut scene, "Aside", solid([1.0; 3], false), [8.0, 2.0, 0.0], [1.0; 3]);
        let physics = Physics::build_worlds(&scene, GRAVITY, precision, super::Worlds { three: true, two: false });

        let around = physics.overlap(CastShape::Ball(3.5), DVec3::new(0.0, 3.0, 0.0), DQuat::IDENTITY, super::Filter::ALL, 100);
        assert!(around.contains(&near) && around.contains(&far) && around.contains(&floor), "{around:?}");
        assert!(!around.contains(&aside), "what is outside is left out, triggers too: {around:?}");
        assert_eq!(around.len(), 3, "each object once: {around:?}");
        let thin = physics.overlap(CastShape::Box(DVec3::new(0.1, 0.1, 5.0)), DVec3::new(0.0, 2.0, 0.0), DQuat::IDENTITY, super::Filter::skipping(near), 100);
        assert!(thin.is_empty(), "the caller's own body is left out: {thin:?}");
        // Laid along X, a long box reaches the one aside.
        let turned = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let long = physics.overlap(CastShape::Box(DVec3::new(0.1, 0.1, 5.0)), DVec3::new(4.0, 2.0, 0.0), turned, super::Filter::ALL, 100);
        assert!(long.contains(&aside) && long.contains(&near), "{long:?}");

        let down = physics.raycast_all(DVec3::new(0.0, 10.0, 0.0), DVec3::NEG_Y, 100.0, super::Filter::ALL, 100);
        let order: Vec<StableId> = down.iter().map(|h| h.object).collect();
        assert_eq!(order, [far, near, floor], "nearest first, triggers left out");
        assert!(down.windows(2).all(|w| w[0].distance < w[1].distance));
        assert_eq!(physics.raycast_all(DVec3::new(0.0, 10.0, 0.0), DVec3::NEG_Y, 100.0, super::Filter::ALL, 2).len(), 2, "no more than asked for");
        let swept: Vec<StableId> = physics
            .shape_cast_all(CastShape::Ball(0.25), DVec3::new(0.0, 10.0, 0.0), DQuat::IDENTITY, DVec3::NEG_Y, 100.0, super::Filter::skipping(far))
            .map(|h| h.object)
            .collect();
        assert_eq!(swept, [near, floor], "a moving shape meets each in turn");
        assert!(physics.overlap(CastShape::Ball(f64::NAN), DVec3::ZERO, DQuat::IDENTITY, super::Filter::ALL, 100).is_empty());

        let mut plane = Scene::new();
        let ground = floor_2d(&mut plane, -2.0);
        let block = object(&mut plane, "Block", flat(false), [0.0, 2.0, 9.0], [1.0; 3]);
        object(&mut plane, "Sensor", flat(true), [0.0, 4.0, 0.0], [1.0; 3]);
        let two = Physics::build_worlds(&plane, GRAVITY, precision, super::Worlds { three: false, two: true });
        let circle = two.overlap(CastShape::Ball(1.0), DVec3::new(0.0, 2.5, -30.0), DQuat::IDENTITY, super::Filter::ALL, 100);
        assert_eq!(circle, [block], "2D bodies are met at any depth: {circle:?}");
        let through: Vec<StableId> =
            two.raycast_all(DVec3::new(0.0, 10.0, 0.0), DVec3::NEG_Y, 100.0, super::Filter::ALL, 100).iter().map(|h| h.object).collect();
        assert_eq!(through, [block, ground]);
    }
}

#[test]
fn layers_that_do_not_meet_pass_through_each_other_and_queries_look_on_theirs() {
    use super::{Extras, Filter, LayerTable};
    use bayleaf_core::math::DVec3;
    use bayleaf_scene::components::Layer;
    // Layer 4 meets every layer but 0, where the floor is.
    let mut meets = [u32::MAX; 32];
    meets[4] &= !1;
    let table = LayerTable::new(meets);
    assert_eq!(table.meets_of(0) & (1 << 4), 0, "a pair meets only when both say so");
    for precision in [Precision::Single, Precision::Double] {
        for two in [false, true] {
            let mut scene = Scene::new();
            let floor = if two { floor_2d(&mut scene, 0.0) } else { floor(&mut scene) };
            let body = |name: &str, x: f32| {
                let falling = if two {
                    json!({"rigidBody2d": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider2d": collider_2d(json!({}))})
                } else {
                    json!({"rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}})
                };
                (falling, [x, 3.0, 0.0], name.to_owned())
            };
            let (falling, at, name) = body("Kept", -3.0);
            let kept = object(&mut scene, &name, falling, at, [1.0; 3]);
            let (falling, at, name) = body("Ghost", 3.0);
            let ghost = object(&mut scene, &name, falling, at, [1.0; 3]);
            scene.set(ghost, Layer(4)).unwrap();
            let worlds = super::Worlds { three: !two, two };
            let mut physics = Physics::build_with(&scene, GRAVITY, precision, worlds, Extras { layers: table, ..Default::default() });

            let only_4 = Filter { layers: 1 << 4, ..Filter::ALL };
            let down = |x: f64, filter| physics.raycast(DVec3::new(x, 10.0, 0.0), DVec3::NEG_Y, 100.0, filter).map(|h| h.object);
            assert_eq!(down(3.0, only_4), Some(ghost), "a ray on layer 4 sees only what is there");
            assert_eq!(down(-3.0, only_4), None);
            assert_eq!(down(-3.0, Filter { layers: 1, ..Filter::ALL }), Some(kept));

            let mut contacts = Vec::new();
            for _ in 0..120 {
                contacts.extend(physics.step(&mut scene, STEP));
            }
            assert!((y(&scene, kept) - 0.5).abs() < 0.05, "a body on the floor's layer lands on it");
            assert!(y(&scene, ghost) < -2.0, "a body on a layer that does not meet the floor's falls through it");
            assert!(!contacts.iter().any(|c| c.object == ghost && c.other == floor), "and nothing tells of a touch");

            // Moved to the floor's layer, it lands as well.
            scene.set(ghost, Layer(0)).unwrap();
            scene.set(ghost, Transform { position: [3.0, 3.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
            for _ in 0..120 {
                physics.step(&mut scene, STEP);
            }
            assert!((y(&scene, ghost) - 0.5).abs() < 0.05, "a layer changed in play takes effect");
        }
    }
}

fn joint_2d(kind: &str, anchor: [f32; 2], angle: f32) -> serde_json::Value {
    json!({"kind": kind, "connected": "", "anchor": anchor, "angle": angle, "limited": false, "lower": -45, "upper": 45, "motorSpeed": 0, "motorForce": 0})
}

/// A dynamic 2D box held by `joint`, at `position`.
fn jointed_2d(scene: &mut Scene, name: &str, joint: serde_json::Value, position: [f32; 3]) -> StableId {
    let components = json!({
        "rigidBody2d": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false},
        "collider2d": collider_2d(json!({})),
        "joint2d": joint,
    });
    object(scene, name, components, position, [1.0; 3])
}

#[test]
fn joints_in_2d_hold_their_anchor_on_the_plane_and_slide_along_their_angle() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        // Hinged at its left edge, at a depth of its own.
        let bob = jointed_2d(&mut scene, "Bob", joint_2d("hinge", [-0.5, 0.0], 0.0), [0.0, 2.0, 4.0]);
        let anchor = world_point(&scene, bob, [-0.5, 0.0, 0.0]);
        // A slider up and to the right, free to slide one unit back down along it.
        let mut slider = joint_2d("slider", [0.0, 0.0], 45.0);
        slider["limited"] = json!(true);
        slider["lower"] = json!(-1.0);
        slider["upper"] = json!(0.0);
        let lift = jointed_2d(&mut scene, "Lift", slider, [10.0, 5.0, 0.0]);
        // Weightless, held fast to a cart that a push moves.
        let weightless = json!({"kind": "dynamic", "mass": 1, "gravityScale": 0, "lockRotation": false});
        let cart = object(&mut scene, "Cart", json!({"rigidBody2d": weightless, "collider2d": collider_2d(json!({}))}), [20.0, 5.0, 0.0], [1.0; 3]);
        let mut fixed = joint_2d("fixed", [0.0, 0.0], 0.0);
        fixed["connected"] = json!("Cart");
        let load = jointed_2d(&mut scene, "Load", fixed, [22.0, 5.0, 0.0]);
        scene.set_component(load, "rigidBody2d", weightless).unwrap();
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        assert!(physics.apply_impulse(cart, [3.0, 0.0, 0.0]));
        let (mut lowest, mut drift) = (f64::MAX, 0.0f64);
        for _ in 0..120 {
            physics.step(&mut scene, STEP);
            lowest = lowest.min(y(&scene, bob));
            drift = drift.max(world_point(&scene, bob, [-0.5, 0.0, 0.0]).distance(anchor));
        }
        assert!(drift < 0.05, "the hinge holds: it moved {drift}");
        assert!(lowest < 1.6 && lowest > 1.3, "the box swings down about it, no further: lowest y = {lowest}");
        assert_eq!(z(&scene, bob), 4.0, "it keeps its depth");
        let moved = scene.get::<Transform>(lift).unwrap().position;
        let (dx, dy) = (moved[0] - 10.0, moved[1] - 5.0);
        assert!(dy < -0.5, "the lift slid down: {dx}, {dy}");
        assert!((dx - dy).abs() < 0.05, "along its diagonal only: {dx}, {dy}");
        assert!((dx.hypot(dy) - 1.0).abs() < 0.1, "as far as its limit: {}", dx.hypot(dy));
        let (cart_x, load_x) = (scene.get::<Transform>(cart).unwrap().position[0], scene.get::<Transform>(load).unwrap().position[0]);
        assert!(cart_x > 20.5, "the push moved the cart: x = {cart_x}");
        assert!((load_x - cart_x - 2.0).abs() < 0.1, "the load kept its place beside it: {cart_x} and {load_x}");
    }
}

#[test]
fn a_tile_maps_solid_tiles_hold_bodies_up_and_its_other_tiles_let_them_through() {
    let tiles = bayleaf_scene::tiles::TileSet { solid: vec![0], ..bayleaf_scene::tiles::TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    let mut scene = Scene::new();
    // Cells of half a unit at twice the scale: a floor from x = -4 to 4 whose top is at y = 0,
    // but for the two cells over x = 0 to 2, which hold the tile that is not solid.
    let cells: Vec<[i32; 3]> = (-4..4).map(|x| [x, -1, if x == 0 || x == 1 { 1 } else { 0 }]).collect();
    let map = object(
        &mut scene,
        "Ground",
        json!({"tileMap": {"tileSet": "tiles/ground.btileset", "cellSize": [0.5, 0.5], "color": [1, 1, 1, 1], "cells": cells}}),
        [0.0, 0.0, 0.0],
        [2.0, 2.0, 1.0],
    );
    let held = body_2d(&mut scene, "Held", json!({}), 2.0, 0.0);
    scene.set(held, Transform { position: [-2.0, 2.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let through = body_2d(&mut scene, "Through", json!({"size": [0.8, 0.8]}), 2.0, 0.0);
    scene.set(through, Transform { position: [1.0, 2.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let only_2d = super::Worlds { three: false, two: true };
    let sets: super::TileSets = [("tiles/ground.btileset".to_owned(), std::sync::Arc::new(tiles))].into();
    let mut physics = Physics::build_with(&scene, GRAVITY, Precision::Single, only_2d, super::Extras { tile_sets: sets, ..Default::default() });
    let hit = physics.raycast([-3.0, 5.0, 0.0].into(), [0.0, -1.0, 0.0].into(), 10.0, super::Filter::ALL).expect("the ray meets the map");
    assert!(hit.object == map && hit.point.y.abs() < 1e-3, "on its top, as the map: {hit:?}");
    let mut contacts = Vec::new();
    for _ in 0..120 {
        contacts.extend(physics.step(&mut scene, STEP));
    }
    assert!((y(&scene, held) - 0.5).abs() < 0.05, "the box rests on the solid tiles: {}", y(&scene, held));
    assert!(y(&scene, through) < -1.0, "the other falls through the tiles that are not solid: {}", y(&scene, through));
    assert!(contacts.iter().any(|c| c.object == held && c.other == map && c.kind == ContactKind::CollisionStart), "and says it met the map");
    // A map without its tile set has nothing to collide with.
    let mut bare = Physics::build_worlds(&scene, GRAVITY, Precision::Single, only_2d);
    assert!(bare.raycast([-3.0, 5.0, 0.0].into(), [0.0, -1.0, 0.0].into(), 10.0, super::Filter::ALL).is_none_or(|h| h.object != map));
    bare.step(&mut scene, STEP);
}

#[test]
fn an_isometric_map_s_solid_cells_are_diamonds_and_a_layer_that_does_not_collide_lets_bodies_through() {
    let tiles = bayleaf_scene::tiles::TileSet { solid: vec![0], ..bayleaf_scene::tiles::TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    let mut scene = Scene::new();
    // Cell (0, 0)'s diamond is 2 wide and 1 tall, its top corner at (0, 1); cell (3, -3) is at x = 6.
    let layers = json!([{"name": "Ground", "cells": [[0, 0, 0]]}, {"name": "Decor", "collides": false, "cells": [[3, -3, 0]]}]);
    let map = object(
        &mut scene,
        "Diamonds",
        json!({"tileMap": {"tileSet": "tiles/ground.btileset", "cellSize": [2, 1], "color": [1, 1, 1, 1], "grid": "isometric", "tileLayers": layers}}),
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
    );
    let through = body_2d(&mut scene, "Through", json!({"size": [0.5, 0.5]}), 1.0, 0.0);
    scene.set(through, Transform { position: [6.0, 3.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let only_2d = super::Worlds { three: false, two: true };
    let sets: super::TileSets = [("tiles/ground.btileset".to_owned(), std::sync::Arc::new(tiles))].into();
    let mut physics = Physics::build_with(&scene, GRAVITY, Precision::Single, only_2d, super::Extras { tile_sets: sets, ..Default::default() });
    let down = |physics: &Physics, x: f64| physics.raycast([x, 5.0, 0.0].into(), [0.0, -1.0, 0.0].into(), 10.0, super::Filter::ALL);
    let top = down(&physics, 0.0).expect("the ray meets the diamond");
    assert!(top.object == map && (top.point.y - 1.0).abs() < 1e-3, "at its top corner: {top:?}");
    let side = down(&physics, 0.5).expect("and its sloping side");
    assert!((side.point.y - 0.75).abs() < 1e-3, "a diamond, not the box around it: {side:?}");
    assert!(down(&physics, 6.0).is_none_or(|h| h.object != map), "the layer that does not collide has no collider");
    for _ in 0..60 {
        physics.step(&mut scene, STEP);
    }
    assert!(y(&scene, through) < 0.0, "a body falls through it: {}", y(&scene, through));
}

#[test]
fn a_body_moved_by_a_script_goes_on_from_its_new_place() {
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        floor(&mut scene);
        floor_2d(&mut scene, 0.0);
        let box_3d = crate_box(&mut scene, "Crate", 1.0);
        let box_2d = body_2d(&mut scene, "Crate 2D", json!({}), 1.0, 0.0);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..60 {
            physics.step(&mut scene, STEP);
        }
        // A respawn: Set Position puts each object far to the side and up in the air.
        for id in [box_3d, box_2d] {
            scene.set(id, Transform { position: [6.0, 4.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        }
        for _ in 0..10 {
            physics.step(&mut scene, STEP);
        }
        for id in [box_3d, box_2d] {
            let at = scene.get::<Transform>(id).unwrap().position;
            assert!((at[0] - 6.0).abs() < 0.05, "it stays where it was put across: {at:?}");
            assert!(at[1] < 4.0 && at[1] > 2.0, "and falls from there, not from where it was: {at:?}");
        }
    }
}

#[test]
fn bodies_move_smoothly_when_frames_come_more_often_than_steps() {
    // A screen at 165 frames a second against 60 steps: shown only where each step leaves it, a
    // body stands still for some frames and jumps in others.
    let frame = 1.0 / 165.0;
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let box_3d = crate_box(&mut scene, "Crate", 2.0);
        let box_2d = body_2d(&mut scene, "Crate 2D", json!({}), 2.0, 0.0);
        let mut physics = Physics::build(&scene, [0.0; 3], precision);
        for id in [box_3d, box_2d] {
            assert!(physics.set_velocity(id, [3.0, 0.0, 0.0]));
        }
        let mut last = [x(&scene, box_3d), x(&scene, box_2d)];
        for n in 0..90 {
            physics.step(&mut scene, frame);
            let now = [x(&scene, box_3d), x(&scene, box_2d)];
            for (before, after) in last.iter().zip(now) {
                let moved = (after - before) / (3.0 * f64::from(frame));
                assert!((0.8..1.2).contains(&moved), "frame {n} moves it by its speed's share of the frame, not {moved:.2} of it");
            }
            last = now;
        }
    }
}

#[test]
fn a_bridge_of_hinged_planks_hangs_still() {
    // Thirteen planks hinged edge to edge, hanging in a shallow curve from the world at one end to
    // a fixed post at the other, as a rope bridge between islands.
    for precision in [Precision::Single, Precision::Double] {
        let mut scene = Scene::new();
        let mut hinge = [0.0_f32, 0.0, 0.0];
        let mut planks = Vec::new();
        for k in 0..13 {
            let slope = (0.03 * (k as f32 - 6.0)).atan();
            let along = [0.0, slope.sin(), -slope.cos()];
            let centre = [0.0, hinge[1] + 0.48 * along[1], hinge[2] + 0.48 * along[2]];
            let connected = if k == 0 { String::new() } else { format!("Plank {k}") };
            let body = json!({
                "rigidBody": {"kind": "dynamic", "mass": 0.4, "gravityScale": 1, "lockRotation": false},
                "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.9, "restitution": 0, "trigger": false},
                "joint": joint("hinge", &connected, [0.0, 0.0, 0.5], [1.0, 0.0, 0.0]),
            });
            let id = object(&mut scene, &format!("Plank {}", k + 1), body, centre, [2.4, 0.16, 0.96]);
            let mut placed = scene.get::<Transform>(id).unwrap().clone();
            placed.rotation = [slope.to_degrees(), 0.0, 0.0];
            scene.set(id, placed).unwrap();
            planks.push(id);
            hinge = [0.0, hinge[1] + along[1], hinge[2] + along[2]];
        }
        let post = json!({"rigidBody": {"kind": "static", "mass": 1, "gravityScale": 1, "lockRotation": false},
            "joint": joint("hinge", "Plank 13", [0.0; 3], [1.0, 0.0, 0.0])});
        object(&mut scene, "Post", post, hinge, [1.0; 3]);
        let mut physics = Physics::build(&scene, GRAVITY, precision);
        for _ in 0..180 {
            physics.step(&mut scene, STEP);
        }
        let (mut low, mut high, mut steepest) = (f64::MAX, f64::MIN, 0.0_f32);
        for _ in 0..60 {
            physics.step(&mut scene, STEP);
            let middle = y(&scene, planks[6]);
            (low, high) = (low.min(middle), high.max(middle));
            for id in &planks {
                steepest = steepest.max(scene.get::<Transform>(*id).unwrap().rotation[0].abs());
            }
        }
        assert!(high - low < 0.15, "the middle stays nearly still, not bouncing from {low:.2} to {high:.2}");
        assert!(steepest < 25.0, "no plank flips or kicks: one turned {steepest:.0} degrees");
    }
}

#[test]
fn a_body_whose_kind_changes_in_play_follows_its_transform_then_falls_then_follows_again() {
    let mut scene = Scene::new();
    let held = object(
        &mut scene,
        "Held",
        json!({"rigidBody": {"kind": "kinematic", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}}),
        [0.0, 5.0, 0.0],
        [1.0; 3],
    );
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, held) - 5.0).abs() < 1e-6, "kinematic: it stays where its transform is");
    scene.set_component(held, "rigidBody", json!({"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false})).unwrap();
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    let fallen = y(&scene, held);
    assert!(fallen < 4.0, "made dynamic, it falls: y = {fallen}");
    scene.set_component(held, "rigidBody", json!({"kind": "kinematic", "mass": 1, "gravityScale": 1, "lockRotation": false})).unwrap();
    scene.set(held, Transform { position: [3.0, 6.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    for _ in 0..30 {
        physics.step(&mut scene, STEP);
    }
    assert!((y(&scene, held) - 6.0).abs() < 1e-6, "kinematic again, it stays where it is put");
    let ray = physics.raycast([3.0, 10.0, 0.0].into(), [0.0, -1.0, 0.0].into(), 20.0, super::Filter::ALL).expect("its body is there");
    assert!((ray.point.y - 6.5).abs() < 0.05, "and its body with it: {}", ray.point.y);
}

#[test]
fn a_limited_ball_joint_holds_its_turn_and_a_joint_takes_the_one_of_its_name_beside_it_first() {
    let mut scene = Scene::new();
    // Two hanging boxes on balls to the world, one let swing up to 10 degrees, one free.
    let hang = |scene: &mut Scene, name: &str, x: f32, limited: bool| {
        let mut ball = joint("ball", "", [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
        ball["limited"] = json!(limited);
        ball["lower"] = json!(-10);
        ball["upper"] = json!(10);
        let id = jointed(scene, name, ball, [x, 3.0, 0.0]);
        scene.set(id, Transform { position: [f64::from(x), 3.0, 0.0], rotation: [0.0, 0.0, 60.0], scale: [1.0; 3] }).unwrap();
        id
    };
    let (stiff, loose) = (hang(&mut scene, "Stiff", 0.0, true), hang(&mut scene, "Loose", 5.0, false));
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    for _ in 0..90 {
        physics.step(&mut scene, STEP);
    }
    let turn = |id: StableId| scene.get::<Transform>(id).unwrap().rotation[2].abs();
    assert!(turn(stiff) > 40.0, "the limit holds the stiff box near the turn it was joined in: {}", turn(stiff));
    assert!(turn(loose) < turn(stiff) - 10.0, "the free one swings down further: {}", turn(loose));

    // Two pairs named alike: each follower holds on to the leader under its own parent.
    let mut scene = Scene::new();
    let mut followers = Vec::new();
    for (i, x) in [0.0f32, 10.0].into_iter().enumerate() {
        let group = scene.create_object(None, &format!("Group {i}")).unwrap();
        let leader = object(
            &mut scene,
            "Leader",
            json!({"rigidBody": {"kind": "static", "mass": 1, "gravityScale": 1, "lockRotation": false}, "collider": {"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}}),
            [x, 5.0, 0.0],
            [1.0; 3],
        );
        scene.reparent(leader, Some(group), None).unwrap();
        let follower = jointed(&mut scene, "Follower", joint("ball", "Leader", [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [x + 1.0, 5.0, 0.0]);
        scene.reparent(follower, Some(group), None).unwrap();
        followers.push((follower, x));
    }
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    for _ in 0..60 {
        physics.step(&mut scene, STEP);
    }
    for (follower, x) in followers {
        let anchor = world_point(&scene, follower, [-1.0, 0.0, 0.0]);
        assert!((anchor.x - f64::from(x)).abs() < 0.1 && (anchor.y - 5.0).abs() < 0.1, "held by its own leader at x = {x}: {anchor}");
    }
}

#[test]
fn a_floor_under_an_object_switched_off_loses_its_body_and_gets_it_back_where_it_is() {
    let mut scene = Scene::new();
    let room = scene.create_object(None, "Room").unwrap();
    let floor = floor(&mut scene);
    scene.reparent(floor, Some(room), None).unwrap();
    let crate_id = crate_box(&mut scene, "Crate", 1.0);
    let mut physics = Physics::build(&scene, GRAVITY, Precision::Single);
    let down = bayleaf_core::math::DVec3::NEG_Y;
    let from = bayleaf_core::math::DVec3::new(5.0, 10.0, 5.0);
    assert!(physics.raycast(from, down, 100.0, super::Filter::ALL).is_some_and(|hit| hit.object == floor));
    scene.set_active(room, false).unwrap();
    physics.sync(&scene);
    assert!(physics.raycast(from, down, 100.0, super::Filter::ALL).is_none(), "a ray passes where the floor was, before any step");
    for _ in 0..60 {
        physics.step(&mut scene, STEP);
    }
    assert!(y(&scene, crate_id) < -0.5, "the crate fell through: y = {}", y(&scene, crate_id));
    scene.set_active(room, true).unwrap();
    physics.sync(&scene);
    let hit = physics.raycast(from, down, 100.0, super::Filter::ALL);
    assert!(hit.as_ref().is_some_and(|hit| hit.object == floor), "the floor is back: {hit:?} {} bodies", physics.len());
}

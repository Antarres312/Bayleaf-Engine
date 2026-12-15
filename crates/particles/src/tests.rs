use bayleaf_core::StableId;
use bayleaf_core::math::Vec3;
use bayleaf_render::{CameraView, NoAssets};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{ColorKey, ParticleEmitter, SizeKey, Transform};
use serde_json::json;

use crate::{Particles, color_at, size_at};

fn scene_with(emitter: serde_json::Value) -> (Scene, StableId) {
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Sparks").unwrap();
    let mut value = serde_json::to_value(ParticleEmitter::default()).unwrap();
    for (key, v) in emitter.as_object().unwrap() {
        value[key] = v.clone();
    }
    scene.add_component(id, "particleEmitter").unwrap();
    scene.set_component(id, "particleEmitter", value).unwrap();
    (scene, id)
}

fn run(particles: &mut Particles, scene: &Scene, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as usize {
        particles.step(scene, 1.0 / 60.0);
    }
}

fn camera() -> CameraView {
    CameraView::look_at(Vec3::new(0.0, 1.0, 6.0), Vec3::ZERO, 50.0, 1.0)
}

#[test]
fn a_cone_emits_at_its_rate_upwards_and_particles_live_out_their_lives() {
    let (scene, id) = scene_with(json!({"rate": 20.0, "lifetime": [5.0, 5.0], "speed": [2.0, 2.0]}));
    let mut particles = Particles::new();
    run(&mut particles, &scene, 1.0);
    let count = particles.count(Some(id));
    assert!((15..=25).contains(&count), "about 20 in a second: {count}");
    let items = particles.draw_items(&scene, &camera(), &mut NoAssets, false);
    assert_eq!(items.len(), count, "one item a particle");
    let mean_y: f32 = items.iter().map(|i| i.model.w_axis.y).sum::<f32>() / count as f32;
    assert!(mean_y > -0.5, "they rise from the emitter: {mean_y}");

    // Stopped, nothing new starts; after the longest life, none are left.
    particles.stop(id);
    run(&mut particles, &scene, 5.5);
    assert_eq!(particles.count(Some(id)), 0);
}

#[test]
fn an_emitter_keeps_within_its_most_particles_and_a_burst_starts_many_at_once() {
    let (scene, id) = scene_with(json!({"rate": 1000.0, "maxParticles": 50, "lifetime": [10.0, 10.0]}));
    let mut particles = Particles::new();
    run(&mut particles, &scene, 1.0);
    assert_eq!(particles.count(Some(id)), 50, "never more than its most");

    let (scene, id) = scene_with(json!({"rate": 0.0, "playing": false}));
    let mut particles = Particles::new();
    particles.step(&scene, 0.0);
    particles.burst(&scene, id, 30);
    assert_eq!(particles.count(Some(id)), 30, "a burst from a stopped emitter");
    particles.restart(id);
    assert_eq!(particles.count(Some(id)), 0, "restart takes them away");
}

#[test]
fn an_emitter_that_does_not_loop_stops_after_one_cycle() {
    let (scene, id) = scene_with(json!({"looping": false, "duration": 0.5, "rate": 10.0, "lifetime": [0.2, 0.2]}));
    let mut particles = Particles::new();
    run(&mut particles, &scene, 0.25);
    assert!(particles.is_playing(id));
    run(&mut particles, &scene, 1.0);
    assert!(!particles.is_playing(id), "one cycle, then it stops");
    assert_eq!(particles.count(Some(id)), 0);
}

#[test]
fn local_particles_move_with_their_object_and_world_ones_stay() {
    let moved = |space: &str| {
        let (mut scene, id) = scene_with(json!({"space": space, "rate": 0.0, "speed": [0.0, 0.0], "lifetime": [10.0, 10.0], "shape": "point"}));
        let mut particles = Particles::new();
        particles.step(&scene, 0.0);
        particles.burst(&scene, id, 1);
        let before = particles.draw_items(&scene, &camera(), &mut NoAssets, false)[0].model.w_axis;
        scene.set(id, Transform { position: [3.0, 0.0, 0.0], ..Transform::default() }).unwrap();
        let after = particles.draw_items(&scene, &camera(), &mut NoAssets, false)[0].model.w_axis;
        after.x - before.x
    };
    assert!((moved("local") - 3.0).abs() < 1e-3, "a local particle follows its object");
    assert!(moved("world").abs() < 1e-3, "a world particle stays where it started");
}

#[test]
fn sprites_face_the_camera_and_flipbooks_move_through_their_frames() {
    let (scene, id) =
        scene_with(json!({"rate": 0.0, "speed": [0.0, 0.0], "lifetime": [1.0, 1.0], "flipbookColumns": 2, "flipbookRows": 2, "blend": "additive"}));
    let mut particles = Particles::new();
    particles.step(&scene, 0.0);
    particles.burst(&scene, id, 1);
    let cam = camera();
    let first = particles.draw_items(&scene, &cam, &mut NoAssets, false).remove(0);
    // The quad's +Z (its facing) points back towards the camera.
    let facing = first.model.z_axis.truncate().normalize();
    let to_camera = Vec3::new(cam.view.x_axis.z, cam.view.y_axis.z, cam.view.z_axis.z);
    assert!(facing.dot(to_camera) > 0.99, "faces the camera");
    assert!(first.additive && first.unlit);
    assert_eq!(first.uv_rect, [0.0, 0.0, 0.5, 0.5], "the first frame at the start of its life");
    for _ in 0..48 {
        particles.step(&scene, 1.0 / 60.0);
    }
    let later = particles.draw_items(&scene, &cam, &mut NoAssets, false).remove(0);
    assert_ne!(later.uv_rect, first.uv_rect, "a later frame later in its life");
}

#[test]
fn a_surface_emitter_starts_its_particles_on_its_mesh_and_curves_set_size_and_colour() {
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Box").unwrap();
    scene.add_component(id, "mesh").unwrap();
    let emitter = ParticleEmitter {
        shape: "surface".to_owned(),
        rate: 0.0,
        burst: 200,
        speed: [0.0, 0.0],
        gravity: 0.0,
        size_keys: vec![SizeKey { at: 0.0, size: 2.0 }, SizeKey { at: 1.0, size: 4.0 }],
        color_keys: vec![ColorKey { at: 0.0, color: [1.0, 0.0, 0.0, 1.0] }, ColorKey { at: 1.0, color: [0.0, 0.0, 1.0, 1.0] }],
        ..ParticleEmitter::default()
    };
    scene.add_component(id, "particleEmitter").unwrap();
    scene.set_component(id, "particleEmitter", serde_json::to_value(&emitter).unwrap()).unwrap();
    let mut particles = Particles::new();
    particles.step(&scene, 0.001);
    let positions = particles.positions(id);
    assert_eq!(positions.len(), 200);
    // On the unit cube's surface: one coordinate is at its face, none beyond.
    assert!(positions.iter().all(|p| p.abs().max_element() > 0.499 && p.abs().max_element() < 0.501), "on the faces: {:?}", &positions[..3]);
    assert!(positions.iter().any(|p| p.x > 0.49) && positions.iter().any(|p| p.y < -0.49), "over every face, not one");
    // Halfway through the life, halfway along each curve.
    assert!((size_at(&emitter, 0.5) - 3.0).abs() < 1e-5);
    let middle = color_at(&emitter, 0.5);
    assert!((middle.x - 0.5).abs() < 1e-5 && (middle.z - 0.5).abs() < 1e-5);
    // Without points, start, middle and end.
    let plain = ParticleEmitter::default();
    assert!((size_at(&plain, 0.0) - plain.start_size).abs() < 1e-6);
}

/// Without the 3D path a game's particles draw with its sprites: over a sprite of a lower layer and
/// under one of a higher. Skips without a GPU, unless `BAYLEAF_GPU_REQUIRED=1`.
#[test]
fn without_3d_drawing_particles_draw_among_sprites_by_their_layer() {
    use bayleaf_core::math::DVec3;
    use bayleaf_render::{Effects, FrameOptions, HeadlessGpu, RenderError, ShadowSettings, extract};

    let gpu = match HeadlessGpu::new().map(|gpu| gpu.with_paths(&[bayleaf_render2d::path])) {
        Ok(gpu) => gpu,
        Err(RenderError::NoGpu(reason)) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => {
            eprintln!("skipped: no graphics adapter ({reason})");
            return;
        }
        Err(error) => panic!("graphics adapter required: {error}"),
    };
    let options = FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: ShadowSettings::DEFAULT, effects: Effects::DEFAULT };
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    // A red sprite filling the view, and white particles held at its middle.
    let white = json!([1.0, 1.0, 1.0, 1.0]);
    let (mut scene, id) = scene_with(json!({
        "rate": 0.0, "burst": 20, "speed": [0.0, 0.0], "lifetime": [60.0, 60.0], "looping": false, "duration": 60.0,
        "startSize": 3.0, "middleSize": 3.0, "endSize": 3.0, "startColor": white, "middleColor": white, "endColor": white,
    }));
    let sprite = scene.create_object(None, "Ground").unwrap();
    scene.add_component(sprite, "sprite").unwrap();
    scene.set_component(sprite, "sprite", json!({"color": [1, 0, 0, 1], "size": [20, 20]})).unwrap();
    let middle = |scene: &Scene, particles: &Particles| {
        let mut frame = extract(scene, camera, options);
        frame.items.extend(particles.draw_items(scene, &frame.camera, &mut NoAssets, true));
        gpu.render(&frame, 32, 32).unwrap().pixel(16, 16).unwrap()
    };
    let mut particles = Particles::new();
    run(&mut particles, &scene, 0.1);
    assert!(particles.count(Some(id)) > 0);

    let layer = |scene: &mut Scene, layer: i32| {
        let mut value = serde_json::to_value(scene.get::<ParticleEmitter>(id).unwrap()).unwrap();
        value["layer"] = json!(layer);
        scene.set_component(id, "particleEmitter", value).unwrap();
    };
    layer(&mut scene, 1);
    let over = middle(&scene, &particles);
    assert!(over[1] > 200 && over[2] > 200, "particles of a higher layer cover the sprite: {over:?}");
    layer(&mut scene, -1);
    let under = middle(&scene, &particles);
    assert!(under[0] > 200 && under[1] < 60, "the sprite covers particles of a lower layer: {under:?}");
}

#[test]
fn an_emitter_on_the_gpu_keeps_more_particles_than_the_cpu_may_and_leaves_drawing_them_to_the_gpu() {
    let many = json!({"rate": 15_000.0, "maxParticles": 20_000, "lifetime": [5.0, 5.0], "onGpu": true});
    let (mut scene, id) = scene_with(many);
    let mut particles = Particles::new();
    run(&mut particles, &scene, 1.0);
    let count = particles.count(Some(id));
    assert!(count > bayleaf_scene::components::MAX_PARTICLES as usize, "more alive than an emitter on the CPU may keep: {count}");
    // Drawn by the GPU: no item a particle, one system holding them all.
    assert!(particles.draw_items(&scene, &camera(), &mut NoAssets, false).is_empty());
    let systems = particles.systems(&scene, &camera(), &mut NoAssets, false);
    assert_eq!(systems.len(), 1);
    let alive = systems[0].ring.slots.iter().filter(|p| p.alive(systems[0].time)).count();
    assert_eq!(alive, count, "the system holds every particle alive");
    // A game drawing them as sprites draws them from here instead.
    assert!(particles.systems(&scene, &camera(), &mut NoAssets, true).is_empty());
    assert!(!particles.draw_items(&scene, &camera(), &mut NoAssets, true).is_empty());
    // As many are refused on the CPU.
    let mut value = scene.component(id, "particleEmitter").unwrap();
    value["onGpu"] = json!(false);
    assert!(scene.set_component(id, "particleEmitter", value).is_err(), "the CPU keeps at most {}", bayleaf_scene::components::MAX_PARTICLES);
}

#[test]
fn particles_on_the_gpu_move_as_those_on_the_cpu_do() {
    let settings = |gpu: bool| json!({"rate": 0.0, "burst": 200, "lifetime": [3.0, 3.0], "speed": [2.0, 4.0], "gravity": 0.2, "drag": 0.8, "onGpu": gpu});
    let mean_height = |gpu: bool| {
        let (scene, id) = scene_with(settings(gpu));
        let mut particles = Particles::new();
        particles.step(&scene, 0.0);
        particles.burst(&scene, id, 200);
        run(&mut particles, &scene, 1.0);
        // Drawn as sprites, those on the GPU come back as items, moved as the GPU moves them.
        let items = particles.draw_items(&scene, &camera(), &mut NoAssets, true);
        assert!(items.len() >= 200, "{} alive", items.len());
        items.iter().map(|i| i.model.w_axis.y).sum::<f32>() / items.len() as f32
    };
    let (cpu, gpu) = (mean_height(false), mean_height(true));
    assert!(gpu > 0.5, "they rose: {gpu}");
    assert!((cpu - gpu).abs() < 0.1 * cpu.abs().max(0.1), "the GPU's motion agrees with the CPU's steps: {gpu} against {cpu}");
}

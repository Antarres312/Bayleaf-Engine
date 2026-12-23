//! The renderer's pictures, drawn on the GPU with the 3D and 2D paths: lights, shadows, materials,
//! models, the sky, post-processing and sprites among 3D shapes. They skip without a GPU, unless
//! `BAYLEAF_GPU_REQUIRED=1`.

/// The paths every picture here is drawn with.
const PATHS: &[bayleaf_render::path::PathMaker] = &[bayleaf_render3d::path, bayleaf_render2d::path];

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec2, Vec3, Vec4};
use bayleaf_scene::Scene;
use serde_json::json;

use std::sync::Arc;

use bayleaf_graph::{Graph, Link, PinRef};

use bayleaf_render::material::{CATALOG, compile};
use bayleaf_render::{CameraView, FrameOptions, HeadlessGpu, RenderError, ShadowSettings, extract, extract_with, pick};

fn object(scene: &mut Scene, component: &str, value: serde_json::Value, position: [f32; 3], rotation: [f32; 3]) -> StableId {
    let id = scene.create_object(None, component).unwrap();
    scene.add_component(id, component).unwrap();
    scene.set_component(id, component, value).unwrap();
    scene.set_component(id, "transform", json!({"position": position, "rotation": rotation, "scale": [1, 1, 1]})).unwrap();
    id
}

fn mesh(scene: &mut Scene, shape: &str, position: [f32; 3]) -> StableId {
    let model = bayleaf_scene::components::Shape::named(shape).unwrap().model();
    object(scene, "mesh", json!({"model": model, "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5}), position, [0.0; 3])
}

const OPTIONS: FrameOptions = FrameOptions::DEFAULT;

/// Renders on the GPU when one is available. Set `BAYLEAF_GPU_REQUIRED=1` to fail instead of skip.
fn gpu() -> Option<HeadlessGpu> {
    match HeadlessGpu::new().map(|gpu| gpu.with_paths(PATHS)) {
        Ok(gpu) => {
            // A device the driver lost fails whatever the test does next, often with an error
            // about the first thing made after (wgpu reports nothing when it is lost): say so.
            gpu.device.set_device_lost_callback(|reason, message| eprintln!("the GPU device was lost ({reason:?}: {message}); rerun the test"));
            Some(gpu)
        }
        Err(RenderError::NoGpu(reason)) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => {
            eprintln!("skipped: no graphics adapter ({reason})");
            None
        }
        Err(error) => panic!("graphics adapter required: {error}"),
    }
}

fn brightness(p: [u8; 4]) -> u32 {
    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
}

#[test]
fn a_lit_cube_is_drawn_over_the_background() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    // Light from straight ahead of the camera.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let image = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let center = image.pixel(32, 32).unwrap();
    let corner = image.pixel(1, 1).unwrap();
    assert!(brightness(center) > brightness(corner) + 60, "centre {center:?} is not brighter than background {corner:?}");
}

#[test]
fn the_wind_sways_an_item_only_once_time_runs_and_terrain_normal_maps_are_valid_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let still = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let mut windy = extract(&scene, camera, OPTIONS);
    for item in &mut windy.items {
        item.look.wind = 1.0;
    }
    assert!(gpu.render(&windy, 64, 64).unwrap().pixels == still.pixels, "at time 0 it stands still");
    windy.time = 0.8;
    assert!(gpu.render(&windy, 64, 64).unwrap().pixels != still.pixels, "later the wind has moved it");

    // A Terrain layer with a normal map: the splat material reads the maps' image in slot 4.
    let mut layer = bayleaf_scene::terrain::TerrainLayer::new("Rock", [0.5, 0.5, 0.5, 1.0]);
    layer.normal = "rock-normal.png".to_owned();
    let material = Arc::new(bayleaf_render::splat::splat_material(&[layer]));
    let bumps = bayleaf_assets::Image::new(3, 2, 2, vec![255, 128, 200, 255, 0, 128, 200, 255, 128, 255, 200, 255, 128, 0, 200, 255]);
    let atlas = Arc::new(bayleaf_render::splat::normal_atlas(&[Some(&bumps)], 5));
    let mut ground = extract(&scene, camera, OPTIONS);
    for item in &mut ground.items {
        item.material = Some(Arc::clone(&material));
        item.textures = vec![None, None, None, None, Some(Arc::clone(&atlas))];
    }
    gpu.render(&ground, 32, 32).unwrap_or_else(|e| panic!("the GPU refused the splat shader with normal maps: {e}\n{}", material.surface));
}

#[test]
fn faces_turned_toward_the_light_are_brighter() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    // Light travelling toward −X, so the sphere's +X side is lit.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0, 90.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 2.5), Vec3::ZERO, 40.0, 1.0);
    let image = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let lit = image.pixel(44, 32).unwrap();
    let dark = image.pixel(20, 32).unwrap();
    assert!(brightness(lit) > brightness(dark), "lit side {lit:?} not brighter than {dark:?}");
}

/// Gives one material for every material path, or only for the one path named.
struct Materials(Option<&'static str>, Arc<bayleaf_render::CompiledMaterial>);

impl bayleaf_render::AssetSource for Materials {
    fn material(&mut self, path: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        self.0.is_none_or(|only| only == path).then(|| Arc::clone(&self.1))
    }
    fn image(&mut self, _: &str) -> Option<Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
}

fn link(graph: &mut Graph, from: u32, from_pin: &str, to: u32, to_pin: &str) {
    graph.connect(&CATALOG, Link { from: PinRef::new(from, from_pin), to: PinRef::new(to, to_pin) }).unwrap();
}

/// A material that uses every node kind, wired into the output.
fn every_node_material() -> Graph {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    // The outline option too, so its pipeline is built and checked.
    g.set_value(&CATALOG, out, "outlineWidth", json!(0.02)).unwrap();
    let mut previous: Option<u32> = None;
    // The part run for each light is wired of its own, after the chain.
    let own_part = |kind: &str| matches!(kind, "output" | "customLighting" | "eachLightOutput" | "thisLight");
    for def in CATALOG.nodes.iter().filter(|d| !own_part(d.kind)) {
        let id = g.add_node(&CATALOG, def.kind, [0.0, 0.0]).unwrap();
        if def.kind == "texture" {
            g.set_value(&CATALOG, id, "image", json!("any.png")).unwrap();
        }
        // A number property, and an image property read beside it.
        if def.kind == "property" {
            g.add_property("amount", bayleaf_graph::VariableType::Number, Some(json!(0.5))).unwrap();
            g.set_value(&CATALOG, id, "name", json!("amount")).unwrap();
            g.add_property("map", bayleaf_graph::VariableType::Image, None).unwrap();
            let image = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
            g.set_value(&CATALOG, image, "name", json!("map")).unwrap();
            g.set_value(&CATALOG, image, "item", json!(["image"])).unwrap();
            g.set_value(&CATALOG, image, "wrap", json!("Clamp")).unwrap();
            link(&mut g, image, "alpha", out, "metallic");
        }
        // The output's Normal too, so the bent normal is drawn.
        if def.kind == "normalMap" {
            link(&mut g, id, "normal", out, "normal");
        }
        // Feed the previous node into the first input that accepts it, then chain onwards.
        if let Some(prev) = previous {
            let prev_def = CATALOG.get(&g.node(prev).unwrap().kind).unwrap();
            if let Some(from) = prev_def.outputs.first() {
                // Only links that are always valid: numbers anywhere, otherwise equal types.
                let fits = |p: &&bayleaf_graph::PinDef| from.ty == bayleaf_graph::PinType::Float || (from.ty == p.ty && from.ty != bayleaf_graph::PinType::Any);
                if let Some(to) = def.inputs.iter().find(fits) {
                    let _ = g.connect(&CATALOG, Link { from: PinRef::new(prev, from.name), to: PinRef::new(id, to.name) });
                }
            }
        }
        previous = Some(id);
        // Every node also adds into the emission, so each one is compiled.
        if let Some(from) = def.outputs.first() {
            let make = g.add_node(&CATALOG, "vector", [0.0, 0.0]).unwrap();
            if from.ty == bayleaf_graph::PinType::Float {
                link(&mut g, id, from.name, make, "x");
            } else {
                // Through Split Vector, so vector and colour results fit too.
                let split = g.add_node(&CATALOG, "split", [0.0, 0.0]).unwrap();
                link(&mut g, id, from.name, split, "vector");
                link(&mut g, split, "x", make, "y");
            }
            let sum = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
            link(&mut g, make, "vector", sum, "b");
            let existing = g.link_into(out, "emissive").map(|l| l.from.clone());
            if let Some(existing) = existing {
                link(&mut g, existing.node, &existing.pin, sum, "a");
            }
            link(&mut g, sum, "result", out, "emissive");
        }
    }
    // The Each Light Output, which the chain's Each Light Sum reads: every output of This Light
    // added into it, so each one is drawn.
    let each = g.add_node(&CATALOG, "eachLightOutput", [0.0, 0.0]).unwrap();
    let light = g.add_node(&CATALOG, "thisLight", [0.0, 0.0]).unwrap();
    let mut total: Option<u32> = None;
    for pin in CATALOG.get("thisLight").unwrap().outputs {
        let add = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
        link(&mut g, light, pin.name, add, "a");
        if let Some(before) = total {
            link(&mut g, before, "result", add, "b");
        }
        total = Some(add);
    }
    link(&mut g, total.unwrap(), "result", each, "color");
    g
}

#[test]
fn materials_change_the_drawn_colour_and_every_node_is_valid_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);

    let mut red = Graph::new(&CATALOG);
    let out = red.nodes[0].id;
    red.set_value(&CATALOG, out, "baseColor", json!([0.0, 0.0, 0.0])).unwrap();
    red.set_value(&CATALOG, out, "emissive", json!([1.0, 0.0, 0.0])).unwrap();
    let red = Arc::new(compile(&red).unwrap());
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, Arc::clone(&red)));
    // The mesh has no material path, so the resolver is not asked.
    assert!(frame.items[0].material.is_none());
    let id = scene.world_matrices()[0].0;
    scene
        .set_component(
            id,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "material": "red.bmaterial"}),
        )
        .unwrap();
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("red.bmaterial"), Arc::clone(&red)));
    let image = gpu.render(&frame, 64, 64).unwrap();
    let [r, g, b, _] = image.pixel(32, 32).unwrap();
    // The light adds a white highlight; the emission makes red dominate.
    assert!(r > 200 && r > g + 100 && r > b + 100, "expected red, got {:?}", [r, g, b]);

    // The material preview shows only the sphere, over a transparent background.
    let preview = gpu.render(&bayleaf_render::material_preview(Arc::clone(&red), Vec::new(), 1.0, 0.0), 64, 64).unwrap();
    let [r, g, b, a] = preview.pixel(32, 32).unwrap();
    assert!(r > g + 100 && r > b + 100 && a == 255, "the sphere shows the material: {:?}", [r, g, b, a]);
    for corner in [(1, 1), (62, 1), (1, 62), (62, 62)] {
        assert_eq!(preview.pixel(corner.0, corner.1).unwrap()[3], 0, "the corner {corner:?} is transparent");
    }

    let every = Arc::new(compile(&every_node_material()).unwrap());
    let mut frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, Arc::clone(&every)));
    gpu.render(&frame, 32, 32).unwrap_or_else(|e| panic!("the GPU refused the generated shader: {e}\n{}", every.surface));
    // Screen reflections draw every material's surfaces once more, with the same shader.
    frame.post.reflections = 1.0;
    gpu.render(&frame, 32, 32).unwrap_or_else(|e| panic!("the GPU refused the surface pass's shader: {e}\n{}", every.surface));
}

/// The object nodes read the object being drawn: its rotation and scale as its Transform gives
/// them, its origin, and the pixel's place from that origin, which moves with the object.
#[test]
fn material_object_nodes_read_the_drawn_object() {
    let Some(gpu) = gpu() else { return };
    // A graph showing one node's output as it is, times a factor so it fits 0 to 1.
    let showing = |kind: &str, pin: &str, factor: f32| {
        let mut g = Graph::empty(&CATALOG);
        let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
        let node = g.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
        let times = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, times, "b", json!(factor)).unwrap();
        link(&mut g, node, pin, times, "a");
        link(&mut g, times, "result", out, "color");
        Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}")))
    };
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 50.0, 1.0);
    let drawn = |scene: &Scene, material: &Arc<bayleaf_render::CompiledMaterial>, at: Vec3| {
        let frame = extract_with(scene, camera, OPTIONS, &mut Materials(None, Arc::clone(material)));
        let image = gpu.render(&frame, 64, 64).unwrap_or_else(|e| panic!("{e}: {}", material.surface));
        let (x, y) = camera_pixel(&frame.camera, at, 64);
        image.pixel(x, y).unwrap()
    };
    let placed = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| {
        let mut scene = Scene::new();
        let id = mesh(&mut scene, "cube", position);
        scene.set_component(id, "transform", json!({"position": position, "rotation": rotation, "scale": scale})).unwrap();
        let model = bayleaf_scene::components::Shape::named("cube").unwrap().model();
        scene.set_component(id, "mesh", json!({"model": model, "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"})).unwrap();
        scene
    };

    // Turned 40, 20 and 60 degrees: green least, then red, then blue, each about its share.
    let turned = placed([0.0; 3], [40.0, 20.0, 60.0], [1.0; 3]);
    let [r, g, b, _] = drawn(&turned, &showing("objectRotation", "rotation", 0.01), Vec3::ZERO);
    assert!(g + 20 < r && r + 20 < b, "rotation (40, 20, 60) as colour: {:?}", [r, g, b]);
    // The same turn in another order of axes reads differently, so the order is the Transform's.
    let swapped = placed([0.0; 3], [60.0, 20.0, 40.0], [1.0; 3]);
    let [r2, _, b2, _] = drawn(&swapped, &showing("objectRotation", "rotation", 0.01), Vec3::ZERO);
    assert!(r2 > b2 + 20, "rotation (60, 20, 40): {:?}", [r2, b2]);

    // Scaled 1, 2 and 3: the colour rises from red to blue.
    let scaled = placed([0.0; 3], [0.0; 3], [1.0, 2.0, 3.0]);
    let [r, g, b, _] = drawn(&scaled, &showing("objectScale", "scale", 0.25), Vec3::ZERO);
    assert!(r + 20 < g && g + 20 < b, "scale (1, 2, 3) as colour: {:?}", [r, g, b]);

    // The local position a quarter of the way right of the front face's middle is the same
    // wherever the cube stands, while the world position there changes with it.
    let local = showing("localPosition", "position", 1.0);
    let world = showing("position", "position", 1.0);
    let left = placed([-1.5, 0.0, 0.0], [0.0; 3], [1.0; 3]);
    let right = placed([1.5, 0.0, 0.0], [0.0; 3], [1.0; 3]);
    let (on_left, on_right) = (Vec3::new(-1.25, 0.0, 0.5), Vec3::new(1.75, 0.0, 0.5));
    let (a, b) = (drawn(&left, &local, on_left), drawn(&right, &local, on_right));
    assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12), "local position: {a:?} and {b:?}");
    assert!(a[0] > 100 && a[2] > 100, "a quarter along X, half a unit out along Z: {a:?}");
    let (a, b) = (drawn(&left, &world, on_left), drawn(&right, &world, on_right));
    assert!(b[0] > a[0] + 100, "world position: {a:?} and {b:?}");
    // Object Position is the origin: the right cube's is further along X.
    let origin = showing("objectPosition", "position", 0.5);
    let (a, b) = (drawn(&left, &origin, on_left), drawn(&right, &origin, on_right));
    assert!(b[0] > a[0] + 100, "object position: {a:?} and {b:?}");
}

/// Gives each material path its own compiled material.
struct ByPath(Vec<(&'static str, Arc<bayleaf_render::CompiledMaterial>)>);

impl bayleaf_render::AssetSource for ByPath {
    fn material(&mut self, path: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        self.0.iter().find(|(p, _)| *p == path).map(|(_, m)| Arc::clone(m))
    }
    fn image(&mut self, _: &str) -> Option<Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
}

/// Two materials that differ only in a colour share a shader, and each object still shows its
/// own colour: the values are bound per material, not written into the shader.
#[test]
fn materials_differing_only_in_values_share_a_shader_and_keep_their_colours() {
    let Some(gpu) = gpu() else { return };
    let glowing = |color: [f32; 3]| {
        let mut g = Graph::new(&CATALOG);
        let out = g.nodes[0].id;
        g.set_value(&CATALOG, out, "baseColor", json!([0.0, 0.0, 0.0])).unwrap();
        g.set_value(&CATALOG, out, "emissive", json!(color)).unwrap();
        Arc::new(compile(&g).unwrap())
    };
    let (red, blue) = (glowing([1.0, 0.0, 0.0]), glowing([0.0, 0.0, 1.0]));
    assert_eq!(red.key, blue.key, "one shader for both");
    let mut scene = Scene::new();
    for (x, path) in [(-1.2, "red.bmaterial"), (1.2, "blue.bmaterial")] {
        let id = mesh(&mut scene, "cube", [x, 0.0, 0.0]);
        let model = bayleaf_scene::components::Shape::named("cube").unwrap().model();
        scene.set_component(id, "mesh", json!({"model": model, "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": path})).unwrap();
    }
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut ByPath(vec![("red.bmaterial", red), ("blue.bmaterial", blue)]));
    let image = gpu.render(&frame, 64, 64).unwrap();
    let at = |x: f32| {
        let (px, py) = camera_pixel(&frame.camera, Vec3::new(x, 0.0, 0.5), 64);
        image.pixel(px, py).unwrap()
    };
    let (left, right) = (at(-1.2), at(1.2));
    assert!(left[0] > left[2] + 100, "the left cube is red: {left:?}");
    assert!(right[2] > right[0] + 100, "the right cube is blue: {right:?}");
}

/// A wide floor seen from above at an angle, with the given lights.
fn floor_scene(lights: &[(&str, serde_json::Value, [f32; 3], [f32; 3])]) -> Scene {
    let mut scene = Scene::new();
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]})).unwrap();
    for (component, value, position, rotation) in lights {
        object(&mut scene, component, value.clone(), *position, *rotation);
    }
    scene
}

fn top_down() -> CameraView {
    CameraView::look_at(Vec3::new(0.0, 12.0, 0.01), Vec3::ZERO, 60.0, 1.0)
}

#[test]
fn point_and_spot_lights_fade_with_distance_and_outside_the_cone() {
    let Some(gpu) = gpu() else { return };
    // A point light low over the left half of the floor.
    let scene = floor_scene(&[("pointLight", json!({"color": [1, 1, 1], "intensity": 20, "range": 6}), [-3.0, 1.0, 0.0], [0.0; 3])]);
    let frame = extract(&scene, top_down(), OPTIONS);
    let (near, far) = (camera_pixel(&frame.camera, Vec3::new(-3.0, 0.0, 0.0), 64), camera_pixel(&frame.camera, Vec3::new(4.5, 0.0, 0.0), 64));
    let image = gpu.render(&frame, 64, 64).unwrap();
    let (near, far) = (image.pixel(near.0, near.1).unwrap(), image.pixel(far.0, far.1).unwrap());
    assert!(brightness(near) > brightness(far) + 60, "near {near:?} far {far:?}");

    // A spot light straight down at the centre, 30° wide.
    let scene = floor_scene(&[(
        "spotLight",
        json!({"color": [1, 1, 1], "intensity": 40, "range": 10, "angle": 30, "softness": 0.2}),
        [0.0, 3.0, 0.0],
        [-90.0, 0.0, 0.0],
    )]);
    let frame = extract(&scene, top_down(), OPTIONS);
    let outside = camera_pixel(&frame.camera, Vec3::new(3.5, 0.0, 0.0), 64);
    let image = gpu.render(&frame, 64, 64).unwrap();
    let inside = image.pixel(32, 32).unwrap();
    let outside = image.pixel(outside.0, outside.1).unwrap();
    assert!(brightness(inside) > brightness(outside) + 60, "inside {inside:?} outside {outside:?}");
}

#[test]
fn lights_2d_light_sprites_in_the_world_by_their_place_and_leave_overlays_alone() {
    let Some(gpu) = gpu() else { return };
    // The 2D view of a white sprite 10 units wide, and a white overlay sprite in its top right.
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let at = |x: f64, y: f64| camera_pixel(&camera, camera.relative_point(DVec3::new(x, y, 0.0)), 64);
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [10, 10]}), [0.0; 3], [0.0; 3]);
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [2, 2], "overlay": true}), [4.0, 4.0, 0.0], [0.0; 3]);
    let shade = |scene: &Scene, x: f64, y: f64| {
        let image = gpu.render(&extract(scene, camera, OPTIONS), 64, 64).unwrap();
        let (px, py) = at(x, y);
        brightness(image.pixel(px, py).unwrap())
    };
    let unlit = shade(&scene, -3.0, -3.0);
    assert!(unlit > 600, "without a Light 2D a sprite shows its own colour: {unlit}");

    // A point light at the left, at another depth, and a spot at the right pointing up (its X
    // turned 90° about Z).
    let point = json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 3, "falloff": 1, "angle": 60, "softness": 0.3});
    object(&mut scene, "light2d", point, [-3.0, 0.0, 5.0], [0.0; 3]);
    let spot = json!({"kind": "spot", "color": [1, 1, 1], "intensity": 1, "radius": 4, "falloff": 0.5, "angle": 40, "softness": 0.2});
    object(&mut scene, "light2d", spot, [3.0, -3.0, 0.0], [0.0, 0.0, 90.0]);
    let (near, edge, dark) = (shade(&scene, -3.0, 0.0), shade(&scene, -3.0, 2.0), shade(&scene, 0.0, -3.0));
    assert!(near > edge + 60 && edge > dark, "the point light fades toward its radius: {near} {edge} {dark}");
    assert!(dark < 30, "outside every light, no global light leaves it dark: {dark}");
    let (ahead, beside) = (shade(&scene, 3.0, -1.0), shade(&scene, 1.0, -3.0));
    assert!(ahead > beside + 60, "the spot lights along its turned X, not beside: {ahead} {beside}");
    assert!(shade(&scene, 4.5, 4.5) > 600, "an overlay keeps its own colour");

    // A global light gives every sprite in the world some light.
    let global = json!({"kind": "global", "color": [1, 1, 1], "intensity": 0.4, "radius": 5, "falloff": 1, "angle": 60, "softness": 0.3});
    object(&mut scene, "light2d", global, [0.0; 3], [0.0; 3]);
    let lifted = shade(&scene, 0.0, -3.0);
    assert!(lifted > dark + 60 && lifted < unlit, "the global light lifts the dark part, short of full: {lifted}");
}

#[test]
fn a_shadow_caster_2d_stops_a_2d_light_behind_it_and_soft_shadows_blur_their_edge() {
    let Some(gpu) = gpu() else { return };
    // A white sprite over the flat view, a lamp at the left and a 1 by 2 box standing at the middle.
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let at = |x: f64, y: f64| camera_pixel(&camera, camera.relative_point(DVec3::new(x, y, 0.0)), 64);
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [10, 10]}), [0.0; 3], [0.0; 3]);
    let wall = json!({"shape": "box", "size": [1, 2], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
    let caster = object(&mut scene, "collider2d", wall, [0.0; 3], [0.0; 3]);
    scene.add_component(caster, "shadowCaster2d").unwrap();
    let light = |shadows: &str| json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 8, "falloff": 0.2, "angle": 60, "softness": 0.3, "shadows": shadows});
    let lamp = object(&mut scene, "light2d", light("none"), [-3.0, 0.0, 0.0], [0.0; 3]);
    let shade = |scene: &Scene, x: f64, y: f64| {
        let image = gpu.render(&extract(scene, camera, OPTIONS), 64, 64).unwrap();
        let (px, py) = at(x, y);
        brightness(image.pixel(px, py).unwrap())
    };
    // Behind the box and as far from the lamp beside it; and inside the box's outline.
    let (behind, beside, inside) = ((2.0, 0.0), (-3.0, 4.5), (0.2, 0.0));
    let open = shade(&scene, behind.0, behind.1);
    assert!(open > 300, "without shadows the light passes the box: {open}");

    scene.set_component(lamp, "light2d", light("hard")).unwrap();
    let (dark, lit) = (shade(&scene, behind.0, behind.1), shade(&scene, beside.0, beside.1));
    assert!(dark + 200 < lit, "behind the box is in its shadow, beside it is not: {dark} {lit}");
    assert!(shade(&scene, inside.0, inside.1) > 300, "the box's own place stays lit");

    // Just inside the shadow's top edge (the line from the lamp past the box's top left corner meets
    // x = 2 at y = 2), a soft shadow lets some light in.
    let hard_edge = shade(&scene, 2.0, 1.8);
    scene.set_component(lamp, "light2d", light("soft")).unwrap();
    let soft_edge = shade(&scene, 2.0, 1.8);
    assert!(soft_edge > hard_edge + 30, "a soft edge blurs: hard {hard_edge}, soft {soft_edge}");
    assert!(shade(&scene, behind.0, behind.1) + 200 < lit, "deep behind the box it is still dark");
}

#[test]
fn a_shadow_caster_2d_s_opacity_lets_some_light_through_and_a_wider_light_blurs_its_shadow_wider() {
    let Some(gpu) = gpu() else { return };
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let at = |x: f64, y: f64| camera_pixel(&camera, camera.relative_point(DVec3::new(x, y, 0.0)), 64);
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [10, 10]}), [0.0; 3], [0.0; 3]);
    let wall = json!({"shape": "box", "size": [1, 2], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
    let caster = object(&mut scene, "collider2d", wall, [0.0; 3], [0.0; 3]);
    scene.add_component(caster, "shadowCaster2d").unwrap();
    let light = |shadows: &str, size: f32| json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 8, "falloff": 0.2, "angle": 60, "softness": 0.3, "shadows": shadows, "size": size});
    let lamp = object(&mut scene, "light2d", light("hard", 0.0), [-3.0, 0.0, 0.0], [0.0; 3]);
    let shade = |scene: &Scene, x: f64, y: f64| {
        let image = gpu.render(&extract(scene, camera, OPTIONS), 64, 64).unwrap();
        let (px, py) = at(x, y);
        brightness(image.pixel(px, py).unwrap())
    };
    let (dark, lit) = (shade(&scene, 2.0, 0.0), shade(&scene, -3.0, 4.5));
    scene.set_component(caster, "shadowCaster2d", json!({"opacity": 0.5})).unwrap();
    let half = shade(&scene, 2.0, 0.0);
    assert!(half > dark + 100 && half + 100 < lit, "half the light comes through: dark {dark}, half {half}, lit {lit}");
    scene.set_component(caster, "shadowCaster2d", json!({"opacity": 1})).unwrap();

    // Further inside the shadow's top edge (y = 2 at x = 2) than a light a tenth of its radius wide
    // blurs, a light 2 units wide still reaches.
    scene.set_component(lamp, "light2d", light("soft", 0.0)).unwrap();
    let narrow = shade(&scene, 2.0, 1.4);
    scene.set_component(lamp, "light2d", light("soft", 2.0)).unwrap();
    let wide = shade(&scene, 2.0, 1.4);
    assert!(wide > narrow + 30, "a wider light blurs the edge further in: narrow {narrow}, wide {wide}");
    assert!(shade(&scene, 2.0, 0.0) + 200 < lit, "deep behind the box it is still dark");
}

#[test]
fn a_shape_casts_a_shadow_from_the_sun_unless_shadows_are_off() {
    let Some(gpu) = gpu() else { return };
    sun_shadow_falls_only_under_the_cube(&gpu);
}

/// The floor under a cube is in the sun's shadow, and away from it lit as with shadows off.
fn sun_shadow_falls_only_under_the_cube(gpu: &HeadlessGpu) {
    let sun = |shadows: bool| ("directionalLight", json!({"color": [1, 1, 1], "intensity": 1.5, "shadows": shadows}), [0.0, 5.0, 0.0], [-90.0, 0.0, 0.0]);
    let render = |shadows: bool| {
        let mut scene = floor_scene(&[sun(shadows)]);
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
            [3.0, 2.0, 0.0],
            [0.0; 3],
        );
        // From the side, so the floor under the cube is visible.
        let camera = CameraView::look_at(Vec3::new(3.0, 6.0, 9.0), Vec3::new(3.0, 0.0, 0.0), 50.0, 1.0);
        let frame = extract(&scene, camera, OPTIONS);
        let under = camera_pixel(&frame.camera, Vec3::new(3.0, 0.0, 0.3), 64);
        let away = camera_pixel(&frame.camera, Vec3::new(-1.5, 0.0, 0.3), 64);
        let image = gpu.render(&frame, 64, 64).unwrap();
        (image.pixel(under.0, under.1).unwrap(), image.pixel(away.0, away.1).unwrap())
    };
    let (under, away) = render(true);
    assert!(brightness(away) > brightness(under) + 80, "the floor under the cube is in shadow: under {under:?}, away {away:?}");
    let (under, away) = render(false);
    assert!(brightness(away).abs_diff(brightness(under)) < 30, "no shadow when shadows are off: under {under:?}, away {away:?}");
}

/// The pixel a world point lands on in a square image of `size`.
fn camera_pixel(camera: &CameraView, point: Vec3, size: u32) -> (u32, u32) {
    let ndc = camera.view_proj().project_point3(point);
    let x = ((ndc.x * 0.5 + 0.5) * size as f32) as u32;
    let y = ((0.5 - ndc.y * 0.5) * size as f32) as u32;
    (x.min(size - 1), y.min(size - 1))
}

#[test]
fn a_surface_on_the_ground_plane_hides_the_grid_completely() {
    let Some(gpu) = gpu() else { return };
    let scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], [-60.0, 20.0, 0.0])]);
    // A low, grazing view, where depth fighting shows most.
    let camera = CameraView::look_at(Vec3::new(0.0, 0.6, 8.0), Vec3::new(0.0, 0.0, -4.0), 50.0, 1.0);
    let with_grid = gpu.render(&extract(&scene, camera, FrameOptions { show_grid: true, ..OPTIONS }), 96, 96).unwrap();
    let without = gpu.render(&extract(&scene, camera, OPTIONS), 96, 96).unwrap();
    let differing =
        with_grid.pixels.chunks(4).zip(without.pixels.chunks(4)).skip(96 * 60).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert_eq!(differing, 0, "{differing} floor pixels show the grid");
}

/// A folder with `stripes.png` (left half red, right half blue) and `wall.gltf` (a 2 x 2 square
/// facing +Z, made of two triangles).
fn asset_folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-render-assets-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
    }
    std::fs::write(dir.join("stripes.png"), png_bytes).unwrap();

    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join("wall.bin"), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": "wall.bin", "byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 12}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join("wall.gltf"), gltf.to_string()).unwrap();
    dir
}

fn render_with_files(
    gpu: &HeadlessGpu,
    scene: &Scene,
    dir: &std::path::Path,
    materials: &mut bayleaf_render::MaterialLibrary,
    camera: CameraView,
) -> bayleaf_render::Image {
    gpu.render(&frame_with_files(scene, dir, materials, camera), 64, 64).unwrap()
}

/// The frame of `scene` with its files read from `dir`, which must all be there.
fn frame_with_files(scene: &Scene, dir: &std::path::Path, materials: &mut bayleaf_render::MaterialLibrary, camera: CameraView) -> bayleaf_render::Frame {
    let mut cache = bayleaf_assets::AssetCache::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut assets = bayleaf_render::FileAssets::new(dir.to_path_buf(), materials, &mut cache, &allow);
    let frame = extract_with(scene, camera, OPTIONS, &mut assets);
    assert!(assets.warnings.is_empty(), "{:?}", assets.warnings);
    frame
}

#[test]
fn sprites_show_their_image_and_materials_read_images() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("images");
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, 50.0, 1.0);
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [2, 2], "image": "stripes.png"}), [0.0; 3], [0.0; 3]);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let [lr, _, lb, _] = image.pixel(14, 32).unwrap();
    let [rr, _, rb, _] = image.pixel(50, 32).unwrap();
    assert!(lr > 200 && lb < 60, "left half red: {lr} {lb}");
    assert!(rb > 200 && rr < 60, "right half blue: {rr} {rb}");

    // A material that shows the image as emission on a quad.
    let mut graph = bayleaf_graph::Graph::new(&CATALOG);
    let out = graph.nodes[0].id;
    graph.set_value(&CATALOG, out, "baseColor", json!([0, 0, 0])).unwrap();
    let texture = graph.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, texture, "image", json!("stripes.png")).unwrap();
    link(&mut graph, texture, "color", out, "emissive");
    std::fs::write(dir.join("striped.bmaterial"), graph.to_json()).unwrap();
    // The quad's file, as a project holds it.
    std::fs::create_dir_all(dir.join("shapes")).unwrap();
    std::fs::write(dir.join("shapes/Quad.glb"), bayleaf_assets::shapes::glb("Quad").unwrap()).unwrap();
    let mut scene = Scene::new();
    object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Quad.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "striped.bmaterial"}),
        [0.0; 3],
        [0.0; 3],
    );
    scene.set_component(scene.world_matrices()[0].0, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [2, 2, 1]})).unwrap();
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let [lr, _, lb, _] = image.pixel(14, 32).unwrap();
    let [rr, _, rb, _] = image.pixel(50, 32).unwrap();
    assert!(lr > rr + 100 && rb > lb + 100, "the image shows through the material: left {lr},{lb} right {rr},{rb}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn meshes_draw_their_model_and_are_picked_by_its_box() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("model");
    let mut scene = Scene::new();
    let wall = object(&mut scene, "mesh", json!({"color": [0.9, 0.9, 0.9, 1], "metallic": 0, "roughness": 0.9, "model": "wall.gltf"}), [0.0; 3], [0.0; 3]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 50.0, 1.0);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    // The square is 2 wide, wider than the unit cube the shape would draw.
    let edge = image.pixel(32 + 12, 32).unwrap();
    let corner = image.pixel(1, 1).unwrap();
    assert!(brightness(edge) > brightness(corner) + 100, "the model reaches past the unit cube: {edge:?}");

    let mut cache = bayleaf_assets::AssetCache::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut materials = bayleaf_render::MaterialLibrary::new();
    let mut assets = bayleaf_render::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
    let frame = extract_with(&scene, camera, OPTIONS, &mut assets);
    assert_eq!(pick(&frame, Vec2::new(0.45, 0.0)), Some(wall), "picked by the model's box, past the unit cube");

    // A model's own material tints it.
    let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("wall.gltf")).unwrap()).unwrap();
    gltf["meshes"][0]["primitives"][0]["material"] = json!(0);
    gltf["materials"] = json!([{ "pbrMetallicRoughness": { "baseColorFactor": [0.05, 1.0, 0.05, 1.0], "metallicFactor": 0.0 } }]);
    std::fs::write(dir.join("wall.gltf"), gltf.to_string()).unwrap();
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let [r, g, b, _] = image.pixel(32 + 12, 32).unwrap();
    assert!(g > r + 60 && g > b + 60, "the model's base colour is green: {:?}", [r, g, b]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_environment_draws_a_sky_above_the_ground_and_lights_shapes_from_it() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    let env = json!({"skyColor": [0.1, 0.3, 0.9], "horizonColor": [0.7, 0.75, 0.8], "groundColor": [0.4, 0.25, 0.1], "ambient": 2.0, "showSky": true});
    let holder = object(&mut scene, "environment", env.clone(), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 70.0, 1.0);
    let image = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let (top, bottom) = (image.pixel(32, 1).unwrap(), image.pixel(32, 62).unwrap());
    assert!(top[2] > top[0] + 40, "the sky above is blue: {top:?}");
    assert!(bottom[0] > bottom[2] + 40, "below the horizon is the ground colour: {bottom:?}");
    // Shapes take the sky's light from above and the ground's from below.
    let (upper, lower) = (image.pixel(32, 20).unwrap(), image.pixel(32, 44).unwrap());
    assert!(i32::from(upper[2]) - i32::from(upper[0]) > i32::from(lower[2]) - i32::from(lower[0]), "top {upper:?} is bluer than bottom {lower:?}");

    let mut hidden = env;
    hidden["showSky"] = json!(false);
    scene.set_component(holder, "environment", hidden).unwrap();
    let image = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    assert_eq!(image.pixel(32, 1), image.pixel(32, 62), "without the sky the background is one colour");
}

#[test]
fn a_spot_light_casts_a_shadow_when_asked() {
    let Some(gpu) = gpu() else { return };
    let render = |shadows: bool| {
        let spot = json!({"color": [1, 1, 1], "intensity": 60, "range": 12, "angle": 80, "softness": 0.1, "shadows": shadows});
        let mut scene = floor_scene(&[("spotLight", spot, [0.0, 6.0, 0.0], [-90.0, 0.0, 0.0])]);
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
            [0.0, 3.0, 0.0],
            [0.0; 3],
        );
        let camera = CameraView::look_at(Vec3::new(0.0, 7.0, 7.0), Vec3::ZERO, 60.0, 1.0);
        let frame = extract(&scene, camera, OPTIONS);
        // Straight under the cube, and beside its shadow but still in the cone.
        let under = camera_pixel(&frame.camera, Vec3::new(0.0, 0.0, 0.0), 64);
        let beside = camera_pixel(&frame.camera, Vec3::new(2.2, 0.0, 0.0), 64);
        let image = gpu.render(&frame, 64, 64).unwrap();
        (image.pixel(under.0, under.1).unwrap(), image.pixel(beside.0, beside.1).unwrap())
    };
    let (under, beside) = render(true);
    assert!(brightness(beside) > brightness(under) + 60, "the floor under the cube is in shadow: under {under:?}, beside {beside:?}");
    let (under, _) = render(false);
    assert!(brightness(under) > brightness(render(true).0) + 60, "without shadows the floor under the cube is lit");
}

#[test]
fn a_sun_shadow_ends_at_the_shadow_distance() {
    let Some(gpu) = gpu() else { return };
    let sun = ("directionalLight", json!({"color": [1, 1, 1], "intensity": 1.5, "shadows": true}), [0.0, 5.0, 0.0], [-90.0, 0.0, 0.0]);
    // A cube far from the camera: about 16 units away.
    let render = |reach: f32| {
        let mut scene = floor_scene(std::slice::from_ref(&sun));
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
            [0.0, 2.0, -5.0],
            [0.0; 3],
        );
        let camera = CameraView::look_at(Vec3::new(0.0, 6.0, 9.0), Vec3::new(0.0, 0.0, -3.0), 50.0, 1.0);
        let options = FrameOptions { shadows: ShadowSettings { reach, ..ShadowSettings::DEFAULT }, ..OPTIONS };
        let frame = extract(&scene, camera, options);
        let under = camera_pixel(&frame.camera, Vec3::new(0.0, 0.0, -4.7), 64);
        brightness(gpu.render(&frame, 64, 64).unwrap().pixel(under.0, under.1).unwrap())
    };
    let (whole, near) = (render(0.0), render(5.0));
    assert!(near > whole + 80, "past the distance the floor under the cube is lit: whole scene {whole}, 5 units {near}");
    assert!(render(40.0) + 80 < near, "within the distance the shadow stays");
}

#[test]
fn as_many_lights_cast_shadows_as_the_settings_allow() {
    let Some(gpu) = gpu() else { return };
    // Two spot lights far apart, each over a cube of its own.
    let render = |lights: u32| {
        let spot = json!({"color": [1, 1, 1], "intensity": 60, "range": 12, "angle": 80, "softness": 0.1, "shadows": true});
        let mut scene =
            floor_scene(&[("spotLight", spot.clone(), [-5.0, 6.0, 0.0], [-90.0, 0.0, 0.0]), ("spotLight", spot, [5.0, 6.0, 0.0], [-90.0, 0.0, 0.0])]);
        for x in [-5.0, 5.0] {
            object(
                &mut scene,
                "mesh",
                json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
                [x, 3.0, 0.0],
                [0.0; 3],
            );
        }
        let camera = CameraView::look_at(Vec3::new(0.0, 12.0, 12.0), Vec3::ZERO, 70.0, 1.0);
        let options = FrameOptions { shadows: ShadowSettings { lights, ..ShadowSettings::DEFAULT }, ..OPTIONS };
        let frame = extract(&scene, camera, options);
        let image = gpu.render(&frame, 96, 96).unwrap();
        let at = |x: f32| {
            let (px, py) = camera_pixel(&frame.camera, Vec3::new(x, 0.0, 0.0), 96);
            brightness(image.pixel(px, py).unwrap())
        };
        (at(-5.0), at(5.0))
    };
    let (one_left, one_right) = render(1);
    let (two_left, two_right) = render(2);
    // With one light casting shadows, one cube leaves the floor under it lit; with two, neither does.
    let lit_with_one = one_left.max(one_right);
    assert!(lit_with_one > two_left.max(two_right) + 60, "one: ({one_left}, {one_right}), two: ({two_left}, {two_right})");
    assert!(lit_with_one > one_left.min(one_right) + 60, "with one, the other cube still casts its shadow: ({one_left}, {one_right})");
}

#[test]
fn fog_hides_far_shapes_in_the_horizon_colour() {
    let Some(gpu) = gpu() else { return };
    let render = |fog: f32| {
        let mut scene = Scene::new();
        mesh(&mut scene, "cube", [0.0, 0.0, -30.0]);
        let env = json!({"skyColor": [0, 0, 0], "horizonColor": [0.9, 0.1, 0.1], "groundColor": [0, 0, 0], "ambient": 1, "showSky": false, "fogDistance": fog});
        object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
        let camera = CameraView::look_at(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), 5.0, 1.0);
        gpu.render(&extract(&scene, camera, OPTIONS), 32, 32).unwrap().pixel(16, 16).unwrap()
    };
    let (clear, foggy) = (render(0.0), render(3.0));
    let red = |p: [u8; 4]| i32::from(p[0]) - i32::from(p[1]);
    assert!(red(foggy) > red(clear) + 80, "the far cube takes the fog colour: clear {clear:?}, foggy {foggy:?}");
}
/// A 2 x 2 square facing +Z with texture coordinates (v down, as in glTF) and a one-pixel normal
/// map of `normal` (RGB), in a folder of its own.
fn normal_mapped_square(name: &str, normal: [u8; 3]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-render-normal-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&normal).unwrap();
    }
    std::fs::write(dir.join("normal.png"), png_bytes).unwrap();
    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let normals = [[0.0f32, 0.0, 1.0]; 4];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().chain(normals.iter().flatten()).chain(uvs.iter().flatten()).flat_map(|f| f.to_le_bytes()).collect();
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join("square.bin"), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 1.0}, "normalTexture": {"index": 0}}],
        "textures": [{"source": 0}], "images": [{"uri": "normal.png"}],
        "buffers": [{"uri": "square.bin", "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": 96, "byteLength": 32}, {"buffer": 0, "byteOffset": 128, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join("square.gltf"), gltf.to_string()).unwrap();
    dir
}

#[test]
fn a_normal_map_bends_the_light_toward_its_right_and_up() {
    let Some(gpu) = gpu() else { return };
    let lit = |name: &str, normal: [u8; 3], light_rotation: [f32; 3]| {
        let dir = normal_mapped_square(name, normal);
        let mut scene = Scene::new();
        object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "square.gltf"}), [0.0; 3], [0.0; 3]);
        object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], light_rotation);
        let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 40.0, 1.0);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        std::fs::remove_dir_all(&dir).ok();
        brightness(image.pixel(32, 32).unwrap())
    };
    // A light from the right (+X), grazing the square: turned toward it, the surface is brighter.
    let from_right = [0.0, 80.0, 0.0];
    let (flat, right) = (lit("flat-x", [128, 128, 255], from_right), lit("right", [255, 128, 128], from_right));
    assert!(right > flat + 40, "a normal map leaning right catches light from the right: flat {flat}, leaning {right}");
    // A light from above (+Y): the map's green leans the surface up, toward the top of the image.
    let from_above = [-80.0, 0.0, 0.0];
    let (flat, up) = (lit("flat-y", [128, 128, 255], from_above), lit("up", [128, 255, 128], from_above));
    assert!(up > flat + 40, "a normal map leaning up catches light from above: flat {flat}, leaning {up}");
}

#[test]
fn a_model_with_two_materials_draws_each_part_in_its_own() {
    let dir = std::env::temp_dir().join(format!("bayleaf-render-parts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Two squares side by side, each its own glTF primitive: left green, right red.
    let positions: [[f32; 3]; 8] =
        [[-2.0, -1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-2.0, 1.0, 0.0], [0.0, -1.0, 0.0], [2.0, -1.0, 0.0], [2.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    for i in [0u16, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join("two.bin"), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": 0}, "indices": 1, "material": 0},
            {"attributes": {"POSITION": 0}, "indices": 2, "material": 1}
        ]}],
        "materials": [
            {"pbrMetallicRoughness": {"baseColorFactor": [0.05, 1.0, 0.05, 1.0], "metallicFactor": 0.0}},
            {"pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.05, 0.05, 1.0], "metallicFactor": 0.0}}
        ],
        "buffers": [{"uri": "two.bin", "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 96},
            {"buffer": 0, "byteOffset": 96, "byteLength": 12},
            {"buffer": 0, "byteOffset": 108, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3", "min": [-2, -1, 0], "max": [2, 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join("two.gltf"), gltf.to_string()).unwrap();
    assert_eq!(bayleaf_assets::load_model(&dir.join("two.gltf")).unwrap().parts.len(), 2);

    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.9, "model": "two.gltf"}), [0.0; 3], [0.0; 3]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 50.0, 1.0);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let (left, right) = (image.pixel(20, 32).unwrap(), image.pixel(44, 32).unwrap());
    assert!(left[1] > left[0] + 60, "the left part is green: {left:?}");
    assert!(right[0] > right[1] + 60, "the right part is red: {right:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_point_light_casts_shadows_all_around_it() {
    let Some(gpu) = gpu() else { return };
    let render = |shadows: bool| {
        let bulb = json!({"color": [1, 1, 1], "intensity": 80, "range": 14, "shadows": shadows});
        let mut scene = floor_scene(&[("pointLight", bulb, [0.0, 3.0, 0.0], [0.0; 3])]);
        // One cube below the light, one off to the side: their shadows fall on different faces.
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
            [0.0, 1.5, 0.0],
            [0.0; 3],
        );
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
            [2.0, 1.0, 0.0],
            [0.0; 3],
        );
        let frame = extract(&scene, top_down(), OPTIONS);
        let image = gpu.render(&frame, 96, 96).unwrap();
        let at = |p: Vec3| {
            let (x, y) = camera_pixel(&frame.camera, p, 96);
            brightness(image.pixel(x, y).unwrap())
        };
        // Below the first cube (seen past its edge), behind the second, and a lit spot in between.
        (at(Vec3::new(0.0, 0.0, 0.9)), at(Vec3::new(4.2, 0.0, 0.0)), at(Vec3::new(-2.0, 0.0, 0.0)))
    };
    let (under, behind, lit) = render(true);
    assert!(lit > under + 40, "the floor below the first cube is in shadow: under {under}, lit {lit}");
    assert!(lit > behind + 20, "the floor behind the side cube is in shadow: behind {behind}, lit {lit}");
    let (under_off, behind_off, _) = render(false);
    assert!(under_off > under + 40 && behind_off > behind + 20, "without shadows both are lit");
}

#[test]
fn smooth_surfaces_mirror_the_sky_and_rough_ones_blur_it() {
    let Some(gpu) = gpu() else { return };
    let centre = |roughness: f32| {
        let mut scene = Scene::new();
        let ball = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
        scene.set_component(ball, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": roughness})).unwrap();
        // A red horizon between a blue top and a green ground, no lights.
        let env = json!({"skyColor": [0.0, 0.0, 1.0], "horizonColor": [1.0, 0.0, 0.0], "groundColor": [0.0, 1.0, 0.0], "ambient": 1, "showSky": true});
        object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
        let mut frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, 0.0, 2.5), Vec3::ZERO, 30.0, 1.0), OPTIONS);
        frame.lights.clear();
        gpu.render(&frame, 32, 32).unwrap().pixel(16, 16).unwrap()
    };
    // The middle of the ball mirrors the horizon behind the camera.
    let (smooth, rough) = (centre(0.05), centre(1.0));
    assert!(smooth[0] > smooth[2] + 60 && smooth[0] > smooth[1], "a mirror ball shows the red horizon: {smooth:?}");
    assert!(smooth[0] > rough[0] + 40, "a rough ball blurs it: smooth {smooth:?}, rough {rough:?}");
}
#[test]
fn a_small_shape_near_the_camera_casts_a_sharp_shadow_in_a_large_world() {
    let Some(gpu) = gpu() else { return };
    let sun = json!({"color": [1, 1, 1], "intensity": 2, "shadows": true});
    let mut scene = floor_scene(&[("directionalLight", sun, [0.0, 10.0, 0.0], [-90.0, 0.0, 0.0])]);
    let floor = scene.world_matrices()[0].0;
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [400, 1, 400]})).unwrap();
    // A small box a little above the ground, close to the camera, and a far one that widens the scene.
    let small = object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
        [0.0, 0.6, 0.0],
        [0.0; 3],
    );
    scene.set_component(small, "transform", json!({"position": [0, 0.6, 0], "rotation": [0, 0, 0], "scale": [0.4, 0.4, 0.4]})).unwrap();
    object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
        [150.0, 0.5, -150.0],
        [0.0; 3],
    );
    let camera = CameraView::look_at(Vec3::new(0.0, 2.5, 3.0), Vec3::new(0.0, 0.0, 0.0), 50.0, 1.0);
    let frame = extract(&scene, camera, OPTIONS);
    let image = gpu.render(&frame, 128, 128).unwrap();
    let at = |p: Vec3| {
        let (x, y) = camera_pixel(&frame.camera, p, 128);
        brightness(image.pixel(x, y).unwrap())
    };
    // Straight below the box, seen past its near edge, and a little to the side of its shadow.
    let (under, beside) = (at(Vec3::new(0.0, 0.0, 0.15)), at(Vec3::new(0.6, 0.0, 0.15)));
    assert!(beside > under + 60, "the small box shadows the ground: under {under}, beside {beside}");
}

#[test]
fn a_scene_1000_km_from_the_centre_looks_as_it_does_at_the_centre() {
    let Some(gpu) = gpu() else { return };
    let render = |offset: f64| {
        let mut scene = Scene::new();
        for (shape, x) in [("cube", -0.6), ("sphere", 0.6)] {
            let id = mesh(&mut scene, shape, [0.0; 3]);
            let transform = bayleaf_scene::components::Transform { position: [offset + x, 0.0, offset], rotation: [0.0, 30.0, 0.0], scale: [0.5; 3] };
            scene.set(id, transform).unwrap();
        }
        object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-40.0, 20.0, 0.0]);
        let center = bayleaf_core::math::DVec3::new(offset, 0.0, offset);
        let camera = CameraView::look_at_world(center + bayleaf_core::math::DVec3::new(0.0, 0.4, 2.0), center, 50.0, 1.0);
        gpu.render(&extract(&scene, camera, OPTIONS), 48, 48).unwrap()
    };
    let (near, far) = (render(0.0), render(1.0e6));
    let differing = (0..48).flat_map(|y| (0..48).map(move |x| (x, y))).filter(|(x, y)| near.pixel(*x, *y) != far.pixel(*x, *y)).count();
    assert!(differing < 10, "{differing} pixels differ between the centre and 1000 km out");
}

#[test]
fn a_selected_shape_keeps_its_colours_and_gets_an_outline_around_it() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let cube = mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let plain = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let selected = gpu.render(&extract(&scene, camera, FrameOptions { selected: Some(cube), ..OPTIONS }), 64, 64).unwrap();
    assert_eq!(selected.pixel(32, 32), plain.pixel(32, 32), "the surface is not tinted");
    // The cube's left edge on the middle row, then a pixel just outside it.
    let background = plain.pixel(1, 32).unwrap();
    let edge = (0..32).find(|x| plain.pixel(*x, 32) != Some(background)).unwrap();
    let outside = selected.pixel(edge - 2, 32).unwrap();
    assert_eq!(plain.pixel(edge - 2, 32), Some(background), "outside the cube there is background");
    assert!(outside[0] > outside[2] + 80, "a selected shape has an orange band around it: {outside:?}");
}

#[test]
fn the_ground_grid_shows_when_it_is_on_near_and_far_from_the_centre() {
    let Some(gpu) = gpu() else { return };
    let scene = Scene::new();
    // Pixels that differ between two pictures of the same view.
    let changed = |a: &bayleaf_render::Image, b: &bayleaf_render::Image| {
        (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).filter(|&(x, y)| a.pixel(x, y) != b.pixel(x, y)).count()
    };
    // Looking down at the ground from above, at the world's centre and far from it, as the editor's
    // view measures the frame from its eye.
    for at in [DVec3::new(0.0, 0.0, 0.0), DVec3::new(250_000.5, 0.0, -75_000.25)] {
        let camera = || CameraView::look_at_world(at + DVec3::new(0.0, 6.0, 6.0), at, 60.0, 1.0);
        let with = gpu.render(&extract(&scene, camera(), FrameOptions { show_grid: true, ..OPTIONS }), 64, 64).unwrap();
        let without = gpu.render(&extract(&scene, camera(), OPTIONS), 64, 64).unwrap();
        assert!(changed(&with, &without) > 64, "the grid draws lines on the ground around {at:?}");
    }
}

/// Gives one lighting asset for every lighting path.
struct OneLighting(Arc<bayleaf_scene::lighting::Lighting>);

impl bayleaf_render::AssetSource for OneLighting {
    fn material(&mut self, _: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn lighting(&mut self, _: &str) -> Option<Arc<bayleaf_scene::lighting::Lighting>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn a_lighting_asset_gives_the_sky_and_a_sun_where_the_scene_has_none() {
    let mut scene = Scene::new();
    let mut settings = scene.settings().clone();
    settings.lighting = "day.blight".to_owned();
    scene.set_settings(settings).unwrap();
    let lighting = bayleaf_scene::lighting::Lighting::default();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut OneLighting(Arc::new(lighting.clone())));
    assert!(frame.sky.is_some(), "the asset's sky shows");
    assert_eq!(frame.lights.len(), 1, "its sun lights a scene without a Directional Light");
    // A scene with its own sun keeps it alone.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let frame = extract_with(&scene, camera, OPTIONS, &mut OneLighting(Arc::new(lighting)));
    assert_eq!(frame.lights.len(), 1, "the scene's own Directional Light, not the asset's sun as well");
}

/// A sphere lit by a sun from the front-left, with `material`, seen head on: the picture's middle row.
fn sphere_row(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>) -> Vec<[u8; 4]> {
    let mut scene = Scene::new();
    let id = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    scene
        .set_component(
            id,
            "mesh",
            json!({"model": "shapes/Sphere.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"}),
        )
        .unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [0.0, -60.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, material));
    let image = gpu.render(&frame, 96, 96).unwrap();
    (0..96).map(|x| image.pixel(x, 48).unwrap()).collect()
}

#[test]
fn custom_lighting_bands_the_light_and_an_outline_rims_the_shape() {
    let Some(gpu) = gpu() else { return };
    // The engine's lighting: a smooth shading across the sphere.
    let plain = Arc::new(compile(&Graph::new(&CATALOG)).unwrap());
    let smooth = sphere_row(&gpu, plain);

    // Custom lighting: the main light's angle cut into three bands, times its colour and shadow.
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let light = g.add_node(&CATALOG, "mainLight", [0.0, 0.0]).unwrap();
    let normal = g.add_node(&CATALOG, "normal", [0.0, 0.0]).unwrap();
    let dot = g.add_node(&CATALOG, "dot", [0.0, 0.0]).unwrap();
    link(&mut g, normal, "normal", dot, "a");
    link(&mut g, light, "direction", dot, "b");
    let bands = g.add_node(&CATALOG, "posterize", [0.0, 0.0]).unwrap();
    link(&mut g, dot, "result", bands, "value");
    let lit = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    link(&mut g, bands, "result", lit, "a");
    link(&mut g, light, "shadow", lit, "b");
    link(&mut g, lit, "result", out, "color");
    let toon = sphere_row(&gpu, Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}"))));
    let shades = |row: &[[u8; 4]]| row.iter().map(|p| p[0]).collect::<std::collections::BTreeSet<u8>>().len();
    assert!(shades(&toon) * 3 < shades(&smooth), "flat bands: {} shades against {}", shades(&toon), shades(&smooth));

    // An outline: a red rim just outside the sphere's edge, where the background was.
    g.set_value(&CATALOG, out, "outlineWidth", json!(0.08)).unwrap();
    g.set_value(&CATALOG, out, "outlineColor", json!([1.0, 0.0, 0.0])).unwrap();
    let compiled = compile(&g).unwrap();
    assert!(compiled.outline.is_some());
    let rimmed = sphere_row(&gpu, Arc::new(compiled));
    // Background pixels are the ones like the row's first (beside the sphere).
    let background = toon[0];
    let red = |p: [u8; 4]| p[0] > 150 && p[1] < 60 && p[2] < 60;
    let rim = (0..toon.len()).filter(|i| toon[*i] == background && red(rimmed[*i])).count();
    assert!(rim >= 2, "a red rim where the background was beside the sphere: {rim} pixels");
    assert!(!toon.iter().any(|p| red(*p)), "no rim without the outline");
    assert_eq!(rimmed[48], toon[48], "the shape itself stays as it was in front of its outline");
}

/// A material that lights its surface through a Value to Color: the main light's angle (N·L) mapped
/// through `stops` with `interpolation`, as custom lighting.
fn ramp_material(interpolation: &str, stops: serde_json::Value) -> Arc<bayleaf_render::CompiledMaterial> {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let light = g.add_node(&CATALOG, "mainLight", [0.0, 0.0]).unwrap();
    let normal = g.add_node(&CATALOG, "normal", [0.0, 0.0]).unwrap();
    let dot = g.add_node(&CATALOG, "dot", [0.0, 0.0]).unwrap();
    link(&mut g, normal, "normal", dot, "a");
    link(&mut g, light, "direction", dot, "b");
    let ramp = g.add_node(&CATALOG, "valueToColor", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, ramp, "stops", stops).unwrap();
    g.set_value(&CATALOG, ramp, "interpolation", json!(interpolation)).unwrap();
    link(&mut g, dot, "result", ramp, "value");
    link(&mut g, ramp, "color", out, "color");
    Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}")))
}

/// The sphere's pixels in a row from `sphere_row`, without the two at each end its edge blends
/// with the background: each with its place in the row.
fn inside_sphere(row: &[[u8; 4]]) -> Vec<(usize, [u8; 4])> {
    let background = row[0];
    let on: Vec<usize> = (0..row.len()).filter(|i| row[*i] != background).collect();
    let (first, last) = (on[0], on[on.len() - 1]);
    (first + 2..=last - 2).map(|i| (i, row[i])).collect()
}

/// Which of red (0), green (1) and blue (2) a pixel is, when it is one of them and nothing else.
fn primary(p: [u8; 4]) -> Option<usize> {
    (0..3).find(|c| p[*c] > 150 && (0..3).filter(|o| o != c).all(|o| p[o] < 40))
}

#[test]
fn value_to_color_bands_a_lit_sphere_in_its_stops_colours_in_order_from_the_lit_side() {
    let Some(gpu) = gpu() else { return };
    // Red away from the light, green across, blue facing it.
    let stops = json!([
        {"position": 0.8, "color": [0, 0, 1, 1]},
        {"position": 0.0, "color": [1, 0, 0, 1]},
        {"position": 0.4, "color": [0, 1, 0, 1]},
    ]);
    let banded = inside_sphere(&sphere_row(&gpu, ramp_material("Constant", stops.clone())));
    let classes: Vec<Option<usize>> = banded.iter().map(|(_, p)| primary(*p)).collect();
    assert!(classes.iter().all(Option::is_some), "only the stops' three colours: {:?}", banded.iter().map(|(_, p)| *p).collect::<Vec<_>>());
    let shown: std::collections::BTreeSet<usize> = classes.iter().flatten().copied().collect();
    assert_eq!(shown.len(), 3, "all three bands show: {shown:?}");

    // The lit side: where the engine's own lighting is brightest along the same row.
    let plain = sphere_row(&gpu, Arc::new(compile(&Graph::new(&CATALOG)).unwrap()));
    let lit = (0..plain.len()).max_by_key(|i| brightness(plain[*i])).unwrap() as f32;
    let distance = |class: usize| {
        let at: Vec<f32> = banded.iter().zip(&classes).filter(|(_, c)| **c == Some(class)).map(|((i, _), _)| (*i as f32 - lit).abs()).collect();
        at.iter().sum::<f32>() / at.len() as f32
    };
    let (blue, green, red) = (distance(2), distance(1), distance(0));
    assert!(blue < green && green < red, "blue nearest the light, then green, then red: {blue} {green} {red}");

    // Blending from stop to stop gives the shades between them.
    let blended = inside_sphere(&sphere_row(&gpu, ramp_material("Linear", stops.clone())));
    let shades = |pixels: &[(usize, [u8; 4])]| pixels.iter().map(|(_, p)| *p).collect::<std::collections::BTreeSet<_>>().len();
    assert!(shades(&blended) > shades(&banded) + 6, "more shades when linear: {} against {}", shades(&blended), shades(&banded));
    let smooth = inside_sphere(&sphere_row(&gpu, ramp_material("Smooth", stops)));
    assert!(shades(&smooth) > shades(&banded) + 6, "more shades when smooth: {} against {}", shades(&smooth), shades(&banded));
}

/// A quad filling the view whose material shows `stripes.png` (red left, blue right) through an
/// Image node with `wrap` and `filter`, read at `at` or else across the quad: the middle row.
fn image_row(gpu: &HeadlessGpu, dir: &std::path::Path, wrap: &str, filter: &str, at: Option<[f32; 3]>) -> Vec<[u8; 4]> {
    let mut graph = Graph::new(&CATALOG);
    let out = graph.nodes[0].id;
    graph.set_value(&CATALOG, out, "baseColor", json!([0, 0, 0])).unwrap();
    let texture = graph.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, texture, "image", json!("stripes.png")).unwrap();
    graph.set_value(&CATALOG, texture, "wrap", json!(wrap)).unwrap();
    graph.set_value(&CATALOG, texture, "filter", json!(filter)).unwrap();
    if let Some(uv) = at {
        graph.set_value(&CATALOG, texture, "uv", json!(uv)).unwrap();
    }
    link(&mut graph, texture, "color", out, "emissive");
    let name = format!("{wrap}-{filter}-{}.bmaterial", at.map_or(0, |uv| (uv[0] * 1000.0) as i32));
    std::fs::write(dir.join(&name), graph.to_json()).unwrap();
    std::fs::create_dir_all(dir.join("shapes")).unwrap();
    std::fs::write(dir.join("shapes/Quad.glb"), bayleaf_assets::shapes::glb("Quad").unwrap()).unwrap();
    let mut scene = Scene::new();
    let quad = object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Quad.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": name}),
        [0.0; 3],
        [0.0; 3],
    );
    scene.set_component(quad, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [2, 2, 1]})).unwrap();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, 50.0, 1.0);
    let image = render_with_files(gpu, &scene, dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    (0..64).map(|x| image.pixel(x, 32).unwrap()).collect()
}

#[test]
fn an_image_node_s_wrap_keeps_or_repeats_its_edge_and_nearest_keeps_its_pixels_hard() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("wrap");
    // Just inside the right edge, on the blue pixel: repeating blends in the red at the left end,
    // clamping keeps the edge's own blue.
    let edge = Some([0.999, 0.5, 0.0]);
    let repeat = image_row(&gpu, &dir, "Repeat", "Linear", edge)[32];
    let clamp = image_row(&gpu, &dir, "Clamp", "Linear", edge)[32];
    assert!(repeat[0] > clamp[0] + 60, "repeating takes in the other end's red, clamping does not: {repeat:?} {clamp:?}");
    assert!(clamp[2] > clamp[0] + 150, "clamped, the edge is the image's blue: {clamp:?}");
    // A quarter past the right edge: repeated, the left (red) quarter again; mirrored, the right one.
    let past = Some([1.25, 0.5, 0.0]);
    let repeat = image_row(&gpu, &dir, "Repeat", "Nearest", past)[32];
    let mirror = image_row(&gpu, &dir, "Mirror", "Nearest", past)[32];
    assert!(repeat[0] > repeat[2] + 150 && mirror[2] > mirror[0] + 150, "repeat red, mirror blue: {repeat:?} {mirror:?}");

    // Across the quad: Linear blends red into blue through the shades between, Nearest steps
    // straight from one to the other.
    let between = |row: &[[u8; 4]]| row.iter().filter(|p| p[0].abs_diff(p[2]) < 150).count();
    let linear = image_row(&gpu, &dir, "Clamp", "Linear", None);
    let nearest = image_row(&gpu, &dir, "Clamp", "Nearest", None);
    assert!(between(&nearest) == 0 && between(&linear) > 8, "hard steps when nearest: {} pixels between against {}", between(&nearest), between(&linear));
    assert!(nearest[8][0] > nearest[8][2] + 150 && nearest[56][2] > nearest[56][0] + 150, "red then blue: {nearest:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A sphere lit only by a red point light on its right and a blue one on its left (no sun), with
/// `material`, seen head on: the picture's middle row, across the sphere's inside (its rim, where
/// the edge blends into the background, left out). Written to `BAYLEAF_PICTURES` (a folder) as
/// `name.png` when set.
fn two_lights_row(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>, name: &str) -> Vec<[u8; 4]> {
    let mut scene = Scene::new();
    let id = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    scene
        .set_component(id, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"}))
        .unwrap();
    object(&mut scene, "pointLight", json!({"color": [1, 0, 0], "intensity": 12, "range": 8}), [2.0, 0.0, 0.6], [0.0; 3]);
    object(&mut scene, "pointLight", json!({"color": [0, 0, 1], "intensity": 12, "range": 8}), [-2.0, 0.0, 0.6], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, material));
    assert!(frame.lights.iter().all(|l| l.kind != bayleaf_render::LightKind::Directional), "no sun");
    let image = gpu.render(&frame, 128, 128).unwrap();
    if let Some(dir) = std::env::var_os("BAYLEAF_PICTURES") {
        image.write_png(&std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
    // The sphere's radius on screen is about 33 pixels.
    (64 - 28..64 + 28).map(|x| image.pixel(x, 64).unwrap()).collect()
}

/// How many different colours `pixels` hold.
fn colours(pixels: &[[u8; 4]]) -> usize {
    pixels.iter().map(|p| [p[0], p[1], p[2]]).collect::<std::collections::BTreeSet<_>>().len()
}

/// A Custom Lighting Output showing `kind`'s `pin` times `scale`: (graph, output, node).
fn showing_light(kind: &str, pin: &str, scale: f32) -> (Graph, u32, u32) {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let node = g.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
    let times = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, times, "b", json!(scale)).unwrap();
    link(&mut g, node, pin, times, "a");
    link(&mut g, times, "result", out, "color");
    (g, out, times)
}

/// A material whose Each Light Output gives each light a hard band in its own colour where the
/// surface faces it more than `edge` (N·L), times `shadowed` its shadow when set; the Custom
/// Lighting Output shows their sum.
fn each_light_banded(edge: f32, shadowed: bool) -> Arc<bayleaf_render::CompiledMaterial> {
    let (mut g, _, _) = showing_light("eachLightSum", "color", 1.0);
    let each = g.add_node(&CATALOG, "eachLightOutput", [0.0, 0.0]).unwrap();
    let light = g.add_node(&CATALOG, "thisLight", [0.0, 0.0]).unwrap();
    let band = g.add_node(&CATALOG, "step", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, band, "edge", json!(edge)).unwrap();
    link(&mut g, light, "nDotL", band, "value");
    let lit = if shadowed {
        let times = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
        link(&mut g, band, "result", times, "a");
        link(&mut g, light, "shadow", times, "b");
        times
    } else {
        band
    };
    // The light's colour, made unit strength: its colour over its brightest part.
    let split = g.add_node(&CATALOG, "split", [0.0, 0.0]).unwrap();
    link(&mut g, light, "color", split, "vector");
    let strength = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    link(&mut g, split, "x", strength, "a");
    let rest = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    link(&mut g, split, "y", rest, "a");
    link(&mut g, split, "z", rest, "b");
    link(&mut g, rest, "result", strength, "b");
    let unit = g.add_node(&CATALOG, "divide", [0.0, 0.0]).unwrap();
    link(&mut g, light, "color", unit, "a");
    link(&mut g, strength, "result", unit, "b");
    let colored = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    link(&mut g, unit, "result", colored, "a");
    link(&mut g, lit, "result", colored, "b");
    let dimmed = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, dimmed, "b", json!(0.8)).unwrap();
    link(&mut g, colored, "result", dimmed, "a");
    link(&mut g, dimmed, "result", each, "color");
    Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}")))
}

/// Point lights alone, no sun: All Lights through Posterize cuts both lights into flat bands, an
/// Each Light Output with a hard step gives each light a band of its own colour, where Other
/// Lights alone shades smoothly.
#[test]
fn every_light_is_banded_through_all_lights_and_each_light_where_other_lights_is_smooth() {
    let Some(gpu) = gpu() else { return };
    let smooth = two_lights_row(&gpu, Arc::new(compile(&showing_light("otherLights", "color", 0.5).0).unwrap()), "each-light-other-lights");

    let (mut g, _, times) = showing_light("allLights", "color", 0.5);
    let bands = g.add_node(&CATALOG, "posterize", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, bands, "steps", json!(3.0)).unwrap();
    let out = g.nodes.iter().find(|n| n.kind == "customLighting").unwrap().id;
    g.disconnect(&PinRef::new(out, "color"));
    link(&mut g, times, "result", bands, "value");
    link(&mut g, bands, "result", out, "color");
    let posterized = two_lights_row(&gpu, Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}"))), "each-light-all-lights-posterized");

    let each = two_lights_row(&gpu, each_light_banded(0.3, false), "each-light-step");

    let (left, right) = (&each[..each.len() / 2], &each[each.len() / 2..]);
    let red = |p: &[u8; 4]| p[0] > 100 && p[0] > p[2] + 80;
    let blue = |p: &[u8; 4]| p[2] > 100 && p[2] > p[0] + 80;
    assert!(right.iter().filter(|p| red(p)).count() > 4 && !right.iter().any(blue), "a red band on the red light's side: {right:?}");
    assert!(left.iter().filter(|p| blue(p)).count() > 4 && !left.iter().any(red), "a blue band on the blue light's side: {left:?}");
    assert!(colours(left) <= 3 && colours(right) <= 3, "each side a few flat shades: {} and {}", colours(left), colours(right));

    let smooth_shades = colours(&smooth);
    assert!(smooth_shades >= 12, "Other Lights shades smoothly: {smooth_shades} colours");
    for (what, row) in [("All Lights posterized", &posterized), ("Each Light", &each)] {
        assert!(colours(row) * 3 < smooth_shades, "{what}: flat bands, {} colours against {smooth_shades}", colours(row));
    }
    // All Lights reads both lights: both sides are lit, each in its light's colour.
    let (left, right) = (&posterized[..posterized.len() / 2], &posterized[posterized.len() / 2..]);
    assert!(right.iter().any(red) && left.iter().any(blue), "both lights in the bands: {posterized:?}");
}

/// A wide block facing the camera, lit from the upper left by the sun, drawn with `material`:
/// the middle row of pixels across its face. With `BAYLEAF_PICTURES` set, the picture is written
/// there as `name`.png.
fn block_face_row(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>, name: &str) -> Vec<[u8; 4]> {
    let mut scene = Scene::new();
    let block = object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"}),
        [0.0; 3],
        [0.0; 3],
    );
    scene.set_component(block, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [2.4, 2.4, 0.4]})).unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-30.0, -40.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
    let image = gpu.render(&frame, 64, 64).unwrap();
    if let Some(dir) = std::env::var_os("BAYLEAF_PICTURES") {
        image.write_png(&std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
    (14..50).map(|x| image.pixel(x, 32).unwrap()).collect()
}

/// A toon material: `light`'s Strength (Lit Surface's or All Lights') cut into 3 bands as its
/// colour, with a normal map of ridges across it into the Custom Lighting Output's Normal when
/// `bumpy`.
fn banded_toon(light: &str, bumpy: bool) -> Arc<bayleaf_render::CompiledMaterial> {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let source = g.add_node(&CATALOG, light, [0.0, 0.0]).unwrap();
    let bands = g.add_node(&CATALOG, "posterize", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, bands, "steps", json!(3.0)).unwrap();
    link(&mut g, source, "strength", bands, "value");
    link(&mut g, bands, "result", out, "color");
    if bumpy {
        // Ridges along y: the map's red swings with the position across the face.
        let position = g.add_node(&CATALOG, "position", [0.0, 0.0]).unwrap();
        let split = g.add_node(&CATALOG, "split", [0.0, 0.0]).unwrap();
        link(&mut g, position, "position", split, "vector");
        let often = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, often, "b", json!(12.0)).unwrap();
        link(&mut g, split, "x", often, "a");
        let wave = g.add_node(&CATALOG, "sine", [0.0, 0.0]).unwrap();
        link(&mut g, often, "result", wave, "value");
        let half = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, half, "b", json!(0.45)).unwrap();
        link(&mut g, wave, "result", half, "a");
        let red = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, red, "b", json!(0.5)).unwrap();
        link(&mut g, half, "result", red, "a");
        let color = g.add_node(&CATALOG, "vector", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, color, "y", json!(0.5)).unwrap();
        g.set_value(&CATALOG, color, "z", json!(1.0)).unwrap();
        link(&mut g, red, "result", color, "x");
        let map = g.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
        link(&mut g, color, "vector", map, "color");
        link(&mut g, map, "normal", out, "normal");
    }
    Arc::new(compile(&g).unwrap_or_else(|p| panic!("{p:?}")))
}

/// A toon material bands a normal-mapped surface: with ridges in the Custom Lighting Output's
/// Normal, the face that takes one band flat takes several, through Lit Surface and through All
/// Lights alike; and Lit Surface with a flat normal lights the surface as the engine does.
#[test]
fn a_toon_material_bands_the_bumps_of_its_normal_map_and_lit_surface_lights_the_standard_way() {
    let Some(gpu) = gpu() else { return };
    for light in ["litSurface", "allLights"] {
        let flat = block_face_row(&gpu, banded_toon(light, false), &format!("toon-{light}-flat"));
        let bumpy = block_face_row(&gpu, banded_toon(light, true), &format!("toon-{light}-bumpy"));
        assert!(brightness(flat[flat.len() / 2]) > 0, "{light}: the face is lit: {flat:?}");
        assert!(colours(&flat) <= 2, "{light}: flat, the face is one band: {flat:?}");
        assert!(colours(&bumpy) > colours(&flat), "{light}: the ridges cross bands: {bumpy:?}");
        assert_ne!(flat, bumpy, "{light}: the normal map changes the bands");
    }

    // Lit Surface's colour with the block's own values: as the Material Output draws it.
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let lit = g.add_node(&CATALOG, "litSurface", [0.0, 0.0]).unwrap();
    link(&mut g, lit, "color", out, "color");
    let custom = block_face_row(&gpu, Arc::new(compile(&g).unwrap()), "lit-surface-color");
    let mut standard = Graph::new(&CATALOG);
    let output = standard.nodes[0].id;
    standard.set_value(&CATALOG, output, "baseColor", json!([0.8, 0.8, 0.8])).unwrap();
    let engine = block_face_row(&gpu, Arc::new(compile(&standard).unwrap()), "material-output");
    for (own, drawn) in custom.iter().zip(&engine) {
        assert!((0..3).all(|c| own[c].abs_diff(drawn[c]) <= 6), "Lit Surface lights it as the engine does: {own:?} against {drawn:?}");
    }
}

/// The floor in a cube's shadow from the sun, with `material`: (under the cube, away from it).
fn shadowed_floor(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>) -> ([u8; 4], [u8; 4]) {
    let sun = ("directionalLight", json!({"color": [1, 1, 1], "intensity": 1.5, "shadows": true}), [0.0, 5.0, 0.0], [-90.0, 0.0, 0.0]);
    let mut scene = floor_scene(&[sun]);
    let floor = scene.world_matrices()[0].0;
    scene
        .set_component(
            floor,
            "mesh",
            json!({"model": "shapes/Plane.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9, "material": "m.bmaterial"}),
        )
        .unwrap();
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}), [3.0, 2.0, 0.0], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(3.0, 6.0, 9.0), Vec3::new(3.0, 0.0, 0.0), 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
    let under = camera_pixel(&frame.camera, Vec3::new(3.0, 0.0, 0.3), 64);
    let away = camera_pixel(&frame.camera, Vec3::new(-1.5, 0.0, 0.3), 64);
    let image = gpu.render(&frame, 64, 64).unwrap();
    (image.pixel(under.0, under.1).unwrap(), image.pixel(away.0, away.1).unwrap())
}

#[test]
fn all_lights_and_each_light_take_the_sun_s_shadow() {
    let Some(gpu) = gpu() else { return };
    let all = Arc::new(compile(&showing_light("allLights", "color", 0.5).0).unwrap());
    let (under, away) = shadowed_floor(&gpu, all);
    assert!(brightness(away) > brightness(under) + 80, "All Lights: the floor under the cube is in shadow: under {under:?}, away {away:?}");
    let (under, away) = shadowed_floor(&gpu, each_light_banded(0.3, true));
    assert!(brightness(away) > brightness(under) + 80, "This Light's Shadow: under {under:?}, away {away:?}");
    // Without the shadow read, the band covers both.
    let (under, away) = shadowed_floor(&gpu, each_light_banded(0.3, false));
    assert!(brightness(away).abs_diff(brightness(under)) < 30, "the band alone ignores the shadow: under {under:?}, away {away:?}");
}

/// A cube turned so three faces and the edges between them show, with `material`: the whole picture.
fn turned_cube(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>) -> Vec<Vec<[u8; 4]>> {
    let mut scene = Scene::new();
    let id = mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    scene
        .set_component(id, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"}))
        .unwrap();
    scene.set_component(id, "transform", json!({"position": [0, 0, 0], "rotation": [30, 40, 0], "scale": [1, 1, 1]})).unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-40.0, -30.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, material));
    let image = gpu.render(&frame, 96, 96).unwrap();
    (0..96).map(|y| (0..96).map(|x| image.pixel(x, y).unwrap()).collect()).collect()
}

#[test]
fn a_hard_edged_shape_gets_a_closed_outline() {
    let Some(gpu) = gpu() else { return };
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "output", [0.0, 0.0]).unwrap();
    let plain = turned_cube(&gpu, Arc::new(compile(&g).unwrap()));
    g.set_value(&CATALOG, out, "outlineWidth", json!(0.06)).unwrap();
    g.set_value(&CATALOG, out, "outlineColor", json!([1.0, 0.0, 0.0])).unwrap();
    let outlined = turned_cube(&gpu, Arc::new(compile(&g).unwrap()));
    // The cube's own pixels are the ones unlike the corner (the background); the ring is the
    // background pixels right beside them, all round the cube.
    let background = plain[0][0];
    let cube = |x: usize, y: usize| plain[y][x] != background;
    let ring: Vec<(usize, usize)> = (1..95)
        .flat_map(|y| (1..95).map(move |x| (x, y)))
        .filter(|&(x, y)| !cube(x, y) && (cube(x - 1, y) || cube(x + 1, y) || cube(x, y - 1) || cube(x, y + 1)))
        .collect();
    assert!(ring.len() > 100, "the cube shows: {} pixels round it", ring.len());
    let red = |p: [u8; 4]| p[0] > 120 && p[1] < 60 && p[2] < 60;
    let gaps = ring.iter().filter(|&&(x, y)| !red(outlined[y][x])).count();
    // Grown along each face's own normal, the faces part at the cube's edges and the background
    // shows through between them; grown together, the outline closes all round.
    assert!(gaps * 50 < ring.len(), "the outline closes round the cube: {gaps} of {} pixels beside it are not outline", ring.len());
}

/// A cube standing half sunk into a grey floor, seen from above at an angle, with `material`
/// and, when `post`, a thin green post standing in front of it; the whole picture, drawn with
/// `samples` per pixel. Written to `BAYLEAF_PICTURES` (a folder) as `name.png` when set.
fn sunk_cube(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>, post: bool, samples: u32, name: &str) -> Vec<Vec<[u8; 4]>> {
    let mut scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-50.0, -30.0, 0.0])]);
    object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.6, "material": "m.bmaterial"}),
        [0.0; 3],
        [0.0, 25.0, 0.0],
    );
    if post {
        let post =
            object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.1, 0.8, 0.1, 1], "metallic": 0, "roughness": 0.6}), [0.0; 3], [0.0; 3]);
        scene.set_component(post, "transform", json!({"position": [0, 0.5, 1.3], "rotation": [0, 0, 0], "scale": [0.25, 3, 0.1]})).unwrap();
    }
    let camera = CameraView::look_at(Vec3::new(0.0, 1.9, 2.4), Vec3::new(0.0, 0.1, 0.0), 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
    let image = gpu.render_with_samples(&frame, 96, 96, samples).unwrap();
    if let Some(dir) = std::env::var_os("BAYLEAF_PICTURES") {
        image.write_png(&std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
    (0..96).map(|y| (0..96).map(|x| image.pixel(x, y).unwrap()).collect()).collect()
}

/// A blue material with a red outline of `width` round what `around` says (unset when `None`).
fn outlined(width: f32, around: Option<&str>) -> Arc<bayleaf_render::CompiledMaterial> {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "output", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, out, "baseColor", json!([0.1, 0.2, 0.9])).unwrap();
    if width > 0.0 {
        g.set_value(&CATALOG, out, "outlineWidth", json!(width)).unwrap();
        g.set_value(&CATALOG, out, "outlineColor", json!([1.0, 0.0, 0.0])).unwrap();
    }
    if let Some(around) = around {
        g.set_value(&CATALOG, out, "outlineAround", json!(around)).unwrap();
    }
    Arc::new(compile(&g).unwrap())
}

/// Mostly red: the outline, or the outline over most of a pixel.
fn is_red(p: [u8; 4]) -> bool {
    let [r, g, b, _] = p.map(u32::from);
    r > 120 && r > g + 100 && r > b + 100
}

fn is_blue(p: [u8; 4]) -> bool {
    p[2] > p[0] + 40 && p[2] > p[1] + 40
}

#[test]
fn an_outline_round_the_visible_part_closes_along_the_floor_that_cuts_the_shape() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        let plain = sunk_cube(&gpu, outlined(0.0, None), false, samples, &format!("sunk-plain-{samples}"));
        let edges = sunk_cube(&gpu, outlined(0.1, None), false, samples, &format!("sunk-edges-{samples}"));
        let part = sunk_cube(&gpu, outlined(0.1, Some("Visible Part")), false, samples, &format!("sunk-part-{samples}"));
        let cube = |x: usize, y: usize| is_blue(plain[y][x]);
        let floor = |x: usize, y: usize| plain[y][x][..3].iter().max().unwrap() - plain[y][x][..3].iter().min().unwrap() < 16;
        // The cut: the first floor pixels below the cube's (the camera looks down at its front
        // face, which goes into the floor along its bottom edge), past any its edge covers in part.
        let cut: Vec<(usize, usize)> = (2..95)
            .flat_map(|y| (1..95).map(move |x| (x, y)))
            .filter(|&(x, y)| floor(x, y) && !floor(x, y - 1) && (cube(x, y - 1) || cube(x, y - 2)))
            .collect();
        assert!(cut.len() > 20, "the cube shows: {} pixels along its cut", cut.len());
        let red = |picture: &Vec<Vec<[u8; 4]>>| cut.iter().filter(|&&(x, y)| is_red(picture[y][x])).count();
        assert!(red(&edges) * 4 < cut.len(), "round the visible edges, the cut has no outline ({samples} samples): {} of {}", red(&edges), cut.len());
        assert!(red(&part) * 10 > cut.len() * 9, "round the visible part, the band runs along the cut ({samples} samples): {} of {}", red(&part), cut.len());
        // The cube's own pixels keep their colour.
        let inner = (1..95)
            .flat_map(|y| (1..95).map(move |x| (x, y)))
            .filter(|&(x, y)| cube(x, y) && cube(x - 1, y) && cube(x + 1, y) && cube(x, y - 1) && cube(x, y + 1));
        for (x, y) in inner {
            assert!(
                plain[y][x].iter().zip(&part[y][x]).all(|(a, b)| a.abs_diff(*b) <= 2),
                "the cube is as it was at {x}, {y}: {:?} {:?}",
                plain[y][x],
                part[y][x]
            );
        }
    }
}

#[test]
fn an_outline_round_the_whole_shape_shows_over_what_stands_in_front() {
    let Some(gpu) = gpu() else { return };
    for samples in [1, 4] {
        let alone = sunk_cube(&gpu, outlined(0.0, None), false, samples, &format!("post-alone-{samples}"));
        let plain = sunk_cube(&gpu, outlined(0.0, None), true, samples, &format!("post-plain-{samples}"));
        let part = sunk_cube(&gpu, outlined(0.1, Some("Visible Part")), true, samples, &format!("post-part-{samples}"));
        let whole = sunk_cube(&gpu, outlined(0.1, Some("Whole Shape")), true, samples, &format!("post-whole-{samples}"));
        let green = |p: [u8; 4]| p[1] > p[0] + 40 && p[1] > p[2] + 40;
        let cube = |x: usize, y: usize| is_blue(alone[y][x]);
        // The cube's top edge where the post hides it: post pixels right above where the cube shows
        // without the post. (Its bottom edge is the cut, and the whole shape goes on below the floor.)
        let hidden: Vec<(usize, usize)> =
            (1..95).flat_map(|y| (1..95).map(move |x| (x, y))).filter(|&(x, y)| green(plain[y][x]) && !cube(x, y) && cube(x, y + 1)).collect();
        assert!(hidden.len() > 3, "the post hides some of the cube's edge: {} pixels", hidden.len());
        let red = |picture: &Vec<Vec<[u8; 4]>>| hidden.iter().filter(|&&(x, y)| is_red(picture[y][x])).count();
        assert!(red(&part) * 2 < hidden.len(), "round the visible part, the hidden edge has no band ({samples} samples): {} of {}", red(&part), hidden.len());
        assert!(
            red(&whole) * 4 > hidden.len() * 3,
            "round the whole shape, the band shows over the post ({samples} samples): {} of {}",
            red(&whole),
            hidden.len()
        );
        // Over the cube itself the post stays as it is.
        let over: Vec<(usize, usize)> =
            (1..95).flat_map(|y| (1..95).map(move |x| (x, y))).filter(|&(x, y)| cube(x, y) && cube(x, y - 1) && cube(x, y + 1) && green(plain[y][x])).collect();
        assert!(over.iter().all(|&(x, y)| green(whole[y][x])), "the post in front of the cube keeps its colour");
    }
}

#[test]
fn an_outline_round_the_whole_shape_shows_a_shape_a_wall_hides_completely() {
    let Some(gpu) = gpu() else { return };
    let picture = |material| {
        let mut scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-50.0, -30.0, 0.0])]);
        object(
            &mut scene,
            "mesh",
            json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.6, "material": "m.bmaterial"}),
            [0.0, 0.5, 0.0],
            [0.0; 3],
        );
        let wall =
            object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.1, 0.8, 0.1, 1], "metallic": 0, "roughness": 0.6}), [0.0; 3], [0.0; 3]);
        scene.set_component(wall, "transform", json!({"position": [0, 1.5, 1.5], "rotation": [0, 0, 0], "scale": [4, 3, 0.2]})).unwrap();
        let camera = CameraView::look_at(Vec3::new(0.0, 1.5, 5.0), Vec3::new(0.0, 0.5, 0.0), 50.0, 1.0);
        let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
        let image = gpu.render(&frame, 64, 64).unwrap();
        (0..64 * 64).filter(|i| is_red(image.pixel(i % 64, i / 64).unwrap())).count()
    };
    // The wall hides all of the cube; a shape with an outline is still drawn (not left out as
    // hidden behind others), so its whole-shape band shows.
    assert_eq!(picture(outlined(0.1, Some("Visible Part"))), 0, "nothing of the cube shows");
    assert!(picture(outlined(0.1, Some("Whole Shape"))) > 40, "its outline shows through the wall");
}

#[test]
fn post_processing_effects_each_change_the_picture_as_they_say() {
    let Some(gpu) = gpu() else { return };
    use bayleaf_render::PostSettings;
    // A bright orange cube in the middle on a grey floor, under a sun, against a grey background.
    let mut scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0, 5.0, 0.0], [-60.0, 20.0, 0.0])]);
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1.0, 0.5, 0.1, 1], "metallic": 0, "roughness": 0.6}), [0.0, 0.5, 0.0], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 2.5, 4.0), Vec3::new(0.0, 0.3, 0.0), 50.0, 1.0);
    let base = extract(&scene, camera, OPTIONS);
    let render = |post: PostSettings| {
        let mut frame = base.clone();
        frame.post = post;
        gpu.render(&frame, 96, 96).unwrap()
    };
    let plain = render(PostSettings::default());
    let centre = camera_pixel(&base.camera, Vec3::new(0.0, 0.5, 0.5), 96);
    let at = |image: &bayleaf_render::Image, p: (u32, u32)| image.pixel(p.0, p.1).unwrap();
    let light = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);

    let darker = render(PostSettings { exposure: 0.4, ..PostSettings::default() });
    assert!(light(at(&darker, centre)) + 60 < light(at(&plain, centre)), "less exposure, darker");

    let grey = render(PostSettings { saturation: 0.0, ..PostSettings::default() });
    let [r, g, b, _] = at(&grey, centre);
    assert!(r.abs_diff(g) < 6 && g.abs_diff(b) < 6, "no saturation, grey: {:?}", [r, g, b]);

    let corner = (2, 2);
    let vignetted = render(PostSettings { vignette: 0.8, ..PostSettings::default() });
    assert!(light(at(&vignetted, corner)) + 30 < light(at(&plain, corner)), "darker corners");
    assert!(light(at(&vignetted, centre)).abs_diff(light(at(&plain, centre))) < 12, "the middle as it was");

    // An overbright cube: without tone mapping its colour clips; with it, it keeps its hue.
    let mut bright = base.clone();
    // Only the cube (the orange item), not the floor.
    for item in bright.items.iter_mut().filter(|i| (i.color.y - 0.5).abs() < 1e-3) {
        item.color *= Vec4::new(6.0, 6.0, 6.0, 1.0);
    }
    let render_bright = |post: PostSettings| {
        let mut frame = bright.clone();
        frame.post = post;
        gpu.render(&frame, 96, 96).unwrap()
    };
    let clipped = at(&render_bright(PostSettings::default()), centre);
    let mapped = at(&render_bright(PostSettings { tone_mapping: true, ..PostSettings::default() }), centre);
    assert!(clipped[0] == 255 && clipped[1] == 255, "clipped: {clipped:?}");
    assert!(mapped[0] > mapped[1] && mapped[1] > mapped[2], "tone mapped keeps orange: {mapped:?}");

    // Bloom: the overbright cube's glow reaches past its edge onto the floor beside it.
    let beside = camera_pixel(&base.camera, Vec3::new(0.85, 0.05, 0.6), 96);
    let glow = render_bright(PostSettings { bloom: 1.0, bloom_threshold: 1.0, ..PostSettings::default() });
    assert!(light(at(&glow, beside)) > light(at(&render_bright(PostSettings::default()), beside)) + 20, "a glow beside the cube");

    // Depth fog: the far floor takes the fog colour, the near one less so.
    let fogged = render(PostSettings { fog: Some(([0.0, 0.0, 1.0], 2.0, 8.0)), ..PostSettings::default() });
    let far = camera_pixel(&base.camera, Vec3::new(0.0, 0.0, -6.0), 96);
    let [r, _, b, _] = at(&fogged, far);
    assert!(b > r + 60, "the far floor is blue fog: {:?}", at(&fogged, far));

    // Ambient occlusion: where the cube meets the floor goes darker.
    let crease = camera_pixel(&base.camera, Vec3::new(0.0, 0.02, 0.55), 96);
    let occluded = render(PostSettings { occlusion: 1.0, occlusion_radius: 0.4, ..PostSettings::default() });
    assert!(light(at(&occluded, crease)) + 15 < light(at(&plain, crease)), "the crease darkens");
    // Open floor away from the cube does not hide itself: it keeps its light.
    let open = camera_pixel(&base.camera, Vec3::new(1.6, 0.0, 1.4), 96);
    assert!(light(at(&occluded, open)).abs_diff(light(at(&plain, open))) <= 6, "flat ground stays: {:?} {:?}", at(&occluded, open), at(&plain, open));

    // Antialiasing changes only edges, Fast and Fine alike: the middle of the cube stays.
    use bayleaf_scene::post::Antialiasing;
    for choice in [Antialiasing::Fast, Antialiasing::Fine] {
        let smoothed = render(PostSettings { antialiasing: choice, ..PostSettings::default() });
        assert_eq!(at(&smoothed, centre), at(&plain, centre), "{choice:?}");
        let changed = smoothed.pixels.chunks(4).zip(plain.pixels.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 4)).count();
        assert!(changed > 0, "{choice:?} softens the cube's edges");
    }
}

#[test]
fn a_target_without_multisampling_draws_the_same_scene_with_harder_edges() {
    let Some(gpu) = gpu() else { return };
    let mut scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0, 5.0, 0.0], [-60.0, 20.0, 0.0])]);
    object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [1.0, 0.5, 0.1, 1], "metallic": 0, "roughness": 0.6}),
        [0.0, 0.5, 0.0],
        [0.0, 30.0, 0.0],
    );
    let camera = CameraView::look_at(Vec3::new(0.0, 2.5, 4.0), Vec3::new(0.0, 0.3, 0.0), 50.0, 1.0);
    let frame = extract(&scene, camera, OPTIONS);
    let four = gpu.render_with_samples(&frame, 96, 96, 4).unwrap();
    let one = gpu.render_with_samples(&frame, 96, 96, 1).unwrap();
    if !gpu.supported_samples().contains(&4) {
        // A device without multisampling (OpenGL) draws a target asked for 4 samples with 1.
        assert_eq!(four.pixels, one.pixels, "a device without multisampling draws without it");
        return;
    }
    let centre = camera_pixel(&frame.camera, Vec3::new(0.0, 0.5, 0.5), 96);
    let light = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    assert!(light(one.pixel(centre.0, centre.1).unwrap()).abs_diff(light(four.pixel(centre.0, centre.1).unwrap())) <= 6, "the same scene");
    // Multisampled edges step through in-between colours; without, they jump from side to side.
    let jumps = |image: &bayleaf_render::Image| {
        let mut count = 0;
        for y in 0..96 {
            for x in 0..95 {
                if light(image.pixel(x, y).unwrap()).abs_diff(light(image.pixel(x + 1, y).unwrap())) > 120 {
                    count += 1;
                }
            }
        }
        count
    };
    assert!(jumps(&one) > jumps(&four), "multisampling softens the cube's edges: {} hard steps without, {} with", jumps(&one), jumps(&four));
}

#[test]
fn an_additive_item_adds_its_light_and_an_alpha_one_covers() {
    let Some(gpu) = gpu() else { return };
    // A red unlit quad behind, a blue unlit quad in front: covering, it shows blue; adding, purple.
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"image": "", "color": [1.0, 0.0, 0.0, 1.0], "size": [2.0, 2.0]}), [0.0, 0.0, -0.5], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let base = extract(&scene, camera, OPTIONS);
    let front = |additive: bool| {
        let mut frame = base.clone();
        let mut item = frame.items[0].clone();
        item.model = bayleaf_core::math::Mat4::from_translation(Vec3::new(0.0, 0.0, 0.5) - frame.camera.origin.as_vec3());
        item.color = Vec4::new(0.0, 0.0, 1.0, 1.0);
        item.additive = additive;
        // A 3D shape, as particles are; sprites draw by the 2D path, which adds nothing.
        item.sprite = None;
        frame.items.push(item);
        gpu.render(&frame, 32, 32).unwrap().pixel(16, 16).unwrap()
    };
    let covered = front(false);
    let added = front(true);
    assert!(covered[2] > 200 && covered[0] < 40, "covering: blue {covered:?}");
    assert!(added[2] > 200 && added[0] > 200, "adding: red and blue {added:?}");
}

#[test]
fn a_device_that_writes_timestamps_measures_the_gpu_s_time_for_a_frame() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract(&scene, camera, OPTIONS);
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    assert_eq!(renderer.stats().gpu_ms, None, "nothing is read back before the GPU has finished");
    // Once the GPU is done, the next frame reads the first one's time.
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    let stats = renderer.stats();
    if stats.gpu_timed {
        assert!(stats.gpu_ms.is_some_and(|ms| ms > 0.0), "{stats:?}");
    } else {
        eprintln!("skipped: this adapter writes no timestamps");
        assert_eq!(stats.gpu_ms, None, "an adapter that cannot measure says so");
    }
}

#[test]
fn a_data_image_draws_its_numbers_and_a_compressed_one_keeps_its_colour() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let with = |image: bayleaf_assets::Image| {
        let mut frame = extract(&scene, camera, OPTIONS);
        frame.items[0].textures = vec![Some(Arc::new(image))];
        gpu.render(&frame, 64, 64).unwrap().pixel(32, 32).unwrap()
    };
    let grey = [128u8, 128, 128, 255].repeat(16);
    let colour = with(bayleaf_assets::Image::new(11, 4, 4, grey.clone()));
    let data = with(bayleaf_assets::Image { data: true, ..bayleaf_assets::Image::new(13, 4, 4, grey) });
    assert!(brightness(data) > brightness(colour) + 30, "128 as a number is brighter than 128 as an sRGB colour: {data:?} {colour:?}");

    let mut red = bayleaf_assets::Image::new(15, 4, 4, [230u8, 20, 20, 255].repeat(16));
    red.blocks = Some(Arc::new(bayleaf_assets::compress(&red, bayleaf_assets::import::Compression::Bc1).unwrap()));
    let drawn = with(red);
    assert!(drawn[0] > drawn[2] + 60, "the compressed red image draws red: {drawn:?}");
    // Image ids are hashes: one with its top bit set draws its own colour too.
    let high = with(bayleaf_assets::Image::new((1 << 63) | 17, 4, 4, [20u8, 20, 230, 255].repeat(16)));
    assert!(high[2] > high[0] + 60, "an image with a large id draws blue: {high:?}");
}

#[test]
fn an_image_s_light_above_1_is_drawn_and_not_its_clipped_preview() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    mesh(&mut scene, "cube", [0.0, 0.0, 0.0]);
    // A dim light, so a surface brighter than white still draws below white.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 0.3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let with = |id: u64, light: f32| {
        let bits = half::f16::from_f32(light).to_bits();
        let one = half::f16::from_f32(1.0).to_bits();
        let image =
            bayleaf_assets::Image { light: Some([bits, bits, bits, one].repeat(16).into()), ..bayleaf_assets::Image::new(id, 4, 4, [255u8; 4].repeat(16)) };
        let mut frame = extract(&scene, camera, OPTIONS);
        frame.items[0].textures = vec![Some(Arc::new(image))];
        gpu.render(&frame, 64, 64).unwrap().pixel(32, 32).unwrap()
    };
    let (dark, white, bright) = (with(21, 0.05), with(23, 1.0), with(25, 3.0));
    assert!(brightness(dark) + 30 < brightness(white), "the light is drawn, not the white preview: {dark:?} {white:?}");
    assert!(brightness(bright) > brightness(white) + 20, "light above 1 is kept: {bright:?} {white:?}");
}

#[test]
fn a_model_animation_moves_the_model_from_frame_to_frame() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("animated");
    // The wall, sliding 1.5 to the right over a second.
    let mut keys: Vec<u8> = Vec::new();
    for v in [0.0f32, 1.0, 0.0, 0.0, 0.0, 1.5, 0.0, 0.0] {
        keys.extend(v.to_le_bytes());
    }
    std::fs::write(dir.join("slide.bin"), &keys).unwrap();
    let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("wall.gltf")).unwrap()).unwrap();
    gltf["buffers"].as_array_mut().unwrap().push(json!({"uri": "slide.bin", "byteLength": 32}));
    gltf["bufferViews"]
        .as_array_mut()
        .unwrap()
        .extend([json!({"buffer": 1, "byteOffset": 0, "byteLength": 8}), json!({"buffer": 1, "byteOffset": 8, "byteLength": 24})]);
    gltf["accessors"].as_array_mut().unwrap().extend([
        json!({"bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]}),
        json!({"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"}),
    ]);
    gltf["animations"] =
        json!([{"name": "Slide", "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}], "samplers": [{"input": 2, "output": 3}]}]);
    std::fs::write(dir.join("slide.gltf"), gltf.to_string()).unwrap();

    let mut scene = Scene::new();
    let wall = object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "slide.gltf"}), [0.0; 3], [0.0; 3]);
    scene.add_component(wall, "modelAnimation").unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 60.0, 1.0);
    let mut cache = bayleaf_assets::AssetCache::new();
    let mut materials = bayleaf_render::MaterialLibrary::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let mut lit_columns = |time: f32| {
        let mut assets = bayleaf_render::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
        let frame = extract_with(&scene, camera, FrameOptions { time, ..OPTIONS }, &mut assets);
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        let image = gpu.read_back(&target).unwrap();
        (0..64).filter(|x| brightness(image.pixel(*x, 32).unwrap()) > 300).collect::<Vec<u32>>()
    };
    let start = lit_columns(0.0);
    let later = lit_columns(0.9);
    assert!(!start.is_empty() && !later.is_empty(), "the wall shows: {start:?} {later:?}");
    assert!(later[0] > start[0] + 8, "later the same renderer draws it further right: {start:?} then {later:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_world_position_pattern_stays_on_its_surface_wherever_the_view_s_origin_is() {
    let Some(gpu) = gpu() else { return };
    // A floor with a checker of world positions, half a unit to a cell.
    let mut graph = Graph::new(&CATALOG);
    let output = graph.nodes.iter().find(|n| n.kind == "output").unwrap().id;
    let checker = graph.add_node(&CATALOG, "checker", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, checker, "scale", json!(2.0)).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(checker, "value"), to: PinRef::new(output, "baseColor") }).unwrap();
    let material = Arc::new(compile(&graph).unwrap());
    let scene = floor_scene(&[("directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0, 5.0, 0.0], [-60.0, 20.0, 0.0])]);
    let draw = |camera: CameraView| {
        let mut frame = extract(&scene, camera, OPTIONS);
        for item in &mut frame.items {
            item.material = Some(Arc::clone(&material));
        }
        gpu.render(&frame, 64, 64).unwrap()
    };
    // The same view, measured from the world's centre and from the eye (as cameras in the scene
    // are), and from the eye after it has moved a little sideways.
    let (eye, target) = (DVec3::new(0.3, 3.0, 4.0), DVec3::new(0.3, 0.0, 0.0));
    let centred = draw(CameraView::look_at(eye.as_vec3(), target.as_vec3(), 50.0, 1.0));
    let from_eye = draw(CameraView::look_at_world(eye, target, 50.0, 1.0));
    let differing = centred.pixels.chunks(4).zip(from_eye.pixels.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 8)).count();
    assert!(differing < 40, "the cells stay where they are in the world: {differing} pixels differ");
    // Moved by one whole cell pair, the floor looks the same.
    let moved = draw(CameraView::look_at_world(eye + DVec3::X, target + DVec3::X, 50.0, 1.0));
    let shifted = from_eye.pixels.chunks(4).zip(moved.pixels.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 8)).count();
    assert!(shifted < 40, "a unit along, the checker repeats: {shifted} pixels differ");
}

#[test]
fn a_material_shader_the_gpu_refuses_is_reported_without_waiting_on_the_gpu() {
    let Some(gpu) = gpu() else { return };
    // The GPU answers whether it takes a shader without the renderer waiting for it (a browser
    // answers only after the frame); a refused one is still reported and drawn plainly.
    let mut broken = compile(&Graph::new(&CATALOG)).unwrap();
    broken.surface = "fn surface(s: SurfaceIn) -> Surface { return not_a_function(); }".to_owned();
    broken.key ^= 1;
    let mut scene = Scene::new();
    let id = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    scene
        .set_component(id, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "m.bmaterial"}))
        .unwrap();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let frame = extract_with(&scene, camera, OPTIONS, &mut Materials(None, Arc::new(broken)));
    let refused = gpu.render(&frame, 32, 32);
    assert!(matches!(&refused, Err(RenderError::Gpu(m)) if m.contains("refused")), "{:?}", refused.err());
}

#[test]
fn a_skinned_model_bends_on_the_gpu_as_on_the_cpu() {
    let dir = asset_folder("skinned");
    bayleaf_assets::fixtures::skinned_arm(&dir).unwrap();
    let mut scene = Scene::new();
    let wall = object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "arm.gltf"}), [0.0; 3], [0.0; 3]);
    scene.add_component(wall, "modelAnimation").unwrap();
    scene.set_component(wall, "modelAnimation", json!({"animation": "Stretch", "playing": true, "looping": false, "speed": 1})).unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0, 1.0);
    let mut cache = bayleaf_assets::AssetCache::new();
    let mut materials = bayleaf_render::MaterialLibrary::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut frame_at = |time: f32| {
        let mut assets = bayleaf_render::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
        let frame = extract_with(&scene, camera, FrameOptions { time, ..OPTIONS }, &mut assets);
        assert!(assets.warnings.is_empty(), "{:?}", assets.warnings);
        frame
    };
    let (rest, stretched) = (frame_at(0.0), frame_at(0.9));
    assert!(rest.items[0].skin.is_some(), "a model with a skeleton is drawn by its skin");
    let right = |frame: &bayleaf_render::Frame| frame.items[0].local_bounds().1.x;
    assert!(right(&stretched) > right(&rest) + 1.0, "the stretched wall's box reaches further: {} then {}", right(&rest), right(&stretched));

    let Some(gpu) = gpu() else { return };
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let mut lit_columns = |frame: &bayleaf_render::Frame, cpu: bool| {
        renderer.set_cpu_skinning(cpu);
        renderer.render(&gpu.device, &gpu.queue, &target, frame);
        let image = gpu.read_back(&target).unwrap();
        (0..64).filter(|x| brightness(image.pixel(*x, 40).unwrap()) > 300).collect::<Vec<u32>>()
    };
    let (gpu_rest, gpu_stretched) = (lit_columns(&rest, false), lit_columns(&stretched, false));
    let (cpu_rest, cpu_stretched) = (lit_columns(&rest, true), lit_columns(&stretched, true));
    assert!(!gpu_rest.is_empty() && !gpu_stretched.is_empty(), "the wall shows: {gpu_rest:?} {gpu_stretched:?}");
    let ends = |c: &[u32]| (c[0], c[c.len() - 1]);
    let (left, right) = (ends(&gpu_rest), ends(&gpu_stretched));
    assert!(right.1 > left.1 + 8, "its right edge follows the Arm joint: {gpu_rest:?} then {gpu_stretched:?}");
    assert!(right.0.abs_diff(left.0) <= 1, "its left edge stays with Root: {gpu_rest:?} then {gpu_stretched:?}");
    for (on_gpu, on_cpu) in [(&gpu_rest, &cpu_rest), (&gpu_stretched, &cpu_stretched)] {
        let (g, c) = (ends(on_gpu), ends(on_cpu));
        assert!(g.0.abs_diff(c.0) <= 1 && g.1.abs_diff(c.1) <= 1, "the GPU and the CPU pose it alike: {on_gpu:?} and {on_cpu:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sprites_draw_by_layer_and_order_and_an_overlay_shows_over_3d_shapes() {
    let Some(gpu) = gpu() else { return };
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let centre = |scene: &Scene| gpu.render(&extract(scene, camera, OPTIONS), 32, 32).unwrap().pixel(16, 16).unwrap();
    let sprite = |scene: &mut Scene, color: [f32; 3], z: f32, extra: serde_json::Value| {
        let mut value = json!({"color": [color[0], color[1], color[2], 1.0], "size": [2.0, 2.0]});
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        object(scene, "sprite", value, [0.0, 0.0, z], [0.0; 3])
    };

    // Without a layer the nearer sprite covers; a higher layer covers whatever its distance, and so
    // does a higher order within one layer.
    let mut scene = Scene::new();
    sprite(&mut scene, [1.0, 0.0, 0.0], 0.5, json!({}));
    sprite(&mut scene, [0.0, 0.0, 1.0], -0.5, json!({}));
    assert!(centre(&scene)[0] > 200, "the nearer sprite covers");
    let mut scene = Scene::new();
    sprite(&mut scene, [1.0, 0.0, 0.0], 0.5, json!({}));
    sprite(&mut scene, [0.0, 0.0, 1.0], -0.5, json!({"layer": 1}));
    assert!(centre(&scene)[2] > 200, "the higher layer covers, though farther");
    let mut scene = Scene::new();
    sprite(&mut scene, [1.0, 0.0, 0.0], 0.5, json!({"order": -1}));
    sprite(&mut scene, [0.0, 0.0, 1.0], -0.5, json!({}));
    assert!(centre(&scene)[2] > 200, "the higher order covers, though farther");

    // A cube in front hides a sprite in the world, not an overlay.
    for (overlay, shows) in [(false, false), (true, true)] {
        let mut scene = Scene::new();
        mesh(&mut scene, "cube", [0.0, 0.0, 0.5]);
        sprite(&mut scene, [0.0, 1.0, 0.0], -1.0, json!({"overlay": overlay}));
        let pixel = centre(&scene);
        assert_eq!(pixel[1] > 200 && pixel[0] < 60, shows, "overlay {overlay}: {pixel:?}");
    }
}

/// A folder with `frame.png`, 4 by 3 pixels read sharp: red corners, green edges between them,
/// and a middle row of blue then yellow.
fn frame_image(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-render-frame-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (r, g, b, y) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 0, 255]);
    let rows: [[[u8; 4]; 4]; 3] = [[r, g, g, r], [g, b, y, g], [r, g, g, r]];
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 4, 3);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(rows.as_flattened().as_flattened()).unwrap();
    }
    std::fs::write(dir.join("frame.png"), bytes).unwrap();
    let sharp = json!({"format": "bayleaf.import", "version": 3, "image": {"mipmaps": false, "sharp": true}});
    std::fs::write(dir.join("frame.png.bimport"), sharp.to_string()).unwrap();
    dir
}

#[test]
fn a_sprite_cut_in_nine_keeps_its_corners_and_stretches_or_repeats_the_rest() {
    let Some(gpu) = gpu() else { return };
    let dir = frame_image("slices");
    // A sprite 10 by 6 units over the flat view of a 12 unit square, its borders 1 pixel a unit.
    let camera = CameraView::flat(DVec3::ZERO, 6.0, 1.0);
    let colour = |slices: serde_json::Value, x: f64, y: f64| {
        let mut scene = Scene::new();
        let sprite = json!({"color": [1, 1, 1, 1], "size": [10, 6], "image": "frame.png", "slices": slices});
        object(&mut scene, "sprite", sprite, [0.0; 3], [0.0; 3]);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        let (px, py) = camera_pixel(&camera, camera.relative_point(DVec3::new(x, y, 0.0)), 64);
        image.pixel(px, py).unwrap()
    };
    let cut = |tile: bool| json!({"left": 1, "right": 1, "top": 1, "bottom": 1, "pixelsPerUnit": 1, "tile": tile});
    let whole = json!({"left": 0, "right": 0, "top": 0, "bottom": 0, "pixelsPerUnit": 1, "tile": false});
    let is = |p: [u8; 4], want: [bool; 3]| (0..3).all(|c| (p[c] > 150) == want[c]);
    let (red, green, blue, yellow) = ([true, false, false], [false, true, false], [false, false, true], [true, true, false]);

    // A unit in from the sprite's left: the cut keeps the 1 pixel border a unit wide, so its left
    // edge is passed; the whole image stretched still shows its first column there (2.5 units wide).
    let stretched = colour(cut(false), -3.5, 0.0);
    assert!(is(stretched, blue), "past the left edge, the middle: {stretched:?}");
    let uncut = colour(whole, -3.5, 0.0);
    assert!(is(uncut, green), "the whole image stretched: still the left column: {uncut:?}");
    let corner = colour(cut(false), 4.6, 2.6);
    assert!(is(corner, red), "the top right corner keeps its unit: {corner:?}");
    let edge = colour(cut(false), 0.5, -2.6);
    assert!(is(edge, green), "the bottom edge between the corners: {edge:?}");

    // The middle's two columns stretch over its 8 units, or repeat every 2.
    let (stretched, repeated) = (colour(cut(false), -2.5, 0.0), colour(cut(true), -2.5, 0.0));
    assert!(is(stretched, blue), "stretched, still the middle's first column: {stretched:?}");
    assert!(is(repeated, yellow), "repeated, its second column: {repeated:?}");
    let again = colour(cut(true), -1.5, 0.0);
    assert!(is(again, blue), "and then its first again: {again:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_object_following_a_joint_moves_with_it_and_the_skeleton_can_be_drawn() {
    let dir = asset_folder("follow");
    bayleaf_assets::fixtures::skinned_arm(&dir).unwrap();
    let mut scene = Scene::new();
    let arm = object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "arm.gltf"}), [0.0; 3], [0.0; 3]);
    scene.add_component(arm, "modelAnimation").unwrap();
    scene.set_component(arm, "modelAnimation", json!({"animation": "Stretch", "playing": true, "looping": false, "speed": 1})).unwrap();
    // A sword in the hand: half a unit above the Hand joint.
    let sword = scene.create_object(Some(arm), "Sword").unwrap();
    scene.add_component(sword, "mesh").unwrap();
    scene.set_component(sword, "transform", json!({"position": [0.0, 0.5, 0.0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    scene.add_component(sword, "followJoint").unwrap();
    scene.set_component(sword, "followJoint", json!({"joint": "Hand"})).unwrap();
    let mut cache = bayleaf_assets::AssetCache::new();
    let mut materials = bayleaf_render::MaterialLibrary::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0, 1.0);
    let mut sword_at = |scene: &Scene, time: f32| {
        let mut assets = bayleaf_render::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
        let frame = extract_with(scene, camera, FrameOptions { time, ..OPTIONS }, &mut assets);
        let lines = bayleaf_render::skeleton_lines(scene, arm, time, &mut assets).expect("the arm has a skeleton");
        (frame.items.iter().find(|i| i.object == sword).expect("the sword is drawn").model.w_axis.truncate(), lines)
    };
    let ((rest, rest_lines), (stretched, stretched_lines)) = (sword_at(&scene, 0.0), sword_at(&scene, 0.9));
    assert!((rest.x - 1.0).abs() < 1e-3 && (rest.y - 0.5).abs() < 1e-3, "at rest, the Hand joint's place plus its own: {rest}");
    assert!(stretched.x > rest.x + 1.0 && (stretched.y - 0.5).abs() < 1e-3, "it goes where the joint goes: {stretched}");
    assert_eq!(rest_lines.len(), 2, "Root to Arm, Arm to Hand");
    let reach = |lines: &[(Vec3, Vec3)]| lines.iter().map(|(_, b)| b.x).fold(f32::MIN, f32::max);
    assert!(reach(&stretched_lines) > reach(&rest_lines) + 1.0, "the drawn skeleton follows the pose");
    // Without its component, the sword stays where its Transform puts it.
    scene.remove_component(sword, "followJoint").unwrap();
    assert!(sword_at(&scene, 0.9).0.x.abs() < 1e-3);
    std::fs::remove_dir_all(&dir).ok();
}

/// A 2 x 2 square facing +Z named `name` in `dir`, with normals, both sets of texture coordinates,
/// vertex colours `color` and `material`; `images` are PNG files of one colour each beside it.
fn material_square(dir: &std::path::Path, name: &str, color: [f32; 4], material: serde_json::Value, images: &[(&str, [u8; 4])]) {
    for (file, pixel) in images {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(pixel).unwrap();
        }
        std::fs::write(dir.join(file), bytes).unwrap();
    }
    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend([[0.0f32, 0.0, 1.0]; 4].iter().flatten().flat_map(|f| f.to_le_bytes()));
    bin.extend([[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]].iter().flatten().flat_map(|f| f.to_le_bytes()));
    bin.extend([color; 4].iter().flatten().flat_map(|f| f.to_le_bytes()));
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join(format!("{name}.bin")), &bin).unwrap();
    let textures: Vec<serde_json::Value> = (0..images.len()).map(|i| json!({"source": i})).collect();
    let sources: Vec<serde_json::Value> = images.iter().map(|(file, _)| json!({"uri": file})).collect();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "extensionsUsed": ["KHR_materials_emissive_strength", "KHR_materials_unlit"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_1": 2, "COLOR_0": 3}, "indices": 4, "material": 0}]}],
        "materials": [material],
        "textures": textures,
        "images": sources,
        "buffers": [{"uri": format!("{name}.bin"), "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": 96, "byteLength": 32},
            {"buffer": 0, "byteOffset": 128, "byteLength": 64},
            {"buffer": 0, "byteOffset": 192, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join(format!("{name}.gltf")), gltf.to_string()).unwrap();
}

#[test]
fn a_model_s_material_hides_its_back_cuts_by_alpha_glows_and_darkens_where_occluded() {
    let Some(gpu) = gpu() else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-render-model-material-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let grey = |extra: serde_json::Value| {
        let mut material = json!({"pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.6, 0.6, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}});
        material.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        material
    };
    let white = [1.0; 4];
    material_square(&dir, "two-sided", white, grey(json!({"doubleSided": true})), &[]);
    material_square(&dir, "one-sided", white, grey(json!({})), &[]);
    let see_through = |cutoff: f32| json!({"pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.6, 0.6, 0.4], "metallicFactor": 0.0, "roughnessFactor": 0.9}, "alphaMode": "MASK", "alphaCutoff": cutoff});
    material_square(&dir, "cut", white, see_through(0.5), &[]);
    material_square(&dir, "kept", white, see_through(0.2), &[]);
    material_square(
        &dir,
        "glowing",
        white,
        grey(json!({"emissiveFactor": [1.0, 0.0, 0.0], "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 3.0}}})),
        &[],
    );
    material_square(&dir, "blue", [0.1, 0.2, 1.0, 1.0], grey(json!({})), &[]);
    material_square(&dir, "occluded", white, grey(json!({"occlusionTexture": {"index": 0, "texCoord": 1}})), &[("dark.png", [0, 0, 0, 255])]);
    material_square(&dir, "unlit", white, grey(json!({"extensions": {"KHR_materials_unlit": {}}})), &[]);

    let front = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 40.0, 1.0);
    let behind = CameraView::look_at(Vec3::new(0.0, 0.0, -5.0), Vec3::ZERO, 40.0, 1.0);
    let draw = |model: Option<&str>, camera: &CameraView, lit: bool| {
        let mut scene = Scene::new();
        if let Some(model) = model {
            object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.9, "model": format!("{model}.gltf")}), [0.0; 3], [0.0; 3]);
        }
        if lit {
            object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2, "shadows": false}), [0.0; 3], [0.0; 3]);
        }
        render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), *camera).pixel(32, 32).unwrap()
    };
    let (empty_front, empty_behind) = (draw(None, &front, true), draw(None, &behind, true));

    assert_ne!(draw(Some("two-sided"), &behind, true), empty_behind, "a two-sided material shows from behind");
    assert_eq!(draw(Some("one-sided"), &behind, true), empty_behind, "a one-sided material hides its back");
    assert_ne!(draw(Some("one-sided"), &front, true), empty_front, "and shows its front");

    assert_eq!(draw(Some("cut"), &front, true), empty_front, "alpha below the cutoff leaves the pixel out");
    let (kept, opaque) = (draw(Some("kept"), &front, true), draw(Some("one-sided"), &front, true));
    assert!(kept.iter().zip(opaque).all(|(a, b)| a.abs_diff(b) <= 2), "alpha at the cutoff or above covers fully, as opaque: {kept:?} against {opaque:?}");

    let (plain, glowing) = (draw(Some("one-sided"), &front, false), draw(Some("glowing"), &front, false));
    assert!(glowing[0] > plain[0] + 60 && glowing[0] > glowing[1] + 60, "light given off shows in its colour without lights: {glowing:?} from {plain:?}");

    let blue = draw(Some("blue"), &front, true);
    assert!(blue[2] > blue[0] + 40, "vertex colours tint the surface: {blue:?}");

    let occluded = draw(Some("occluded"), &front, false);
    assert!(brightness(occluded) + 30 < brightness(plain), "occlusion darkens the light from all around: {occluded:?} against {plain:?}");

    let (unlit_dark, unlit_lit) = (draw(Some("unlit"), &front, false), draw(Some("unlit"), &front, true));
    assert_eq!(unlit_dark, unlit_lit, "an unlit material does not change with the light");
    assert!(brightness(unlit_dark) > brightness(plain), "and shows its colour as it is: {unlit_dark:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_texture_transform_turns_a_model_s_image_counter_clockwise() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("texture-transform");
    // A quarter turn, then moved right by one: u' = 1 - v, v' = u. The red and blue halves of the
    // image (left and right) land on the bottom and top of the square.
    let material = json!({
        "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform": {"rotation": std::f32::consts::FRAC_PI_2, "offset": [1.0, 0.0]}}},
            "metallicFactor": 0.0
        },
        "extensions": {"KHR_materials_unlit": {}}
    });
    material_square(&dir, "turned", [1.0; 4], material, &[]);
    let path = dir.join("turned.gltf");
    let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    gltf["textures"] = json!([{"source": 0}]);
    gltf["images"] = json!([{"uri": "stripes.png"}]);
    gltf["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_texture_transform"]);
    std::fs::write(&path, gltf.to_string()).unwrap();
    let mut scene = Scene::new();
    object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "turned.gltf"}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 40.0, 1.0);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let (top, bottom) = (image.pixel(24, 24).unwrap(), image.pixel(24, 40).unwrap());
    assert!(top[2] > top[0] + 100, "the image's right half is on top: {top:?}");
    assert!(bottom[0] > bottom[2] + 100, "and its left half at the bottom: {bottom:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_sprite_s_normal_map_turns_its_pixels_toward_or_away_from_2d_lights() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("normals");
    // Two pixels: the left one turned left, the right one turned right (45° each).
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[38, 128, 218, 255, 218, 128, 218, 255]).unwrap();
    }
    std::fs::write(dir.join("bump.png"), png_bytes).unwrap();
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let at = |x: f64| camera_pixel(&camera, camera.relative_point(DVec3::new(x, 0.0, 0.0)), 64);
    // A grey sprite 4 wide, lit by a point light off to its left.
    let shade = |normal: &str, scale_x: f32| {
        let mut scene = Scene::new();
        let sprite = object(&mut scene, "sprite", json!({"color": [0.4, 0.4, 0.4, 1], "size": [4, 2], "normal": normal}), [0.0; 3], [0.0; 3]);
        scene.set_component(sprite, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [scale_x, 1, 1]})).unwrap();
        let light = json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 10, "falloff": 0.2, "angle": 60, "softness": 0.3});
        object(&mut scene, "light2d", light, [-4.0, 0.0, 0.0], [0.0; 3]);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        let ((lx, ly), (rx, ry)) = (at(-1.0), at(1.0));
        (brightness(image.pixel(lx, ly).unwrap()), brightness(image.pixel(rx, ry).unwrap()))
    };
    let (left, right) = shade("", 1.0);
    assert!(left > 100 && left.abs_diff(right) < 15, "without a normal map both halves take the same light: {left} {right}");
    let (toward, away) = shade("bump.png", 1.0);
    assert!(toward > left + 30, "the pixel turned toward the light takes more than a flat one: {toward} {left}");
    assert!(away + 60 < right, "the pixel turned away takes less: {away} {right}");
    // Mirrored, its pixels swap sides and their normals turn with them: the left side still faces the light.
    let (toward, away) = shade("bump.png", -1.0);
    assert!(toward > away + 100, "a mirrored sprite's normals turn with it: {toward} {away}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_shape_far_out_of_view_leaves_the_sun_s_shadows_in_view_as_sharp() {
    let Some(gpu) = gpu() else { return };
    let sun = ("directionalLight", json!({"color": [1, 1, 1], "intensity": 1.5, "shadows": true}), [0.0, 5.0, 0.0], [-70.0, 20.0, 0.0]);
    let mut scene = floor_scene(&[sun]);
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}), [0.0, 0.5, 0.0], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 6.0, 9.0), Vec3::ZERO, 50.0, 1.0);
    let before = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    // A box fallen far below the level, nowhere near the view.
    object(
        &mut scene,
        "mesh",
        json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.9}),
        [40.0, -3000.0, 0.0],
        [0.0; 3],
    );
    let after = gpu.render(&extract(&scene, camera, OPTIONS), 64, 64).unwrap();
    let changed = (0..64)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .filter(|(x, y)| brightness(before.pixel(*x, *y).unwrap()).abs_diff(brightness(after.pixel(*x, *y).unwrap())) > 30)
        .count();
    assert!(changed < 8, "{changed} pixels of the view changed with a box far out of it");
}

#[test]
fn a_shape_out_of_view_is_not_drawn_but_still_casts_its_shadow_into_it() {
    let Some(gpu) = gpu() else { return };
    // A sun at 45 degrees toward -z, over a floor the camera looks straight down at.
    let sun = ("directionalLight", json!({"color": [1, 1, 1], "intensity": 1.5, "shadows": true}), [0.0, 5.0, 0.0], [-45.0, 0.0, 0.0]);
    let camera = top_down();
    let render = |pillar: bool| {
        let mut scene = floor_scene(std::slice::from_ref(&sun));
        if pillar {
            // Twenty units tall, beyond the view's edge: its shadow reaches across the middle.
            let id = mesh(&mut scene, "cube", [0.0, 10.0, 12.0]);
            scene.set_component(id, "transform", json!({"position": [0, 10, 12], "rotation": [0, 0, 0], "scale": [1, 20, 1]})).unwrap();
        }
        let frame = extract(&scene, camera, OPTIONS);
        gpu.render_counted(&frame, 64, 64, bayleaf_render::DEFAULT_SAMPLES).unwrap()
    };
    let (without, drawn_without) = render(false);
    let (with, drawn_with) = render(true);
    assert_eq!(drawn_with.triangles, drawn_without.triangles, "the pillar out of view is not drawn");
    let frame = extract(&floor_scene(&[]), camera, OPTIONS);
    let (middle, aside) = (camera_pixel(&frame.camera, Vec3::ZERO, 64), camera_pixel(&frame.camera, Vec3::new(3.0, 0.0, 0.0), 64));
    let at = |image: &bayleaf_render::Image, (x, y): (u32, u32)| brightness(image.pixel(x, y).unwrap());
    assert!(at(&with, aside) > at(&with, middle) + 60, "its shadow falls across the middle: {} beside {}", at(&with, middle), at(&with, aside));
    assert!(at(&without, middle).abs_diff(at(&without, aside)) < 30, "and only its");
}

#[test]
fn copies_of_one_shape_and_look_draw_in_one_call() {
    let Some(gpu) = gpu() else { return };
    let camera = CameraView::look_at(Vec3::new(0.0, 8.0, 14.0), Vec3::ZERO, 60.0, 1.0);
    let drawn = |count: i32| {
        let mut scene = Scene::new();
        for i in 0..count {
            mesh(&mut scene, "cube", [(i % 6) as f32 * 1.5 - 4.0, 0.0, (i / 6) as f32 * 1.5 - 3.0]);
        }
        gpu.render_counted(&extract(&scene, camera, OPTIONS), 64, 64, bayleaf_render::DEFAULT_SAMPLES).unwrap().1
    };
    let (one, many) = (drawn(1), drawn(30));
    assert_eq!(many.draw_calls, one.draw_calls, "thirty cubes alike are one instanced call");
    assert_eq!(many.triangles, one.triangles * 30, "and every one of them is drawn");
}

#[test]
fn every_one_of_many_small_lights_lights_the_floor_it_reaches_and_not_between() {
    let Some(gpu) = gpu() else { return };
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 128, 128);
    // Seven rows of seven small lights low over the floor, far more than light every point; then
    // the same lights moved to between where they were, drawn by the same renderer.
    for shift in [0.0, 1.0] {
        let spots: Vec<Vec3> = (0..49).map(|i| Vec3::new((i % 7) as f32 * 2.0 - 6.0 + shift, 0.5, (i / 7) as f32 * 2.0 - 6.0 + shift)).collect();
        let lights: Vec<_> = spots.iter().map(|p| ("pointLight", json!({"color": [1, 1, 1], "intensity": 5, "range": 0.9}), p.to_array(), [0.0; 3])).collect();
        let frame = extract(&floor_scene(&lights), top_down(), OPTIONS);
        assert_eq!(frame.lights.len(), 49, "every light reaches the frame");
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        let image = gpu.read_back(&target).unwrap();
        let at = |p: Vec3| {
            let (x, y) = camera_pixel(&frame.camera, p, 128);
            brightness(image.pixel(x, y).unwrap())
        };
        for spot in &spots {
            let (under, between) = (at(spot.with_y(0.0)), at(Vec3::new(spot.x - 1.0, 0.0, spot.z - 1.0)));
            assert!(under > between + 60, "the light at {spot} lights the floor under it ({under}), not where it was or between ({between})");
        }
    }
}

/// A lighting asset and the one image it names as its sky.
struct SkyAssets(Arc<bayleaf_scene::lighting::Lighting>, Arc<bayleaf_assets::Image>);

impl bayleaf_render::AssetSource for SkyAssets {
    fn material(&mut self, _: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        None
    }
    fn image(&mut self, path: &str) -> Option<Arc<bayleaf_assets::Image>> {
        (path == self.0.sky_image).then(|| Arc::clone(&self.1))
    }
    fn model(&mut self, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn lighting(&mut self, _: &str) -> Option<Arc<bayleaf_scene::lighting::Lighting>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn an_image_of_the_surroundings_is_the_sky_lights_shapes_from_its_bright_side_and_is_mirrored() {
    let Some(gpu) = gpu() else { return };
    // A panorama with light brighter than 1: red to the right (+X), blue to the left.
    let (w, h) = (64u32, 32u32);
    let mut light = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let d = bayleaf_render::sky_light::direction((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let c = if d.x > 0.0 { [1.2, 0.02, 0.02] } else { [0.02, 0.02, 1.2] };
            light.extend([c[0], c[1], c[2], 1.0].map(|v: f32| half::f16::from_f32(v).to_bits()));
        }
    }
    let image = Arc::new(bayleaf_assets::Image { light: Some(light.into()), ..bayleaf_assets::Image::new(7, w, h, vec![255; (w * h * 4) as usize]) });
    let render = |turn: f32, metallic: f32, roughness: f32| {
        let mut scene = Scene::new();
        let ball = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
        scene.set_component(ball, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": metallic, "roughness": roughness})).unwrap();
        let mut settings = scene.settings().clone();
        settings.lighting = "around.blight".to_owned();
        scene.set_settings(settings).unwrap();
        let mut lighting = bayleaf_scene::lighting::Lighting { sky_image: "around.exr".to_owned(), sky_turn: turn, ..Default::default() };
        lighting.sun.enabled = false;
        let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
        let mut frame = extract_with(&scene, camera, OPTIONS, &mut SkyAssets(Arc::new(lighting), Arc::clone(&image)));
        assert!(frame.sky_image.is_some(), "the lighting's image reaches the frame");
        frame.lights.clear();
        gpu.render(&frame, 64, 64).unwrap()
    };
    let red = |p: [u8; 4]| i32::from(p[0]) - i32::from(p[2]);
    let matte = render(0.0, 0.0, 1.0);
    let (right, left) = (matte.pixel(40, 32).unwrap(), matte.pixel(24, 32).unwrap());
    assert!(red(right) > 60 && red(left) < -60, "a matte ball is red where it faces the red side, blue where it faces the blue: {right:?} {left:?}");
    let (sky_right, sky_left) = (matte.pixel(60, 4).unwrap(), matte.pixel(3, 4).unwrap());
    assert!(red(sky_right) > 60 && red(sky_left) < -60, "the image is the sky: {sky_right:?} {sky_left:?}");
    let turned = render(180.0, 0.0, 1.0);
    let (right, left) = (turned.pixel(40, 32).unwrap(), turned.pixel(24, 32).unwrap());
    assert!(red(right) < -60 && red(left) > 60, "turned half way round, the sides swap: {right:?} {left:?}");
    let mirror = render(0.0, 1.0, 0.05);
    let (right, left) = (mirror.pixel(38, 32).unwrap(), mirror.pixel(26, 32).unwrap());
    assert!(red(right) > 60 && red(left) < -60, "a mirror ball reflects each side where it turns to it: {right:?} {left:?}");
}

#[test]
fn baked_light_darkens_a_ball_under_a_roof_that_the_even_sky_light_leaves_bright() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let ball = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    scene.set_component(ball, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1})).unwrap();
    // A wide roof just over the ball, facing both ways, under a bright sky and no lights.
    for (y, flip) in [(0.8, 1.0), (0.801, -1.0)] {
        let roof = mesh(&mut scene, "plane", [0.0, y, 0.0]);
        scene.set_component(roof, "transform", json!({"position": [0, y, 0], "rotation": [0, 0, 0], "scale": [30, flip, 30]})).unwrap();
    }
    let env = json!({"skyColor": [1, 1, 1], "horizonColor": [1, 1, 1], "groundColor": [0, 0, 0], "ambient": 2, "showSky": false});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 40.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    frame.lights.clear();
    let top = camera_pixel(&frame.camera, Vec3::new(0.0, 0.42, 0.25), 64);
    let even = gpu.render(&frame, 64, 64).unwrap();
    // The light baked in a box around the ball.
    let to_frame = bayleaf_render::bake::box_to(frame.camera.relative(bayleaf_core::math::DMat4::IDENTITY), [4.0, 1.4, 4.0]);
    let settings = bayleaf_render::bake::BakeSettings { counts: [4, 3, 4], bounces: 1, rays: 128, light_map_detail: 0.0 };
    let baked = Arc::new(bayleaf_render::bake::bake(&frame, to_frame, settings));
    frame.baked_lights = vec![bayleaf_render::BakedLightItem { to_box: to_frame.inverse(), baked }];
    let roofed = gpu.render(&frame, 64, 64).unwrap();
    let (even, roofed) = (brightness(even.pixel(top.0, top.1).unwrap()), brightness(roofed.pixel(top.0, top.1).unwrap()));
    assert!(even > roofed + 80, "the even light lights the ball's top ({even}); the baked light knows the roof hides the sky ({roofed})");
}

/// A ball under a bright sky and no lights, seen from close by, with `material`: closed in a box of
/// six slabs whose Baked Light Area knows they keep the sky out, or alone in the open. The
/// brightness of the ball's middle.
fn ball_in_a_box(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>, closed: bool) -> u32 {
    let mut scene = Scene::new();
    let ball = mesh(&mut scene, "sphere", [0.0, 0.0, 0.0]);
    scene
        .set_component(ball, "mesh", json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "m.bmaterial"}))
        .unwrap();
    if closed {
        for axis in 0..3 {
            for side in [-1.6, 1.6] {
                let (mut at, mut scale) = ([0.0; 3], [3.4; 3]);
                at[axis] = side;
                scale[axis] = 0.2;
                let slab = mesh(&mut scene, "cube", at);
                scene.set_component(slab, "transform", json!({"position": at, "rotation": [0, 0, 0], "scale": scale})).unwrap();
            }
        }
    }
    let env = json!({"skyColor": [1, 1, 1], "horizonColor": [1, 1, 1], "groundColor": [1, 1, 1], "ambient": 2, "showSky": false});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.3, 1.3), Vec3::ZERO, 60.0, 1.0);
    let mut frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
    frame.lights.clear();
    if closed {
        let to_frame = bayleaf_render::bake::box_to(frame.camera.relative(bayleaf_core::math::DMat4::IDENTITY), [3.0, 3.0, 3.0]);
        let settings = bayleaf_render::bake::BakeSettings { counts: [3, 3, 3], bounces: 1, rays: 128, light_map_detail: 0.0 };
        let baked = Arc::new(bayleaf_render::bake::bake(&frame, to_frame, settings));
        frame.baked_lights = vec![bayleaf_render::BakedLightItem { to_box: to_frame.inverse(), baked }];
    }
    let middle = camera_pixel(&frame.camera, Vec3::new(0.0, 0.0, 0.5), 64);
    brightness(gpu.render(&frame, 64, 64).unwrap().pixel(middle.0, middle.1).unwrap())
}

#[test]
fn ambient_light_is_dark_inside_a_closed_baked_box_and_bright_in_the_open() {
    let Some(gpu) = gpu() else { return };
    let ambient = Arc::new(compile(&showing_light("ambientLight", "color", 0.5).0).unwrap_or_else(|p| panic!("{p:?}")));
    let (open, closed) = (ball_in_a_box(&gpu, Arc::clone(&ambient), false), ball_in_a_box(&gpu, ambient, true));
    assert!(open > closed + 120, "the sky's light in the open ({open}), the box's baked dark inside it ({closed})");
    // A fixed shade, which Ambient Light replaces, is as bright in both.
    let (fixed, _, _) = showing_light("objectColor", "color", 0.5);
    let fixed = Arc::new(compile(&fixed).unwrap());
    let (open, closed) = (ball_in_a_box(&gpu, Arc::clone(&fixed), false), ball_in_a_box(&gpu, fixed, true));
    assert!(open.abs_diff(closed) < 30, "a fixed shade ignores the box: {open} and {closed}");
}

/// A cube standing on a floor under an even sky and no lights, both drawn with `material`, seen
/// from in front and above: the brightness of the floor at the cube's foot, without ambient
/// occlusion and with it.
fn floor_at_a_cube_s_foot(gpu: &HeadlessGpu, material: Arc<bayleaf_render::CompiledMaterial>) -> (u32, u32) {
    let mut scene = Scene::new();
    let floor = mesh(&mut scene, "plane", [0.0; 3]);
    let shade = json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "m.bmaterial"});
    scene.set_component(floor, "mesh", shade).unwrap();
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [8, 1, 8]})).unwrap();
    let cube = mesh(&mut scene, "cube", [0.0, 0.5, 0.0]);
    scene
        .set_component(cube, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "m.bmaterial"}))
        .unwrap();
    let env = json!({"skyColor": [1, 1, 1], "horizonColor": [1, 1, 1], "groundColor": [1, 1, 1], "ambient": 1, "showSky": false});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 2.0, 2.6), Vec3::new(0.0, 0.3, 0.0), 60.0, 1.0);
    let mut frame = extract_with(&scene, camera, OPTIONS, &mut Materials(Some("m.bmaterial"), material));
    frame.lights.clear();
    let foot = camera_pixel(&frame.camera, Vec3::new(0.0, 0.0, 0.55), 64);
    let plain = brightness(gpu.render(&frame, 64, 64).unwrap().pixel(foot.0, foot.1).unwrap());
    frame.post.occlusion = 1.0;
    frame.post.occlusion_radius = 0.6;
    let occluded = brightness(gpu.render(&frame, 64, 64).unwrap().pixel(foot.0, foot.1).unwrap());
    (plain, occluded)
}

#[test]
fn ambient_occlusion_darkens_the_ambient_light_node_as_it_darkens_the_engine_s_light_from_around() {
    let Some(gpu) = gpu() else { return };
    let ambient = Arc::new(compile(&showing_light("ambientLight", "color", 0.5).0).unwrap_or_else(|p| panic!("{p:?}")));
    let (plain, occluded) = floor_at_a_cube_s_foot(&gpu, ambient);
    assert!(occluded + 30 < plain, "occlusion darkens the Ambient Light at the cube's foot: {plain} without, {occluded} with");
    // The engine's own shading darkens there too, by much the same.
    let standard = Arc::new(compile(&Graph::new(&CATALOG)).unwrap());
    let (lit, lit_occluded) = floor_at_a_cube_s_foot(&gpu, standard);
    assert!(lit_occluded + 30 < lit, "the standard shading darkens there: {lit} and {lit_occluded}");
    // A fixed shade, which no light from around gives, stays.
    let fixed = Arc::new(compile(&showing_light("objectColor", "color", 0.5).0).unwrap());
    let (plain, occluded) = floor_at_a_cube_s_foot(&gpu, fixed);
    assert!(plain.abs_diff(occluded) < 6, "occlusion leaves a fixed shade: {plain} and {occluded}");
}

#[test]
fn a_decal_colours_the_floor_inside_its_box_only_and_takes_the_light_where_it_lies() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let floor = mesh(&mut scene, "plane", [0.0; 3]);
    scene.set_component(floor, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.9, 0.9, 0.9, 1], "metallic": 0, "roughness": 1})).unwrap();
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [10, 1, 10]})).unwrap();
    // A red decal 2 by 2, cast straight down from just above the floor.
    let decal = json!({"color": [1, 0, 0, 1], "size": [2, 2, 1], "roughness": 1});
    object(&mut scene, "decal", decal, [-1.5, 0.3, 0.0], [-90.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 6.0, 0.01), Vec3::ZERO, 60.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    let (inside, outside) = (camera_pixel(&frame.camera, Vec3::new(-1.5, 0.0, 0.0), 64), camera_pixel(&frame.camera, Vec3::new(1.5, 0.0, 0.0), 64));
    let lit = gpu.render(&frame, 64, 64).unwrap();
    let wide = |p: [u8; 4]| p.map(u32::from);
    let (red, bare) = (wide(lit.pixel(inside.0, inside.1).unwrap()), wide(lit.pixel(outside.0, outside.1).unwrap()));
    assert!(red[0] > red[1] + 60 && red[0] > red[2] + 60, "red where the decal lies: {red:?}");
    assert!(bare[0].abs_diff(bare[1]) < 20, "the floor beside it is bare: {bare:?}");
    // With the light dimmed, so is the decal.
    for light in &mut frame.lights {
        light.radiance *= 0.2;
    }
    let dim = wide(gpu.render(&frame, 64, 64).unwrap().pixel(inside.0, inside.1).unwrap());
    assert!(dim[0] + 40 < red[0], "the decal is lit like the floor: {dim:?} against {red:?}");
}

#[test]
fn particles_on_the_gpu_are_drawn_where_their_motion_takes_them_while_they_live() {
    use bayleaf_render::particle_system::{GpuParticle, Motion, OVER_LIFE_STEPS, ParticleRing, ParticleSystem};
    let Some(gpu) = gpu() else { return };
    let scene = Scene::new();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 60.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    let start = |position: [f32; 3], velocity: [f32; 3], life: f32| GpuParticle { position, born: 0.0, velocity, life, rotation: 0.0, spin: 0.0 };
    // One that has moved from the left a unit to the right; one at the right whose life is over.
    let mut ring = ParticleRing { slots: vec![GpuParticle::EMPTY; 4], started: 2 };
    ring.slots[0] = start([-2.5, 0.0, 0.0], [1.0, 0.0, 0.0], 5.0);
    ring.slots[1] = start([1.5, 0.0, 0.0], [0.0, 0.0, 0.0], 0.5);
    let mut over_life = vec![[1.0, 0.0, 0.0, 1.0]; OVER_LIFE_STEPS];
    over_life.extend(vec![[0.8, 0.0, 0.0, 0.0]; OVER_LIFE_STEPS]);
    let mut system = ParticleSystem {
        key: 1,
        ring: Arc::new(ring),
        model: bayleaf_core::math::Mat4::from_translation(-frame.camera.origin.as_vec3()),
        time: 1.0,
        motion: Motion { pull: Vec3::ZERO, drag: 0.0 },
        over_life: Arc::new(over_life),
        over_life_key: 1,
        image: Arc::new(bayleaf_render::assets::Image::new(1, 1, 1, vec![255; 4])),
        frames: [1, 1],
        additive: false,
        stretched: false,
    };
    frame.particle_systems.push(system.clone());
    let red = |p: [u8; 4]| u32::from(p[0]) > u32::from(p[1]) + 80 && u32::from(p[0]) > u32::from(p[2]) + 80;
    let at = |image: &bayleaf_render::Image, point: Vec3| {
        let (x, y) = camera_pixel(&frame.camera, point, 64);
        image.pixel(x, y).unwrap()
    };
    // One renderer for both frames, so the second writes only the new particle.
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    let first = gpu.read_back(&target).unwrap();
    assert!(red(at(&first, Vec3::new(-1.5, 0.0, 0.0))), "the moving one is where it got to: {:?}", at(&first, Vec3::new(-1.5, 0.0, 0.0)));
    assert!(!red(at(&first, Vec3::new(-2.5, 0.0, 0.0))), "and no longer where it started");
    assert!(!red(at(&first, Vec3::new(1.5, 0.0, 0.0))), "the one whose life is over is not drawn");
    // A particle started later is written to the GPU and drawn too.
    let mut ring = (*system.ring).clone();
    ring.slots[2] = start([0.0, 1.5, 0.0], [0.0, 0.0, 0.0], 5.0);
    ring.started = 3;
    system.ring = Arc::new(ring);
    frame.particle_systems = vec![system];
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    let second = gpu.read_back(&target).unwrap();
    assert!(red(at(&second, Vec3::new(0.0, 1.5, 0.0))), "the new one shows: {:?}", at(&second, Vec3::new(0.0, 1.5, 0.0)));
    assert!(red(at(&second, Vec3::new(-1.5, 0.0, 0.0))), "and the first stays");
}

#[test]
fn a_large_image_keeps_on_the_gpu_only_the_sizes_the_camera_needs() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let floor = mesh(&mut scene, "plane", [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [16, 1, 16]})).unwrap();
    // Black and white a pixel each: grey in every smaller size, so only the full size shows it.
    let side = 2048u32;
    let pixels = (0..side * side).flat_map(|i| if (i % side + i / side).is_multiple_of(2) { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    let checker = Arc::new(bayleaf_render::assets::Image::new(77, side, side, pixels));
    let frame_from = |height: f32| {
        let mut frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, height, 0.01), Vec3::ZERO, 60.0, 1.0), OPTIONS);
        for item in &mut frame.items {
            item.textures = vec![Some(checker.clone())];
            item.unlit = true;
            item.color = Vec4::ONE;
        }
        frame
    };
    let (far, near) = (frame_from(200.0), frame_from(0.1));
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let full = u64::from(side * side * 4);
    renderer.render(&gpu.device, &gpu.queue, &target, &far);
    let far_bytes = renderer.stats().image_bytes;
    assert!(far_bytes < full / 8, "far away, a small size of it is enough: {far_bytes} bytes");
    // Near, the finer sizes come a step a frame, until the full one shows each pixel.
    for _ in 0..6 {
        renderer.render(&gpu.device, &gpu.queue, &target, &near);
    }
    let near_bytes = renderer.stats().image_bytes;
    assert!(near_bytes >= full, "near, the full size is on the GPU: {near_bytes} bytes");
    let spread = |picture: &bayleaf_render::Image| {
        let levels: Vec<u32> = (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).map(|(x, y)| brightness(picture.pixel(x, y).unwrap())).collect();
        levels.iter().max().unwrap() - levels.iter().min().unwrap()
    };
    let shown = spread(&gpu.read_back(&target).unwrap());
    assert!(shown > 400, "the pixels of the full size show, black and white: spread {shown}");
    // A single picture (a render to a file) starts with the size it needs.
    let once = spread(&gpu.render(&near, 64, 64).unwrap());
    assert!(once > 400, "a single picture near shows the full size: spread {once}");
    // Far again for a while, the finer sizes are let go.
    for _ in 0..=bayleaf_render::image_stream::KEEP_FRAMES + 2 {
        renderer.render(&gpu.device, &gpu.queue, &target, &far);
    }
    let after = renderer.stats().image_bytes;
    assert!(after < near_bytes / 8, "the sizes no longer needed are let go: {after} bytes");
}

#[test]
fn still_shapes_draw_merged_in_fewer_calls_and_look_the_same() {
    let Some(gpu) = gpu() else { return };
    let scene_with = |still: bool| {
        let mut scene = Scene::new();
        for i in 0..9u8 {
            let (x, z) = (10.0 + f32::from(i % 3) * 1.5, f32::from(i / 3) * 1.5 - 1.5);
            let shape = ["cube", "sphere", "plane"][usize::from(i % 3)];
            let id = mesh(&mut scene, shape, [x, 0.0, z]);
            let value = json!({"model": bayleaf_scene::components::Shape::named(shape).unwrap().model(), "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "still": still});
            scene.set_component(id, "mesh", value).unwrap();
            scene.set_component(id, "transform", json!({"position": [x, 0.0, z], "rotation": [0, 20.0 * f32::from(i), 0], "scale": [1, 1, 1]})).unwrap();
        }
        object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-50.0, 30.0, 0.0]);
        scene
    };
    let camera = CameraView::look_at(Vec3::new(11.5, 5.0, 6.0), Vec3::new(11.5, 0.0, 0.0), 50.0, 1.0);
    let draw = |still: bool| {
        let frame = extract(&scene_with(still), camera, OPTIONS);
        let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
        let target = bayleaf_render::RenderTarget::new(&gpu.device, 96, 96);
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        (gpu.read_back(&target).unwrap(), renderer.stats().draw_calls)
    };
    let ((apart, apart_calls), (merged, merged_calls)) = (draw(false), draw(true));
    assert!(merged_calls < apart_calls, "merged in fewer calls: {merged_calls} against {apart_calls}");
    let differing = (0..96)
        .flat_map(|y| (0..96).map(move |x| (x, y)))
        .filter(|(x, y)| brightness(apart.pixel(*x, *y).unwrap()).abs_diff(brightness(merged.pixel(*x, *y).unwrap())) > 24)
        .count();
    assert!(differing < 96 * 96 / 100, "the same picture: {differing} pixels differ");
    let lit = (0..96).flat_map(|y| (0..96).map(move |x| (x, y))).filter(|(x, y)| brightness(merged.pixel(*x, *y).unwrap()) > 150).count();
    assert!(lit > 96 * 96 / 10, "the shapes are drawn: {lit} bright pixels");
}

#[test]
fn a_sprite_s_material_works_out_its_colour_and_sprites_sharing_one_draw_in_one_call() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("sprite-material");
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, 50.0, 1.0);
    // Green, whatever the sprite's image.
    let mut green = Graph::new(&CATALOG);
    let out = green.nodes[0].id;
    green.set_value(&CATALOG, out, "baseColor", json!([0, 1, 0])).unwrap();
    std::fs::write(dir.join("green.bmaterial"), green.to_json()).unwrap();
    // The sprite's own colour times its image, read through Object Color.
    let mut own = Graph::new(&CATALOG);
    let out = own.nodes[0].id;
    let color = own.add_node(&CATALOG, "objectColor", [0.0, 0.0]).unwrap();
    link(&mut own, color, "color", out, "baseColor");
    std::fs::write(dir.join("own.bmaterial"), own.to_json()).unwrap();
    let sprite = |material: &str| json!({"color": [1, 1, 1, 1], "size": [2, 2], "image": "stripes.png", "material": material});

    let mut scene = Scene::new();
    object(&mut scene, "sprite", sprite("green.bmaterial"), [0.0; 3], [0.0; 3]);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let [r, g, b, _] = image.pixel(14, 32).unwrap();
    assert!(g > 200 && r < 60 && b < 60, "the material's green, not the image's red: {r} {g} {b}");

    let mut scene = Scene::new();
    object(&mut scene, "sprite", sprite("own.bmaterial"), [0.0; 3], [0.0; 3]);
    let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let [lr, _, lb, _] = image.pixel(14, 32).unwrap();
    let [rr, _, rb, _] = image.pixel(50, 32).unwrap();
    assert!(lr > 200 && lb < 60 && rb > 200 && rr < 60, "the image shows through Object Color: left {lr},{lb} right {rr},{rb}");

    // Sprites sharing a material draw together: three take the calls one takes.
    let calls = |count: u8| {
        let mut scene = Scene::new();
        for i in 0..count {
            object(&mut scene, "sprite", sprite("green.bmaterial"), [f32::from(i) * 0.2 - 0.2, 0.0, 0.0], [0.0; 3]);
        }
        let frame = frame_with_files(&scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
        let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        renderer.stats().draw_calls
    };
    assert_eq!(calls(3), calls(1), "one instanced call for the sprites of one material");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn every_material_node_works_in_the_sprite_shader() {
    let Some(gpu) = gpu() else { return };
    let material = Arc::new(compile(&every_node_material()).unwrap());
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [2, 2], "material": "every.bmaterial"}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    // Given straight to the path: read from a file, a material with light nodes is left out of
    // sprites, but its shader must still be one the GPU takes.
    let mut frame = extract(&scene, camera, OPTIONS);
    let item = frame.items.iter_mut().find(|i| i.sprite.is_some()).unwrap();
    item.material = Some(Arc::clone(&material));
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 32, 32);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    assert!(!renderer.refused(&material), "{:?}", renderer.material_error());
}

#[test]
fn a_text_label_draws_its_letters_and_an_outline_widens_them() {
    let Some(gpu) = gpu() else { return };
    let Some(fonts) = std::env::var_os("CRAFT_FONTS_DIR").filter(|d| !d.is_empty()) else {
        eprintln!("skipped: set CRAFT_FONTS_DIR to a craft-fonts checkout to draw text");
        return;
    };
    let face = std::path::PathBuf::from(fonts).join("fonts/source-sans-3/SourceSans3-Regular.ttf");
    if !face.is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("bayleaf-render-text-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&face, dir.join("Body.ttf")).unwrap();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let lit = |outline: f32| {
        let mut scene = Scene::new();
        let label = json!({"text": "HI", "size": 1.2, "color": [1, 1, 1, 1], "font": "Body.ttf", "outline": outline, "outlineColor": [1, 0, 0, 1]});
        object(&mut scene, "textLabel", label, [0.0; 3], [0.0; 3]);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        let (mut white, mut red) = (0, 0);
        for y in 0..64 {
            for x in 0..64 {
                let [r, g, b, _] = image.pixel(x, y).unwrap();
                if r > 200 && g > 200 && b > 200 {
                    white += 1;
                } else if r > 150 && g < 80 && b < 80 {
                    red += 1;
                }
            }
        }
        (white, red)
    };
    let (white, red) = lit(0.0);
    assert!(white > 20 && red == 0, "the letters, in their colour: {white} white, {red} red");
    let (_, outlined) = lit(0.08);
    assert!(outlined > 10, "an outline round them: {outlined} red pixels");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn shapes_behind_a_wall_are_left_out_and_the_picture_stays_the_same() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    // A floor, a wall across the middle, boxes of many colours behind it and two beside it.
    let floor = mesh(&mut scene, "plane", [0.0, -1.0, 0.0]);
    scene.set_component(floor, "transform", json!({"position": [0, -1, 0], "rotation": [0, 0, 0], "scale": [40, 1, 40]})).unwrap();
    let wall = mesh(&mut scene, "cube", [0.0, 1.0, 0.0]);
    scene.set_component(wall, "transform", json!({"position": [0, 1, 0], "rotation": [0, 20, 0], "scale": [8, 4, 0.5]})).unwrap();
    for i in 0..12 {
        let colour = [(i % 3) as f32 * 0.4 + 0.1, (i % 4) as f32 * 0.25, 0.9 - (i % 5) as f32 * 0.2, 1.0];
        let at = [(i % 4) as f32 * 1.2 - 1.8, (i / 4) as f32 * 0.8, -2.0 - (i % 3) as f32];
        object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": colour, "metallic": 0, "roughness": 0.5}), at, [0.0, i as f32 * 15.0, 0.0]);
    }
    mesh(&mut scene, "cube", [6.5, 0.0, -2.0]);
    mesh(&mut scene, "sphere", [-6.5, 0.0, -2.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-50.0, 160.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(1.0, 1.5, 9.0), Vec3::new(0.0, 0.5, 0.0), 60.0, 1.5);
    let render = |hide: bool| {
        let mut frame = extract(&scene, camera, OPTIONS);
        frame.hide_covered = hide;
        gpu.render_counted(&frame, 96, 64, 1).unwrap()
    };
    let (shown, all) = render(false);
    let (hid, some) = render(true);
    assert_eq!(all.hidden, 0, "with hiding off nothing is hidden");
    assert!(some.hidden >= 8, "most boxes behind the wall are left out: {}", some.hidden);
    assert!(some.triangles < all.triangles, "fewer triangles are drawn: {} against {}", some.triangles, all.triangles);
    assert!(hid.pixels == shown.pixels, "and the picture is the same: nothing that shows was left out");
}

#[test]
fn see_through_still_shapes_draw_merged_in_fewer_calls_and_look_the_same_from_any_side() {
    let Some(gpu) = gpu() else { return };
    let scene_with = |still: bool| {
        let mut scene = Scene::new();
        mesh(&mut scene, "cube", [11.5, -0.5, 0.0]);
        for i in 0..6u8 {
            let (x, z) = (10.0 + f32::from(i % 3) * 1.5, f32::from(i / 3) * 1.5 - 0.75);
            let id = mesh(&mut scene, "cube", [x, 0.6, z]);
            let value = json!({"model": "shapes/Cube.glb", "color": [0.3, 0.6, 1.0, 0.45], "metallic": 0, "roughness": 0.5, "still": still});
            scene.set_component(id, "mesh", value).unwrap();
        }
        object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-50.0, 30.0, 0.0]);
        scene
    };
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let mut apart_renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 96, 96);
    let (merged_scene, apart_scene) = (scene_with(true), scene_with(false));
    let mut bytes = Vec::new();
    for eye in [Vec3::new(11.5, 4.0, 7.0), Vec3::new(11.5, 4.0, -7.0), Vec3::new(18.0, 3.0, 0.5), Vec3::new(11.5, 4.0, 7.0)] {
        let camera = CameraView::look_at(eye, Vec3::new(11.5, 0.3, 0.0), 50.0, 1.0);
        let draw = |renderer: &mut bayleaf_render::Renderer, scene: &Scene| {
            renderer.render(&gpu.device, &gpu.queue, &target, &extract(scene, camera, OPTIONS));
            (gpu.read_back(&target).unwrap(), renderer.stats())
        };
        let (apart, apart_stats) = draw(&mut apart_renderer, &apart_scene);
        let (merged, merged_stats) = draw(&mut renderer, &merged_scene);
        assert!(merged_stats.draw_calls < apart_stats.draw_calls, "merged in fewer calls from {eye}");
        let differing = (0..96)
            .flat_map(|y| (0..96).map(move |x| (x, y)))
            .filter(|(x, y)| brightness(apart.pixel(*x, *y).unwrap()).abs_diff(brightness(merged.pixel(*x, *y).unwrap())) > 24)
            .count();
        assert!(differing < 96 * 96 / 100, "the same picture from {eye}: {differing} pixels differ");
        bytes.push(merged_stats.mesh_bytes);
    }
    assert!(bytes[3] <= bytes[0], "meshes joined in another order are let go: {bytes:?}");
}

#[test]
fn two_levels_of_detail_fading_into_each_other_leave_no_holes_between_them() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let id = mesh(&mut scene, "cube", [0.0; 3]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-50.0, 30.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(1.5, 1.5, 3.0), Vec3::ZERO, 50.0, 1.0);
    let whole = extract(&scene, camera, OPTIONS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let draw = |frame: &bayleaf_render::Frame| {
        let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
        renderer.render(&gpu.device, &gpu.queue, &target, frame);
        let image = gpu.read_back(&target).unwrap();
        (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).map(|(x, y)| brightness(image.pixel(x, y).unwrap())).collect::<Vec<_>>()
    };
    // The same cube as both levels, 0.4 of the way through the switch.
    let mut fading = whole.clone();
    let cube = fading.items.iter().position(|i| i.object == id).unwrap();
    let mut leaving = fading.items[cube].clone();
    fading.items[cube].fade = Some(bayleaf_render::detail_fade(0.4, true));
    leaving.fade = Some(bayleaf_render::detail_fade(0.4, false));
    let mut alone = fading.clone();
    fading.items.push(leaving);
    let (before, during, half) = (draw(&whole), draw(&fading), draw(&alone.clone()));
    let differing = before.iter().zip(&during).filter(|(a, b)| a.abs_diff(**b) > 12).count();
    assert!(differing < 64 * 64 / 200, "together they draw the cube whole: {differing} pixels differ");
    let lost = before.iter().zip(&half).filter(|(a, b)| a.abs_diff(**b) > 12).count();
    assert!(lost > 64 * 64 / 20, "the level fading in alone leaves pixels out: {lost} differ");
    alone.items[cube].fade = Some(bayleaf_render::detail_fade(0.4, false));
    let other = draw(&alone);
    let both_lost = half.iter().zip(&other).zip(&before).filter(|((a, b), c)| a.abs_diff(**c) > 12 && b.abs_diff(**c) > 12).count();
    assert!(both_lost < 64 * 64 / 200, "a pixel one leaves out the other keeps: {both_lost} lost by both");
}

#[test]
fn blended_particles_on_the_gpu_draw_the_nearer_over_the_farther_whatever_order_they_started_in() {
    use bayleaf_render::particle_system::{GpuParticle, Motion, OVER_LIFE_STEPS, ParticleRing, ParticleSystem};
    let Some(gpu) = gpu() else { return };
    let scene = Scene::new();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 60.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    // Blue early in a life, red late: the near one started first (old, red), the far one
    // later (young, blue), so in the order they started the far one would cover the near.
    let start = |z: f32, born: f32| GpuParticle { position: [0.0, 0.0, z], born, velocity: [0.0; 3], life: 10.0, rotation: 0.0, spin: 0.0 };
    let mut ring = ParticleRing { slots: vec![GpuParticle::EMPTY; 4], started: 2 };
    ring.slots[0] = start(1.0, 0.0);
    ring.slots[1] = start(-1.0, 8.0);
    let mut over_life: Vec<[f32; 4]> =
        (0..OVER_LIFE_STEPS).map(|i| if i < OVER_LIFE_STEPS / 2 { [0.0, 0.0, 1.0, 1.0] } else { [1.0, 0.0, 0.0, 1.0] }).collect();
    over_life.extend(vec![[1.5, 0.0, 0.0, 0.0]; OVER_LIFE_STEPS]);
    frame.particle_systems.push(ParticleSystem {
        key: 1,
        ring: Arc::new(ring),
        model: bayleaf_core::math::Mat4::from_translation(-frame.camera.origin.as_vec3()),
        time: 9.0,
        motion: Motion { pull: Vec3::ZERO, drag: 0.0 },
        over_life: Arc::new(over_life),
        over_life_key: 1,
        image: Arc::new(bayleaf_render::assets::Image::new(1, 1, 1, vec![255; 4])),
        frames: [1, 1],
        additive: false,
        stretched: false,
    });
    let image = gpu.render(&frame, 64, 64).unwrap();
    let middle = image.pixel(32, 32).unwrap().map(u32::from);
    assert!(middle[0] > middle[2] + 80, "the near (red) one is over the far (blue) one: {middle:?}");
}

#[test]
fn two_baked_areas_side_by_side_each_light_their_half_and_blend_where_they_meet() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let floor = mesh(&mut scene, "plane", [0.0; 3]);
    scene.set_component(floor, "mesh", json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1})).unwrap();
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [8, 1, 4]})).unwrap();
    let camera = CameraView::look_at(Vec3::new(0.0, 6.0, 0.01), Vec3::ZERO, 60.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    frame.lights.clear();
    frame.sky_image = None;
    frame.ambient = Vec3::splat(0.6);
    frame.ambient_ground = Vec3::splat(0.6);
    // Even light of `level` a matte surface gives back, whichever way it faces.
    let even = |level: f32| {
        let mut light = Vec::new();
        for _ in 0..2 * 2 * 2 {
            for _ in 0..3 {
                light.extend([level / 0.282_095, 0.0, 0.0, 0.0]);
            }
        }
        Arc::new(bayleaf_scene::baked::BakedLight { counts: [2, 2, 2], light, light_map: None })
    };
    // As bright as the even light on the left, dark on the right, touching at x = 0.
    let area = |x: f64, level: f32| bayleaf_render::BakedLightItem {
        to_box: bayleaf_render::bake::box_to(frame.camera.relative(bayleaf_core::math::DMat4::from_translation(DVec3::new(x, 0.0, 0.0))), [3.0, 2.0, 3.0])
            .inverse(),
        baked: even(level),
    };
    frame.baked_lights = vec![area(-1.5, 0.6), area(1.5, 0.0)];
    let image = gpu.render(&frame, 64, 64).unwrap();
    let at = |x: f32| {
        let (px, py) = camera_pixel(&frame.camera, Vec3::new(x, 0.0, 0.0), 64);
        brightness(image.pixel(px, py).unwrap())
    };
    let (left, seam, right) = (at(-1.5), at(0.0), at(1.5));
    assert!(left > seam + 30 && seam > right + 30, "bright on the left, dark on the right, between where they meet: {left}, {seam}, {right}");
}

/// The one baked light file every Baked Light Area reads.
struct BakedAssets(Arc<bayleaf_scene::baked::BakedLight>);

impl bayleaf_render::AssetSource for BakedAssets {
    fn material(&mut self, _: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn baked_light(&mut self, _: &str) -> Option<Arc<bayleaf_scene::baked::BakedLight>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn a_light_map_draws_a_roofs_shadow_on_a_still_floor_that_the_points_alone_blur_away() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let floor = mesh(&mut scene, "plane", [0.0; 3]);
    scene.set_component(floor, "mesh", json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "still": true})).unwrap();
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [8, 1, 8]})).unwrap();
    // A small roof low over the floor's middle, and the sky's even light all around above.
    let roof = mesh(&mut scene, "cube", [0.0, 0.6, 0.0]);
    scene.set_component(roof, "transform", json!({"position": [0, 0.6, 0], "rotation": [0, 0, 0], "scale": [2, 0.2, 2]})).unwrap();
    let env = json!({"skyColor": [1, 1, 1], "horizonColor": [1, 1, 1], "groundColor": [0, 0, 0], "ambient": 2, "showSky": false});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let area = json!({"size": [8, 2, 8], "spacing": 4, "bounces": 1, "rays": 128, "baked": "room.bbake", "lightMapDetail": 8});
    object(&mut scene, "bakedLightArea", area, [0.0, 0.5, 0.0], [0.0; 3]);
    // Seen low from the side, under the roof's edge.
    let camera = CameraView::look_at(Vec3::new(0.0, 0.3, 6.0), Vec3::ZERO, 50.0, 1.0);
    let mut plain = extract(&scene, camera, OPTIONS);
    plain.lights.clear();
    let to_frame = bayleaf_render::bake::box_to(plain.camera.relative(bayleaf_core::math::DMat4::from_translation(DVec3::new(0.0, 0.5, 0.0))), [8.0, 2.0, 8.0]);
    let settings = bayleaf_render::bake::BakeSettings { counts: [2, 1, 2], bounces: 1, rays: 128, light_map_detail: 8.0 };
    let baked = Arc::new(bayleaf_render::bake::bake(&plain, to_frame, settings));
    let mut mapped = extract_with(&scene, camera, OPTIONS, &mut BakedAssets(baked));
    mapped.lights.clear();
    assert!(mapped.items.iter().any(|i| i.object == floor && i.look.light_map == Some(0)), "the still floor draws with the area's light map");
    assert!(mapped.items.iter().all(|i| i.object != roof || i.look.light_map.is_none()), "the roof, not still, does not");
    let mut points = mapped.clone();
    for item in &mut points.items {
        item.look.light_map = None;
    }
    let (with_map, without) = (gpu.render(&mapped, 64, 64).unwrap(), gpu.render(&points, 64, 64).unwrap());
    let at = |image: &bayleaf_render::Image, point: Vec3| {
        let (x, y) = camera_pixel(&mapped.camera, point, 64);
        brightness(image.pixel(x, y).unwrap())
    };
    let (under, open) = (at(&with_map, Vec3::new(0.0, 0.0, 0.0)), at(&with_map, Vec3::new(0.0, 0.0, 3.0)));
    assert!(under + 60 < open, "under the roof darker than in the open: {under} against {open}");
    let blurred = at(&without, Vec3::ZERO);
    assert!(under + 40 < blurred, "the points alone leave it brighter there: {blurred} against {under}");
}

#[test]
fn each_drawing_mode_shows_what_it_names() {
    use bayleaf_render::DrawMode;
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    // A red cube seen face on, lit from the side by a sun.
    let cube = mesh(&mut scene, "cube", [0.0; 3]);
    scene.set_component(cube, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.9, 0.1, 0.1, 1], "metallic": 0, "roughness": 0.8})).unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-30.0, 40.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 50.0, 1.0);
    let draw = |mode: DrawMode| {
        let mut frame = extract(&scene, camera, OPTIONS);
        frame.draw_as(mode);
        gpu.render(&frame, 64, 64).unwrap()
    };
    let lit = draw(DrawMode::Lit);
    // A point on the face toward the camera, off its diagonal (where a line of the wireframe runs).
    let (x, y) = (24, 36);
    let [r, g, b, _] = lit.pixel(x, y).unwrap();
    assert!(r > g + 30 && r > b + 30, "lit, the cube is red: {r} {g} {b}");

    let [r, g, b, _] = draw(DrawMode::Lighting).pixel(x, y).unwrap();
    assert!(r.abs_diff(g) < 6 && g.abs_diff(b) < 6 && r > 20, "the light alone falls on grey: {r} {g} {b}");

    let [r, g, b, _] = draw(DrawMode::Normals).pixel(x, y).unwrap();
    assert!(b > r + 60 && b > g + 60, "a face toward the camera (+Z) shows blue: {r} {g} {b}");

    // Unlit, the cube shows its own colour, the same in the dark: no light changes it.
    let unlit = draw(DrawMode::Unlit).pixel(x, y).unwrap();
    let mut dark = extract(&scene, camera, OPTIONS);
    dark.lights.clear();
    dark.ambient = Vec3::ZERO;
    dark.ambient_ground = Vec3::ZERO;
    dark.draw_as(DrawMode::Unlit);
    assert_eq!(gpu.render(&dark, 64, 64).unwrap().pixel(x, y), Some(unlit), "unlit, light changes nothing");
    assert!(unlit[0] > 200 && unlit[1] < 120, "its own red: {unlit:?}");

    // The bare wireframe: the background inside the face, and lines along its edges and diagonals.
    let wire = draw(DrawMode::Wireframe);
    let background = lit.pixel(1, 1).unwrap();
    assert_eq!(wire.pixel(x, y), Some(background), "no surface is filled");
    let lines = (0..64 * 64).filter(|i| wire.pixel(i % 64, i / 64) != Some(background)).count();
    assert!(lines > 50 && lines < 64 * 64 / 3, "the edges show as lines: {lines} pixels");
    // Lit with wireframe: the lit picture with dark lines over it.
    let both = draw(DrawMode::LitWireframe);
    assert_eq!(both.pixel(x, y), lit.pixel(x, y), "away from the edges, as lit");
    assert_ne!(both.pixels, lit.pixels, "with lines over it");
    // Unlit keeps the material's shading under the even light: a smooth metal shows the sky it
    // reflects, not the flat colour, and the scene's lights still change nothing.
    scene.set_component(cube, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.9, 0.1, 0.1, 1], "metallic": 1, "roughness": 0.05})).unwrap();
    let mut metal = extract(&scene, camera, OPTIONS);
    // A blue sky, which the face toward the camera reflects at its horizon.
    let blue = Vec3::new(0.1, 0.3, 0.9);
    metal.sky = Some(bayleaf_render::Sky { zenith: blue, horizon: blue, ground: blue });
    metal.draw_as(DrawMode::Unlit);
    let metal_lit = gpu.render(&metal, 64, 64).unwrap().pixel(x, y).unwrap();
    metal.lights.clear();
    assert_eq!(gpu.render(&metal, 64, 64).unwrap().pixel(x, y), Some(metal_lit), "unlit metal, light changes nothing");
    // A red metal tints what it reflects: the blue sky through red is dark, the matte red bright.
    assert!(metal_lit[0] + 60 < unlit[0], "the metal reflects the sky, unlike the matte red: {metal_lit:?} against {unlit:?}");
}

/// A sprite's material turns it toward or away from 2D lights by its Normal, as a sprite's own
/// normal map does; a flat Normal takes the light a material without one takes.
#[test]
fn a_sprite_s_material_normal_turns_it_toward_or_away_from_2d_lights() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("material-normals");
    let material = |name: &str, normal: Option<[f32; 3]>| {
        let mut graph = Graph::new(&CATALOG);
        let out = graph.nodes[0].id;
        graph.set_value(&CATALOG, out, "baseColor", json!([0.4, 0.4, 0.4])).unwrap();
        if let Some(normal) = normal {
            // Through a Normal Map node, as a normal map's colour would come.
            let map = graph.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
            graph.set_value(&CATALOG, map, "color", json!(normal.map(|v| v * 0.5 + 0.5))).unwrap();
            link(&mut graph, map, "normal", out, "normal");
        }
        std::fs::write(dir.join(format!("{name}.bmaterial")), graph.to_json()).unwrap();
    };
    material("plain", None);
    material("flat", Some([0.0, 0.0, 1.0]));
    material("left", Some([-0.7, 0.0, 0.7]));
    material("right", Some([0.7, 0.0, 0.7]));
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let (x, y) = camera_pixel(&camera, camera.relative_point(DVec3::ZERO), 64);
    // A sprite 4 wide, lit by a point light off to its left.
    let shade = |name: &str| {
        let mut scene = Scene::new();
        let sprite = json!({"color": [1, 1, 1, 1], "size": [4, 2], "material": format!("{name}.bmaterial")});
        object(&mut scene, "sprite", sprite, [0.0; 3], [0.0; 3]);
        let light = json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 10, "falloff": 0.2, "angle": 60, "softness": 0.3});
        object(&mut scene, "light2d", light, [-4.0, 0.0, 0.0], [0.0; 3]);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        brightness(image.pixel(x, y).unwrap())
    };
    let (plain, flat, toward, away) = (shade("plain"), shade("flat"), shade("left"), shade("right"));
    assert!(plain > 60, "the light reaches the sprite: {plain}");
    assert!(plain.abs_diff(flat) < 8, "a flat Normal takes the light a material without one takes: {plain} {flat}");
    assert!(toward > plain + 30, "turned toward the light it takes more: {toward} {plain}");
    assert!(away + 30 < plain, "turned away it takes less: {away} {plain}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A mirror facing the camera, a red cube behind the camera that it should show, lit by a sun
/// shining toward the mirror from above, under a blue sky, with a Reflection Volume around both when `volume`
/// says so.
fn mirror_scene(volume: Option<serde_json::Value>) -> (Scene, CameraView) {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let mirror = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0.05}), [0.0; 3], [0.0; 3]);
    scene.set_component(mirror, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [3, 3, 0.2]})).unwrap();
    let red = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(red, "transform", json!({"position": [0, 0, 8], "rotation": [0, 0, 0], "scale": [6, 6, 1]})).unwrap();
    // Slanting down, so the mirror's shadow falls below the cube.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-40.0, 180.0, 0.0]);
    if let Some(volume) = volume {
        object(&mut scene, "reflectionVolume", volume, [0.0, 0.0, 3.0], [0.0; 3]);
    }
    (scene, CameraView::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 30.0, 1.0))
}

fn volume_settings(intensity: f32, update: &str) -> serde_json::Value {
    json!({"size": [20, 20, 20], "blendDistance": 1, "intensity": intensity, "resolution": 64, "update": update})
}

#[test]
fn a_mirror_inside_a_reflection_volume_shows_the_shapes_around_it_not_only_the_sky() {
    let Some(gpu) = gpu() else { return };
    let centre = |volume: Option<serde_json::Value>| {
        let (scene, camera) = mirror_scene(volume);
        let mut frame = extract(&scene, camera, OPTIONS);
        // Only the volume reflects the scene (Scene Reflections and the mirror's own pictures
        // would show the cube too).
        frame.scene_reflections = false;
        frame.object_reflections = false;
        let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
        let target = bayleaf_render::RenderTarget::new(&gpu.device, 48, 48);
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        (gpu.read_back(&target).unwrap().pixel(24, 24).unwrap(), renderer.stats().captured)
    };
    let (sky, none) = centre(None);
    assert!(sky[2] > sky[0] + 60, "without a volume the mirror shows the blue sky: {sky:?}");
    assert_eq!(none, 0, "with no volume nothing is drawn again");
    let (room, captured) = centre(Some(volume_settings(1.0, "once")));
    assert_eq!(captured, 1, "the volume drew the scene around it");
    assert!(room[0] > room[2] + 60, "inside the volume it shows the red cube behind the camera: {room:?}");
    let (dark, _) = centre(Some(volume_settings(0.0, "once")));
    assert!(u32::from(dark[0]) + 60 < u32::from(room[0]), "at no intensity the volume shows nothing: {dark:?} {room:?}");
}

#[test]
fn a_reflection_volume_whose_update_is_once_is_drawn_again_only_when_the_scene_asks() {
    let Some(gpu) = gpu() else { return };
    let (mut scene, camera) = mirror_scene(Some(volume_settings(1.0, "once")));
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 32, 32);
    let mut captured = |scene: &Scene| {
        renderer.render(&gpu.device, &gpu.queue, &target, &extract(scene, camera, OPTIONS));
        renderer.stats().captured
    };
    assert_eq!(captured(&scene), 1, "drawn the first time it is seen");
    assert_eq!(captured(&scene), 0, "not again while nothing changes");
    scene.capture_reflections(None);
    assert_eq!(captured(&scene), 1, "again when asked");
    let volume =
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.get::<bayleaf_scene::components::ReflectionVolume>(*id).is_some()).unwrap();
    scene.capture_reflections(Some(volume));
    assert_eq!(captured(&scene), 1, "again when it alone is asked");
    scene.set_component(volume, "reflectionVolume", volume_settings(1.0, "everyFrame")).unwrap();
    assert_eq!(captured(&scene), 1, "every frame when its update says so");
    assert_eq!(captured(&scene), 1, "every frame when its update says so");
}

/// The average colour of `image` over `columns` and `rows`, 0 to 255 each.
fn average(image: &bayleaf_render::Image, columns: std::ops::Range<u32>, rows: std::ops::Range<u32>) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut count = 0.0f32;
    for y in rows {
        for x in columns.clone() {
            let p = image.pixel(x, y).unwrap();
            sum += Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
            count += 1.0;
        }
    }
    sum / count.max(1.0)
}

#[test]
fn scene_reflections_are_drawn_again_once_an_edited_scene_keeps_still() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0; 3], [0.0; 3]);
    let mut frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO, 50.0, 1.0), OPTIONS);
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 32, 32);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    assert!(renderer.stats().scene_captured, "the first frame draws them at once");
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    assert!(!renderer.stats().scene_captured && !renderer.stats().scene_waiting, "an unchanged scene is not drawn again");
    // An edit, as each frame of a drag makes one: the reflections wait for the scene to keep still.
    frame.scene_version = frame.scene_version.wrapping_add(1);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    let stats = renderer.stats();
    assert!(!stats.scene_captured && stats.scene_waiting, "right after an edit they wait");
    std::thread::sleep(bayleaf_render::SCENE_REFLECTION_SETTLE * 2);
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    let stats = renderer.stats();
    assert!(stats.scene_captured && !stats.scene_waiting, "once the scene kept still they are drawn again");
    // Another size is drawn at once.
    frame.scene_reflection_size = 256;
    renderer.render(&gpu.device, &gpu.queue, &target, &frame);
    assert!(renderer.stats().scene_captured, "a new size is drawn at once");
}

#[test]
fn a_mirror_without_a_reflection_volume_shows_the_floor_behind_the_camera() {
    let Some(gpu) = gpu() else { return };
    // A mirror facing the camera on a red floor under a blue sky, with no Reflection Volume and no
    // screen reflections: what its lower half reflects is the floor behind the camera.
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.9, 0.12, 0.08, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 4], "rotation": [0, 0, 0], "scale": [24, 1, 24]})).unwrap();
    let mirror = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0; 3], [0.0; 3]);
    scene.set_component(mirror, "transform", json!({"position": [0, 1.5, 0], "rotation": [0, 0, 0], "scale": [3, 3, 0.2]})).unwrap();
    // From behind the camera, on the mirror and the floor before it.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-40.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 1.5, 6.0), Vec3::new(0.0, 1.5, 0.0), 40.0, 1.0);
    let size = 64;
    let mut frame = extract(&scene, camera, OPTIONS);
    // Scene Reflections alone (the mirror's own pictures would show the floor too).
    frame.object_reflections = false;
    let (on, stats) = gpu.render_counted(&frame, size, size, 4).unwrap();
    assert!(stats.scene_captured, "the scene's picture was drawn for its reflections");
    frame.scene_reflections = false;
    let (off, stats) = gpu.render_counted(&frame, size, size, 4).unwrap();
    assert!(!stats.scene_captured, "turned off, it is not drawn");
    // The mirror's lower half (below the camera's height), the sky above the mirror and the floor
    // in front of it.
    let (left, top) = camera_pixel(&camera, Vec3::new(-1.2, 1.3, 0.1), size);
    let (right, bottom) = camera_pixel(&camera, Vec3::new(1.2, 0.2, 0.1), size);
    let sky = average(&on, size / 2 - 4..size / 2 + 4, 0..2);
    let ground = average(&on, size / 2 - 4..size / 2 + 4, size - 2..size);
    assert!(ground.x > ground.z + 60.0 && sky.z > sky.x + 60.0, "the floor is red and the sky blue: {ground} {sky}");
    let (lower_on, lower_off) = (average(&on, left..right, top..bottom), average(&off, left..right, top..bottom));
    assert!(
        lower_on.distance(ground) < lower_on.distance(sky),
        "the mirror's lower half shows the floor behind the camera: {lower_on} (floor {ground}, sky {sky})"
    );
    assert!(lower_off.distance(sky) < lower_off.distance(ground), "without Scene Reflections it shows only the sky: {lower_off}");
}

#[test]
fn screen_reflections_show_a_shape_above_a_mirror_floor_where_the_sky_was() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor = object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0.05}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]})).unwrap();
    let cube = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(cube, "transform", json!({"position": [0, 1.5, 0], "rotation": [0, 0, 0], "scale": [2, 2, 2]})).unwrap();
    // A sun from behind the camera, on the cube's front.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-20.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 2.0, 7.0), Vec3::new(0.0, 0.5, 0.0), 50.0, 1.0);
    let mut frame = extract(&scene, camera, OPTIONS);
    // Screen reflections against the sky's reflection alone (Scene Reflections are drawn from
    // behind the cube here, where they show the sky too, a little brighter).
    frame.scene_reflections = false;
    // Where the floor mirrors the cube's front face, seen from the camera (a little above its
    // bottom edge, which the floor at z 2.2 mirrors).
    let at = camera_pixel(&frame.camera, Vec3::new(0.0, 0.0, 2.6), 64);
    let plain = gpu.render(&frame, 64, 64).unwrap();
    frame.post.reflections = 1.0;
    frame.post.reflection_distance = 20.0;
    frame.post.reflection_steps = 64;
    let reflected = gpu.render(&frame, 64, 64).unwrap();
    let (before, after) = (plain.pixel(at.0, at.1).unwrap(), reflected.pixel(at.0, at.1).unwrap());
    assert!(before[2] > before[0] + 60, "without screen reflections the floor mirrors the sky: {before:?}");
    assert!(after[0] > after[2] + 30, "with them it mirrors the red cube: {after:?}");
    // The cube itself, which is rough, stays as it was.
    let top = camera_pixel(&frame.camera, Vec3::new(0.0, 1.5, 1.0), 64);
    let (before, after) = (plain.pixel(top.0, top.1).unwrap(), reflected.pixel(top.0, top.1).unwrap());
    assert!(brightness(before).abs_diff(brightness(after)) < 12, "a rough shape is left alone: {before:?} {after:?}");
}

/// A mirror cube (metallic 1, roughness 0) turned so one face looks toward a red cube beside it, a
/// green and a blue cube about, on a grey floor under a blue sky; and a camera that sees the face
/// turned toward the red cube, and the red cube itself.
fn mirror_cube_scene() -> (Scene, CameraView) {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.5, 0.5, 0.5, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [30, 1, 30]})).unwrap();
    let mirror = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0; 3], [0.0; 3]);
    scene.set_component(mirror, "transform", json!({"position": [0, 1, 0], "rotation": [0, 45, 0], "scale": [2, 2, 2]})).unwrap();
    for (color, position) in [([1, 0, 0, 1], [3.2, 0.75, 0.0]), ([0, 1, 0, 1], [-3.2, 0.75, 0.0]), ([0, 0, 1, 1], [0.0, 0.75, -3.5])] {
        let cube = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": color, "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
        scene.set_component(cube, "transform", json!({"position": position, "rotation": [0, 0, 0], "scale": [1.5, 1.5, 1.5]})).unwrap();
    }
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-35.0, -40.0, 0.0]);
    (scene, CameraView::look_at(Vec3::new(0.0, 2.0, 9.0), Vec3::new(0.5, 0.8, 0.0), 50.0, 1.0))
}

/// The middle of the mirror cube's face turned toward the red cube (+X and +Z, the cube turned 45
/// degrees), in the world.
const MIRROR_FACE: Vec3 = Vec3::new(std::f32::consts::FRAC_1_SQRT_2, 1.0, std::f32::consts::FRAC_1_SQRT_2);

/// Screen reflections as the user's settings have them: few steps.
fn screen_reflections(frame: &mut bayleaf_render::Frame) {
    frame.post.reflections = 1.0;
    frame.post.reflection_distance = 20.0;
    frame.post.reflection_steps = 5;
}

#[test]
fn screen_reflections_show_a_neighbouring_cube_in_a_mirror_cube_s_face() {
    let Some(gpu) = gpu() else { return };
    let (scene, camera) = mirror_cube_scene();
    let mut frame = extract(&scene, camera, OPTIONS);
    // Screen reflections against Scene Reflections alone (the mirror's own pictures would show the
    // red cube too).
    frame.object_reflections = false;
    let at = camera_pixel(&frame.camera, MIRROR_FACE, 128);
    let plain = gpu.render(&frame, 128, 128).unwrap().pixel(at.0, at.1).unwrap();
    screen_reflections(&mut frame);
    let reflected = gpu.render(&frame, 128, 128).unwrap().pixel(at.0, at.1).unwrap();
    assert!(plain[0] < plain[2], "without screen reflections the face mirrors the sky and the floor: {plain:?}");
    assert!(reflected[0] > reflected[1] + 40 && reflected[0] > reflected[2] + 40, "with them it mirrors the red cube beside it: {reflected:?}");
}

/// Where the ray from `start` along `dir` meets the box from `lo` to `hi`, if it does.
fn meets_box(start: Vec3, dir: Vec3, lo: Vec3, hi: Vec3) -> bool {
    let inverse = dir.recip();
    let (a, b) = ((lo - start) * inverse, (hi - start) * inverse);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    far >= near.max(0.0)
}

/// A mirror cube (1 unit, metallic, perfectly smooth) on a grey floor under a blue sky, a red cube
/// standing behind it to the right, lit so the sides it turns to the mirror are bright;
/// and a camera in front and to the right that sees the mirror's right face (+X), in which the red
/// cube shows. No screen reflections: what the face shows is the reflections drawn with it.
fn mirror_beside_red_cube() -> (Scene, CameraView, Vec3, Vec3) {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 0.3, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.5, 0.5, 0.5, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [30, 1, 30]})).unwrap();
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0, 0.5, 0.0], [0.0; 3]);
    let (lo, hi) = (Vec3::new(1.5, 0.0, -1.7), Vec3::new(2.5, 1.0, -0.7));
    let red = (lo + hi) * 0.5;
    object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9}), red.to_array(), [0.0; 3]);
    // Travelling toward +X and down: on the red cube's side toward the mirror; and toward -Z and
    // down, on its side the mirror's nearer rays meet (the mirror's shadow falls short of it).
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 4}), [0.0; 3], [-30.0, -90.0, 0.0]);
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 4}), [0.0; 3], [-45.0, 0.0, 0.0]);
    (scene, CameraView::look_at(Vec3::new(3.0, 1.0, 3.0), Vec3::new(0.5, 0.5, 0.0), 40.0, 1.0), lo, hi)
}

#[test]
fn a_mirror_cube_shows_a_cube_beside_it_where_its_reflection_truly_is() {
    let Some(gpu) = gpu() else { return };
    let (scene, camera, lo, hi) = mirror_beside_red_cube();
    let size = 160;
    let frame = extract(&scene, camera, OPTIONS);
    let image = gpu.render(&frame, size, size).unwrap();
    let eye = Vec3::new(3.0, 1.0, 3.0);
    let room = Vec3::splat(0.12);
    let red = |p: [u8; 4]| u32::from(p[0]) > u32::from(p[1]) + 40 && u32::from(p[0]) > u32::from(p[2]) + 40;
    // Points across the mirror's +X face: where the camera's ray, mirrored there, meets the red
    // cube the face must show red; where it clearly passes it, not. (Near the cube's outline
    // either may show.)
    let (mut agree, mut hits, mut misses, mut wrong) = (0, 0, 0, Vec::new());
    for j in 0..12 {
        for k in 0..12 {
            let point = Vec3::new(0.5, 0.06 + 0.88 * j as f32 / 11.0, -0.44 + 0.88 * k as f32 / 11.0);
            let toward = (point - eye).normalize();
            let mirrored = Vec3::new(-toward.x, toward.y, toward.z);
            let (inside, outside) = (meets_box(point, mirrored, lo + room, hi - room), meets_box(point, mirrored, lo - room, hi + room));
            if inside != outside {
                continue;
            }
            let (x, y) = camera_pixel(&frame.camera, point, size);
            let shown = image.pixel(x, y).unwrap();
            if inside {
                hits += 1;
            } else {
                misses += 1;
            }
            if red(shown) == inside {
                agree += 1;
            } else {
                wrong.push((point, inside, shown));
            }
        }
    }
    assert!(hits >= 8 && misses >= 8, "the face shows both the red cube and what is beside it: {hits} {misses}");
    assert!(wrong.len() * 20 <= hits + misses, "the red cube shows where it truly is: {agree} agree, wrong at {wrong:?}");

    // Scene Reflections' picture alone, laid on the whole scene's box, put the red cube elsewhere.
    let mut boxed = frame.clone();
    boxed.object_reflections = false;
    let image = gpu.render(&boxed, size, size).unwrap();
    let boxed_wrong = (0..12)
        .flat_map(|j| (0..12).map(move |k| Vec3::new(0.5, 0.06 + 0.88 * j as f32 / 11.0, -0.44 + 0.88 * k as f32 / 11.0)))
        .filter(|point| {
            let toward = (*point - eye).normalize();
            let mirrored = Vec3::new(-toward.x, toward.y, toward.z);
            let (inside, outside) = (meets_box(*point, mirrored, lo + room, hi - room), meets_box(*point, mirrored, lo - room, hi + room));
            let (x, y) = camera_pixel(&boxed.camera, *point, size);
            inside == outside && red(image.pixel(x, y).unwrap()) != inside
        })
        .count();
    assert!(
        boxed_wrong > wrong.len() * 3 + 4,
        "without Object Reflections the box-projected picture misplaces it: {boxed_wrong} wrong, {} with them",
        wrong.len()
    );
}

#[test]
fn a_shiny_object_s_own_pictures_are_drawn_again_only_once_an_edited_scene_keeps_still() {
    let Some(gpu) = gpu() else { return };
    let (scene, camera, _, _) = mirror_beside_red_cube();
    let mut frame = extract(&scene, camera, OPTIONS);
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 32, 32);
    let mut draw = |frame: &bayleaf_render::Frame| {
        renderer.render(&gpu.device, &gpu.queue, &target, frame);
        renderer.stats()
    };
    let first = draw(&frame);
    assert!(first.objects_captured == 1 && first.object_reflections == 1, "the mirror's pictures are drawn at once: {first:?}");
    assert_eq!(draw(&frame).objects_captured, 0, "not again while nothing changes");
    frame.camera = CameraView::look_at(Vec3::new(-3.0, 1.5, 3.0), Vec3::new(0.5, 0.5, 0.0), 40.0, 1.0);
    assert_eq!(draw(&frame).objects_captured, 0, "nor when only the camera moves");
    frame.scene_version = frame.scene_version.wrapping_add(1);
    let edited = draw(&frame);
    assert!(edited.objects_captured == 0 && edited.scene_waiting, "right after an edit they wait: {edited:?}");
    std::thread::sleep(bayleaf_render::SCENE_REFLECTION_SETTLE * 2);
    assert_eq!(draw(&frame).objects_captured, 1, "once the scene kept still they are drawn again");
    frame.object_reflections = false;
    let off = draw(&frame);
    assert!(off.objects_captured == 0 && off.object_reflections == 0, "turned off, none: {off:?}");
}

/// OpenGL, and WebGL in browsers with it, gives the pictures in a pipeline's groups only 16 slots,
/// whatever the shader reads: with every effect on, each pass stays inside them, and the mirror
/// cube's face still shows the red cube beside it. A process keeps to one graphics backend (two
/// crash it), so the test runs the drawing in a process of its own.
#[test]
fn every_effect_draws_on_opengl() {
    const CHILD: &str = "BAYLEAF_OPENGL_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let this = std::env::current_exe().unwrap();
        let out = std::process::Command::new(this).args(["every_effect_draws_on_opengl", "--exact", "--nocapture"]).env(CHILD, "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "drawing on OpenGL failed:\n{said}");
        if said.contains("skipped:") {
            eprintln!("{said}");
        }
        return;
    }
    let gpu = match HeadlessGpu::opengl() {
        Ok(gpu) => gpu.with_paths(PATHS),
        Err(reason) => {
            eprintln!("skipped: {reason}");
            return;
        }
    };
    let (scene, camera) = mirror_cube_scene();
    let mut frame = extract(&scene, camera, OPTIONS);
    screen_reflections(&mut frame);
    frame.post.occlusion = 1.0;
    frame.post.bloom = 0.5;
    frame.post.antialiasing = bayleaf_scene::post::Antialiasing::Fine;
    let at = camera_pixel(&frame.camera, MIRROR_FACE, 128);
    let reflected = gpu.render(&frame, 128, 128).unwrap().pixel(at.0, at.1).unwrap();
    assert!(reflected[0] > reflected[1] + 40 && reflected[0] > reflected[2] + 40, "the face mirrors the red cube beside it: {reflected:?}");
    // The shapes compare the shadow map's depths themselves there.
    sun_shadow_falls_only_under_the_cube(&gpu);
}

/// How many times the brightness down a column turns back on itself by more than a few levels each
/// way: stripes across a reflection make many, a reflected shape's edge only one or two.
fn wiggles(column: &[u32]) -> usize {
    let steps: Vec<i64> = column.windows(2).map(|w| i64::from(w[1]) - i64::from(w[0])).filter(|d| d.abs() > 6).collect();
    steps.windows(2).filter(|s| s[0].signum() != s[1].signum()).count()
}

#[test]
fn screen_reflections_on_a_mirror_are_free_of_stripes_across_it() {
    let Some(gpu) = gpu() else { return };
    let (scene, camera) = mirror_cube_scene();
    let mut frame = extract(&scene, camera, OPTIONS);
    let size = 256;
    let at = camera_pixel(&frame.camera, MIRROR_FACE, size);
    let plain = gpu.render(&frame, size, size).unwrap();
    screen_reflections(&mut frame);
    let reflected = gpu.render(&frame, size, size).unwrap();
    // Columns down the middle of the face, from its upper part (the sky past the red cube) through
    // the red cube to the floor.
    let column = |image: &bayleaf_render::Image, x: u32| -> Vec<u32> { (at.1 - 20..at.1 + 20).map(|y| brightness(image.pixel(x, y).unwrap())).collect() };
    for x in [at.0 - 4, at.0, at.0 + 4] {
        let (before, after) = (wiggles(&column(&plain, x)), wiggles(&column(&reflected, x)));
        assert!(after <= before + 4, "column {x}: {after} turns down the reflection, {before} without it: {:?}", column(&reflected, x));
    }
}

/// How much the brightness changes from each pixel to the next one down, on average over `columns`
/// and `rows` of `image`.
fn changes_down(image: &bayleaf_render::Image, columns: std::ops::Range<u32>, rows: std::ops::Range<u32>) -> f32 {
    let (mut sum, mut count) = (0u64, 0u64);
    for y in rows {
        for x in columns.clone() {
            sum += u64::from(brightness(image.pixel(x, y).unwrap()).abs_diff(brightness(image.pixel(x, y + 1).unwrap())));
            count += 1;
        }
    }
    sum as f32 / count.max(1) as f32
}

#[test]
fn a_mirror_beside_a_cube_side_the_camera_does_not_see_shows_no_striped_ghost_of_it() {
    let Some(gpu) = gpu() else { return };
    // A mirror cube on a floor, and nearer the camera a green cube whose side toward the mirror
    // the camera does not see (only its front and its side away from the mirror): the mirror's
    // right part reflects that hidden side. Screen reflections as the user had them.
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.45, 0.62, 0.85], "horizonColor": [0.75, 0.8, 0.86], "groundColor": [0.3, 0.3, 0.3], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.3, 0.36, 0.32, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]})).unwrap();
    let mirror = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0; 3], [0.0; 3]);
    scene.set_component(mirror, "transform", json!({"position": [-0.8, 0.45, -1.45], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    let green =
        object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0.28, 0.6, 0.27, 1], "metallic": 0, "roughness": 0.45}), [0.0; 3], [0.0; 3]);
    scene.set_component(green, "transform", json!({"position": [0, 0.39, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    object(&mut scene, "directionalLight", json!({"color": [1, 0.96, 0.9], "intensity": 3}), [0.0; 3], [-50.0, 30.0, 0.0]);
    let eye = Vec3::new(-1.3, 0.75, 1.6);
    let (pitch, yaw) = (4.0f32.to_radians(), 8.0f32.to_radians());
    let camera = CameraView::look_at(eye, eye + Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()), 60.0, 1.6);
    let (width, height) = (640, 400);
    let mut frame = extract(&scene, camera, OPTIONS);
    let plain = gpu.render(&frame, width, height).unwrap();
    frame.post.reflections = 1.0;
    frame.post.reflection_distance = 20.0;
    frame.post.reflection_steps = 32;
    let reflected = gpu.render(&frame, width, height).unwrap();
    // The right part of the mirror's face toward the camera, which reflects the green cube's
    // hidden side.
    let pixel = |point: Vec3| {
        let ndc = camera.view_proj().project_point3(point);
        (((ndc.x * 0.5 + 0.5) * width as f32) as u32, ((0.5 - ndc.y * 0.5) * height as f32) as u32)
    };
    let (left, top) = pixel(Vec3::new(-0.58, 0.85, -0.94));
    let (right, bottom) = pixel(Vec3::new(-0.38, 0.1, -0.94));
    assert!(right > left + 4 && bottom > top + 10, "the region is on the picture: {left}..{right}, {top}..{bottom}");
    let (down_plain, down) = (changes_down(&plain, left..right, top..bottom), changes_down(&reflected, left..right, top..bottom));
    assert!(down <= down_plain * 1.5 + 2.0, "screen reflections add no stripes from row to row: {down} down, {down_plain} without them");
    for x in [left + 1, (left + right) / 2, right - 1] {
        let column = |image: &bayleaf_render::Image| -> Vec<u32> { (top..bottom).map(|y| brightness(image.pixel(x, y).unwrap())).collect() };
        let (before, after) = (wiggles(&column(&plain)), wiggles(&column(&reflected)));
        assert!(after <= before + 2, "column {x}: {after} turns down the reflection, {before} without it: {:?}", column(&reflected));
    }
}

#[test]
fn a_flat_mirror_floor_shows_what_is_off_the_picture_and_nothing_below_it() {
    let Some(gpu) = gpu() else { return };
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.0, 0.1, 1.0], "horizonColor": [0.0, 0.2, 1.0], "groundColor": [0.0, 0.1, 0.8], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor = object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]})).unwrap();
    // A large red block above the camera, which looks straight down: off the picture, but in the floor.
    let red = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(red, "transform", json!({"position": [0, 12, 0], "rotation": [0, 0, 0], "scale": [12, 12, 12]})).unwrap();
    // A green post mostly below the floor, poking out of it beside the middle: below the floor it
    // stands between the mirrored camera and the floor to its right, which must not show it.
    let green = object(&mut scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [0, 1, 0, 1], "metallic": 0, "roughness": 0.9}), [0.0; 3], [0.0; 3]);
    scene.set_component(green, "transform", json!({"position": [1, -1.25, 0], "rotation": [0, 0, 0], "scale": [0.4, 3.5, 1]})).unwrap();
    // A light shining up, on the cubes' undersides.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], [90.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, 50.0, 1.0);
    // The middle of the floor, and a place right of the post, past it from the mirrored camera.
    let beside = camera_pixel(&camera, Vec3::new(1.6, 0.0, 0.0), 64);
    let seen = |scene: &Scene| {
        let mut frame = extract(scene, camera, OPTIONS);
        screen_reflections(&mut frame);
        // Only the Flat Mirror shows what is off the picture (Scene Reflections would show the
        // block too).
        frame.scene_reflections = false;
        let (image, stats) = gpu.render_counted(&frame, 64, 64, 4).unwrap();
        (image.pixel(32, 32).unwrap(), image.pixel(beside.0, beside.1).unwrap(), stats.mirrored)
    };
    let (screen, _, none) = seen(&scene);
    assert_eq!(none, 0, "no mirror, nothing drawn again");
    assert!(screen[0] < screen[2], "screen reflections cannot show what is off the picture: {screen:?}");
    scene.add_component(floor, "flatMirror").unwrap();
    let (middle, right, drawn) = seen(&scene);
    assert_eq!(drawn, 1, "the mirror drew the scene again");
    let red = |p: [u8; 4]| p[0] > p[1] + 60 && p[0] > p[2] + 60;
    assert!(red(middle), "the flat mirror shows the red block: {middle:?}");
    assert!(red(right), "and not the post below the floor between them: {right:?}");
}

/// A mirror cube between a green and a red cube on a checker floor (or one of dark tiles only),
/// seen close from in front and a little above, the picture wide and Screen Reflections at the
/// user's few steps: the cubes' reflections fill the mirror's faces, their tops just below where
/// the faces reflect the sky, and the floor's reflection fills the faces' lower part, up to where
/// its rays leave the picture.
fn close_mirror_frame(checker: bool) -> bayleaf_render::Frame {
    let eye = Vec3::new(0.0, 2.2, 4.0);
    let pitch = (-12.0f32).to_radians();
    mirror_frame(checker, CameraView::look_at(eye, eye + Vec3::new(0.0, pitch.sin(), -pitch.cos()), 35.0, 16.0 / 9.0))
}

/// The scene of [`close_mirror_frame`] seen from further back and higher, so the mirror cube is
/// small and what it reflects is far.
fn wide_mirror_frame() -> bayleaf_render::Frame {
    let eye = Vec3::new(0.0, 3.2, 10.0);
    let pitch = (-14.0f32).to_radians();
    mirror_frame(true, CameraView::look_at(eye, eye + Vec3::new(0.0, pitch.sin(), -pitch.cos()), 55.0, 16.0 / 9.0))
}

fn mirror_frame(checker: bool, camera: CameraView) -> bayleaf_render::Frame {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.25, 0.45, 0.85], "horizonColor": [0.7, 0.78, 0.88], "groundColor": [0.25, 0.22, 0.2], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let put = |scene: &mut Scene, color: [f32; 4], metallic: f32, roughness: f32, position: [f32; 3], turn: f32, scale: [f32; 3]| {
        let shape = json!({"model": "shapes/Cube.glb", "color": color, "metallic": metallic, "roughness": roughness});
        let id = object(scene, "mesh", shape, [0.0; 3], [0.0; 3]);
        scene.set_component(id, "transform", json!({"position": position, "rotation": [0, turn, 0], "scale": scale})).unwrap();
    };
    for x in -6..6 {
        for z in -9..0 {
            let color = if checker && (x + z) % 2 == 0 { [0.85, 0.85, 0.85, 1.0] } else { [0.12, 0.12, 0.14, 1.0] };
            put(&mut scene, color, 0.0, 0.7, [x as f32 + 0.5, -0.05, z as f32 + 0.5], 0.0, [1.0, 0.1, 1.0]);
        }
    }
    put(&mut scene, [1.0; 4], 1.0, 0.0, [0.0, 1.0, -3.0], 45.0, [2.0; 3]);
    put(&mut scene, [0.9, 0.08, 0.08, 1.0], 0.0, 0.6, [3.2, 0.75, -3.0], 0.0, [1.5; 3]);
    put(&mut scene, [0.1, 0.8, 0.15, 1.0], 0.0, 0.6, [-3.2, 0.75, -3.0], 0.0, [1.5; 3]);
    object(&mut scene, "directionalLight", json!({"color": [1, 0.96, 0.9], "intensity": 3}), [0.0; 3], [-40.0, -35.0, 0.0]);
    let mut frame = extract(&scene, camera, OPTIONS);
    screen_reflections(&mut frame);
    // Screen reflections against the sky's reflection, which has no edges of its own (Scene
    // Reflections and the mirror's own pictures would put the floor's and the cubes' there).
    frame.scene_reflections = false;
    frame.object_reflections = false;
    frame
}

const CLOSE_SIZE: (u32, u32) = (1280, 720);

/// Where `point` shows in the close mirror picture, in pixels.
fn close_pixel(frame: &bayleaf_render::Frame, point: Vec3) -> (u32, u32) {
    let ndc = frame.camera.view_proj().project_point3(point);
    (((ndc.x * 0.5 + 0.5) * CLOSE_SIZE.0 as f32) as u32, ((0.5 - ndc.y * 0.5) * CLOSE_SIZE.1 as f32) as u32)
}

fn red(p: [u8; 4]) -> bool {
    u32::from(p[0]) > u32::from(p[1]) + 50 && u32::from(p[0]) > u32::from(p[2]) + 50
}

#[test]
fn a_cube_s_reflection_in_a_mirror_keeps_a_straight_top_edge() {
    let Some(gpu) = gpu() else { return };
    let frame = close_mirror_frame(true);
    let image = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    // Across the red cube's reflection in the mirror's right face, where its red ends going up.
    let (middle, middle_y) = close_pixel(&frame, Vec3::new(1.0, 1.0, -2.6));
    let tops: Vec<u32> = (middle - 50..middle + 50)
        .map(|x| {
            assert!(red(image.pixel(x, middle_y).unwrap()), "column {x} shows the red cube in the mirror at row {middle_y}");
            (0..middle_y).rev().find(|&y| !red(image.pixel(x, y).unwrap())).unwrap_or(0)
        })
        .collect();
    let worst = tops.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap_or(0);
    assert!(worst <= 2, "the top edge of the reflected cube steps by {worst} rows between neighbouring columns: {tops:?}");
}

/// How far down from `top` the edge where green ends lies in column `x` of `image`, to a fraction
/// of a pixel: the green share of each row (0 to 1, by how much greener than red it is against
/// `full`, the green of the middle) summed down to `bottom`, taken from the rows in all.
fn green_edge(image: &bayleaf_render::Image, x: u32, top: u32, bottom: u32, full: f32) -> f32 {
    let green = |p: [u8; 4]| ((f32::from(p[1]) - f32::from(p[0])) / full).clamp(0.0, 1.0);
    let rows = (top..bottom).map(|y| green(image.pixel(x, y).unwrap())).sum::<f32>();
    (bottom - top) as f32 - rows
}

#[test]
fn a_far_cube_s_reflection_in_a_small_mirror_keeps_a_smooth_straight_edge() {
    let Some(gpu) = gpu() else { return };
    let frame = wide_mirror_frame();
    let image = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    // The green cube's top edge as the mirror cube's front left face shows it: a line across a
    // few dozen columns, whose height in each column (to a fraction of a pixel, from how green
    // the pixels across it are) goes along a straight line, without notches.
    let (middle, middle_y) = close_pixel(&frame, Vec3::new(-0.75, 0.9, -2.25));
    let full = {
        let p = image.pixel(middle, middle_y).unwrap();
        assert!(u32::from(p[1]) > u32::from(p[0]) + 40, "the mirror shows the green cube at {middle}, {middle_y}: {p:?}");
        f32::from(p[1]) - f32::from(p[0])
    };
    let greenish = |y: u32| {
        let p = image.pixel(middle, y).unwrap();
        f32::from(p[1]) - f32::from(p[0]) > full * 0.5
    };
    let edge = (0..middle_y).rev().find(|&y| !greenish(y)).unwrap_or(0);
    let (top, bottom) = (edge.saturating_sub(8), edge + 8);
    let columns: Vec<u32> = (middle - 10..middle + 10).collect();
    let edges: Vec<f32> = columns.iter().map(|&x| green_edge(&image, x, top, bottom, full)).collect();
    // Fit a straight line and see how far the edge strays from it.
    let n = edges.len() as f32;
    let mean_x = (n - 1.0) / 2.0;
    let mean_y = edges.iter().sum::<f32>() / n;
    let slope = edges.iter().enumerate().map(|(i, e)| (i as f32 - mean_x) * (e - mean_y)).sum::<f32>()
        / edges.iter().enumerate().map(|(i, _)| (i as f32 - mean_x).powi(2)).sum::<f32>();
    let worst = edges.iter().enumerate().map(|(i, e)| (e - (mean_y + slope * (i as f32 - mean_x))).abs()).fold(0.0, f32::max);
    assert!(worst < 0.35, "the reflected edge strays {worst} pixels from a straight line: {edges:?}");
}

#[test]
fn a_mirror_s_reflection_of_the_floor_has_no_stray_pixels() {
    let Some(gpu) = gpu() else { return };
    let frame = close_mirror_frame(true);
    let image = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    let bright = |x: u32, y: u32| brightness(image.pixel(x, y).unwrap()) as i64;
    // The lower middle of the mirror cube, where its faces reflect the floor, down past where it
    // stands on the floor.
    let (left, right) = (close_pixel(&frame, Vec3::new(-1.2, 0.0, -2.0)).0, close_pixel(&frame, Vec3::new(1.2, 0.0, -2.0)).0);
    let mut stray = Vec::new();
    for y in 400..600 {
        for x in left..right {
            let here = bright(x, y);
            let others = [bright(x - 1, y), bright(x + 1, y), bright(x, y - 1), bright(x, y + 1)];
            if others.iter().all(|&o| here > o + 40) || others.iter().all(|&o| here + 40 < o) {
                stray.push((x, y));
            }
        }
    }
    assert!(stray.len() <= 4, "pixels much darker or brighter than all four neighbours: {} of them, {:?}", stray.len(), &stray[..stray.len().min(12)]);
}

/// The pixels in `xs` by `ys` much darker or brighter (by more than `by`, red, green and blue
/// summed) than all four of their neighbours.
fn stray_pixels(image: &bayleaf_render::Image, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, by: i64) -> Vec<(u32, u32)> {
    let bright = |x: u32, y: u32| brightness(image.pixel(x, y).unwrap()) as i64;
    let mut stray = Vec::new();
    for y in ys {
        for x in xs.clone() {
            let here = bright(x, y);
            let others = [bright(x - 1, y), bright(x + 1, y), bright(x, y - 1), bright(x, y + 1)];
            if others.iter().all(|&o| here > o + by) || others.iter().all(|&o| here + by < o) {
                stray.push((x, y));
            }
        }
    }
    stray
}

#[test]
fn ambient_occlusion_leaves_a_mirror_s_reflection_free_of_grain() {
    let Some(gpu) = gpu() else { return };
    let plain = close_mirror_frame(true);
    let mut occluded = plain.clone();
    occluded.post.occlusion = 1.0;
    occluded.post.occlusion_radius = 0.5;
    // The whole of the mirror cube as it shows.
    let (left, right) = (close_pixel(&plain, Vec3::new(-1.3, 1.0, -2.0)).0, close_pixel(&plain, Vec3::new(1.3, 1.0, -2.0)).0);
    let (top, bottom) = (close_pixel(&plain, Vec3::new(0.0, 2.0, -3.0)).1, close_pixel(&plain, Vec3::new(0.0, 0.0, -1.6)).1);
    let count = |frame: &bayleaf_render::Frame| {
        let image = gpu.render(frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
        stray_pixels(&image, left..right, top..bottom, 30)
    };
    let (without, with) = (count(&plain), count(&occluded));
    assert!(
        with.len() <= without.len() + 2,
        "occlusion adds grain to the mirror: {} stray pixels with it, {} without; {:?}",
        with.len(),
        without.len(),
        &with[..with.len().min(12)]
    );
}

#[test]
fn a_mirror_s_reflection_fades_where_its_rays_leave_the_picture() {
    let Some(gpu) = gpu() else { return };
    // The floor all dark, so the floor's reflection has no edges of its own.
    let frame = close_mirror_frame(false);
    let image = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    // A column through the mirror's left face near its front edge: going down, its rays first
    // leave the picture past its left side (the sky's reflection shows), then meet the dark floor.
    // The change from one to the other is spread over many rows, not a hard line.
    let x = close_pixel(&frame, Vec3::new(-0.15, 1.0, -2.0)).0;
    let column: Vec<i64> = (300..440).map(|y| brightness(image.pixel(x, y).unwrap()) as i64).collect();
    let (from, to) = (column[0], column[column.len() - 1]);
    assert!(from - to > 60, "the sky's reflection above is brighter than the floor tile's below: {from} and {to}");
    let between = column.iter().filter(|&&b| b < from - (from - to) / 10 && b > to + (from - to) / 10).count();
    let steepest = column.windows(2).map(|w| (w[0] - w[1]).abs()).max().unwrap_or(0);
    assert!(between >= 16, "the change takes {between} rows: {column:?}");
    assert!(steepest <= (from - to) / 10, "no row changes by more than a tenth of it at once: {steepest}, {column:?}");
}

#[test]
fn fine_antialiasing_blends_only_the_colours_that_meet_at_a_pixel() {
    // Where a tile seam ends against the mirror's outline, averaging along the seam must not carry
    // the red reflection beside it out onto the floor: each pixel stays within the colours around
    // it in the picture without antialiasing.
    let Some(gpu) = gpu() else { return };
    let mut frame = close_mirror_frame(true);
    let plain = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    frame.post.antialiasing = bayleaf_scene::post::Antialiasing::Fine;
    let smoothed = gpu.render(&frame, CLOSE_SIZE.0, CLOSE_SIZE.1).unwrap();
    let changed = smoothed.pixels.iter().zip(&plain.pixels).filter(|(a, b)| a.abs_diff(**b) > 4).count();
    assert!(changed > 0, "antialiasing softens edges");
    let mut strays = Vec::new();
    for y in 1..CLOSE_SIZE.1 - 1 {
        for x in 1..CLOSE_SIZE.0 - 1 {
            let p = smoothed.pixel(x, y).unwrap();
            let outside = (0..3).any(|c| {
                let around: Vec<u8> = (y - 1..=y + 1).flat_map(|v| (x - 1..=x + 1).map(move |u| (u, v))).map(|(u, v)| plain.pixel(u, v).unwrap()[c]).collect();
                let (low, high) = (*around.iter().min().unwrap(), *around.iter().max().unwrap());
                p[c] + 12 < low || p[c] > high.saturating_add(12)
            });
            if outside {
                strays.push((x, y));
            }
        }
    }
    assert!(strays.is_empty(), "{} pixels take a colour from further than their neighbours: {:?}", strays.len(), &strays[..strays.len().min(12)]);
}

/// A one-colour PNG, 2 x 2 pixels.
fn plain_png(path: &std::path::Path, rgba: [u8; 4]) {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba.repeat(4)).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

/// `name.gltf` in `dir`: a 2 x 2 square facing +Z whose own material's base colour is the image
/// `image` (beside it), with texture coordinates across it.
fn textured_square(dir: &std::path::Path, name: &str, image: &str) {
    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend(uvs.iter().flatten().flat_map(|f| f.to_le_bytes()));
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join(format!("{name}.bin")), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0}}],
        "textures": [{"source": 0}],
        "images": [{"uri": image}],
        "buffers": [{"uri": format!("{name}.bin"), "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 32},
            {"buffer": 0, "byteOffset": 80, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join(format!("{name}.gltf")), gltf.to_string()).unwrap();
}

/// A material that glows in its Tint property (a colour, white unless set) times its Base Map
/// property's image (which takes the model's base colour map, white without one).
fn tinted_material() -> Graph {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    g.set_value(&CATALOG, out, "baseColor", json!([0, 0, 0])).unwrap();
    g.add_property("tint", bayleaf_graph::VariableType::Color, Some(json!([1, 1, 1]))).unwrap();
    g.add_property("baseMap", bayleaf_graph::VariableType::Image, None).unwrap();
    g.properties[1].from_model = Some(bayleaf_graph::ModelMap::BaseColor);
    let tint = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, tint, "name", json!("tint")).unwrap();
    g.set_value(&CATALOG, tint, "item", json!(["color"])).unwrap();
    let map = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, map, "name", json!("baseMap")).unwrap();
    g.set_value(&CATALOG, map, "item", json!(["image"])).unwrap();
    let times = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    link(&mut g, tint, "value", times, "a");
    link(&mut g, map, "color", times, "b");
    link(&mut g, times, "result", out, "emissive");
    g
}

/// `name.gltf` in `dir`: a 2 x 2 square facing +Z whose own material is `material` (its image 0 is
/// `stripes.png`, red on the left, blue on the right), with texture coordinates across it and a
/// second set that is the first turned a quarter (u' = 1 - v, v' = u), as a texture transform of
/// rotation a quarter and offset (1, 0) turns them.
fn two_set_square(dir: &std::path::Path, name: &str, material: serde_json::Value) {
    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let turned = uvs.map(|[u, v]| [1.0 - v, u]);
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend(uvs.iter().flatten().flat_map(|f| f.to_le_bytes()));
    bin.extend(turned.iter().flatten().flat_map(|f| f.to_le_bytes()));
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(dir.join(format!("{name}.bin")), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "extensionsUsed": ["KHR_texture_transform"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1, "TEXCOORD_1": 2}, "indices": 3, "material": 0}]}],
        "materials": [material],
        "textures": [{"source": 0}],
        "images": [{"uri": "stripes.png"}],
        "buffers": [{"uri": format!("{name}.bin"), "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 32},
            {"buffer": 0, "byteOffset": 80, "byteLength": 32},
            {"buffer": 0, "byteOffset": 112, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join(format!("{name}.gltf")), gltf.to_string()).unwrap();
}

/// A material graph's image property taking the model's base colour map reads it where the
/// model's own material does: at the second set of texture coordinates when the map names it, and
/// moved by the model's texture transform. An Image node of the same material, reading a file of
/// the project, keeps the first set as it is.
#[test]
fn a_model_s_map_in_a_material_reads_its_second_texture_coordinates_and_its_texture_transform() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("model-map-coordinates");
    // Green on the left, black on the right: the project's own image.
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&[0, 255, 0, 255, 0, 0, 0, 255]).unwrap();
    }
    std::fs::write(dir.join("green.png"), bytes).unwrap();
    // Glows in the model's base colour map plus the green image, on black.
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    g.set_value(&CATALOG, out, "baseColor", json!([0, 0, 0])).unwrap();
    g.add_property("baseMap", bayleaf_graph::VariableType::Image, None).unwrap();
    g.properties[0].from_model = Some(bayleaf_graph::ModelMap::BaseColor);
    let map = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, map, "name", json!("baseMap")).unwrap();
    g.set_value(&CATALOG, map, "item", json!(["image"])).unwrap();
    let green = g.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, green, "image", json!("green.png")).unwrap();
    let sum = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    link(&mut g, map, "color", sum, "a");
    link(&mut g, green, "color", sum, "b");
    link(&mut g, sum, "result", out, "emissive");
    std::fs::write(dir.join("both.bmaterial"), g.to_json()).unwrap();

    let quarter = json!({"rotation": std::f32::consts::FRAC_PI_2, "offset": [1.0, 0.0]});
    let unlit = |texture: serde_json::Value| json!({"pbrMetallicRoughness": {"baseColorTexture": texture, "metallicFactor": 0.0}});
    two_set_square(&dir, "moved", unlit(json!({"index": 0, "extensions": {"KHR_texture_transform": quarter}})));
    two_set_square(&dir, "second", unlit(json!({"index": 0, "texCoord": 1})));
    // The second set turned back by the transform: the first set's place again.
    let back = json!({"rotation": -std::f32::consts::FRAC_PI_2, "offset": [0.0, 1.0], "texCoord": 1});
    two_set_square(&dir, "second moved back", unlit(json!({"index": 0, "texCoord": 0, "extensions": {"KHR_texture_transform": back}})));
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 40.0, 1.0);
    let draw = |model: &str| {
        let mut scene = Scene::new();
        let mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": format!("{model}.gltf"), "material": "both.bmaterial"});
        object(&mut scene, "mesh", mesh, [0.0; 3], [0.0; 3]);
        let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
        keep_picture(&image, &format!("model map {model}"));
        [(24, 24), (40, 24), (24, 40), (40, 40)].map(|(x, y)| image.pixel(x, y).unwrap())
    };
    for (model, turned) in [("moved", true), ("second", true), ("second moved back", false)] {
        let [top_left, top_right, bottom_left, bottom_right] = draw(model);
        // The model's map (red where the channel is 0, blue where 2): turned, its blue half on top
        // and its red half below; else as it is, red on the left.
        let expected = if turned { [2, 2, 0, 0] } else { [0, 2, 0, 2] };
        for ((at, pixel), channel) in
            [("top left", top_left), ("top right", top_right), ("bottom left", bottom_left), ("bottom right", bottom_right)].into_iter().zip(expected)
        {
            assert!(u32::from(pixel[channel]) > u32::from(pixel[2 - channel]) + 100, "{model}: the model's map at the {at}: {pixel:?}");
        }
        // The project's image stays as it is: green on the left only.
        assert!(
            top_left[1].min(bottom_left[1]) > top_right[1].max(bottom_right[1]) + 100,
            "{model}: the project's image is green on the left only: {top_left:?} {bottom_left:?}, {top_right:?} {bottom_right:?}"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A normal map bends the surface along the texture coordinates it is read with: on a square whose
/// second set is the first turned a quarter, a map leaning to its right leans the surface right
/// read at the first set, and up read at the second. So it is for the model's own material, for its
/// map taken by an image property, for an Image node, and for two maps read at different sets and
/// blended, which lean it both ways.
#[test]
fn a_normal_map_bends_the_surface_along_the_texture_coordinates_it_is_read_with() {
    let Some(gpu) = gpu() else { return };
    let dir = asset_folder("normal-second-set");
    // The model's normal map, read as plain numbers: leaning to its right.
    plain_png(&dir.join("stripes.png"), [255, 128, 128, 255]);
    // The same leaning as an Image node reads it, as a colour (188 is a half).
    plain_png(&dir.join("leaning.png"), [255, 188, 188, 255]);
    for (name, set) in [("first", 0), ("second", 1)] {
        let own = json!({"pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 1.0}, "normalTexture": {"index": 0, "texCoord": set}});
        two_set_square(&dir, name, own);
    }
    let start = || {
        let mut g = Graph::new(&CATALOG);
        let out = g.nodes[0].id;
        g.set_value(&CATALOG, out, "roughness", json!(1.0)).unwrap();
        (g, out)
    };
    std::fs::write(dir.join("flat.bmaterial"), start().0.to_json()).unwrap();
    let (mut g, out) = start();
    g.add_property("bumps", bayleaf_graph::VariableType::Image, None).unwrap();
    g.properties[0].from_model = Some(bayleaf_graph::ModelMap::Normal);
    let image = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, image, "name", json!("bumps")).unwrap();
    g.set_value(&CATALOG, image, "item", json!(["image"])).unwrap();
    let map = g.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
    link(&mut g, image, "color", map, "color");
    link(&mut g, map, "normal", out, "normal");
    std::fs::write(dir.join("property.bmaterial"), g.to_json()).unwrap();
    // An Image read at `set` through a Normal Map.
    let mapped = |g: &mut Graph, set: &str| {
        let uv = g.add_node(&CATALOG, "uv", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, uv, "set", json!(set)).unwrap();
        let image = g.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, image, "image", json!("leaning.png")).unwrap();
        let map = g.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
        link(g, uv, "uv", image, "uv");
        link(g, image, "color", map, "color");
        map
    };
    for (name, set) in [("image first", "First"), ("image second", "Second")] {
        let (mut g, out) = start();
        let map = mapped(&mut g, set);
        link(&mut g, map, "normal", out, "normal");
        std::fs::write(dir.join(format!("{name}.bmaterial")), g.to_json()).unwrap();
    }
    let (mut g, out) = start();
    let (one, two) = (mapped(&mut g, "First"), mapped(&mut g, "Second"));
    let blend = g.add_node(&CATALOG, "blend", [0.0, 0.0]).unwrap();
    link(&mut g, one, "normal", blend, "a");
    link(&mut g, two, "normal", blend, "b");
    link(&mut g, blend, "result", out, "normal");
    std::fs::write(dir.join("both.bmaterial"), g.to_json()).unwrap();

    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 40.0, 1.0);
    // How bright the square is lit from the right, and from above.
    let lit = |model: &str, material: &str| {
        [[0.0, 80.0, 0.0], [-80.0, 0.0, 0.0]].map(|light| {
            let mut scene = Scene::new();
            let mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": format!("{model}.gltf"), "material": material});
            object(&mut scene, "mesh", mesh, [0.0; 3], [0.0; 3]);
            object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3, "shadows": false}), [0.0; 3], light);
            let image = render_with_files(&gpu, &scene, &dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
            brightness(image.pixel(32, 32).unwrap())
        })
    };
    let [flat_right, flat_above] = lit("first", "flat.bmaterial");
    for (model, material, right, up) in [
        ("first", "", true, false),
        ("second", "", false, true),
        ("first", "property.bmaterial", true, false),
        ("second", "property.bmaterial", false, true),
        ("first", "image first.bmaterial", true, false),
        ("first", "image second.bmaterial", false, true),
        ("first", "both.bmaterial", true, true),
    ] {
        let [from_right, from_above] = lit(model, material);
        for (side, bright, flat, leans) in [("right", from_right, flat_right, right), ("above", from_above, flat_above, up)] {
            assert_eq!(bright > flat + 40, leans, "{model} {material:?} lit from the {side}: {bright}, flat {flat}");
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The folder of a project for the material property pictures: `tinted.bmaterial`, the cube's file
/// and the squares `red.gltf` and `blue.gltf`, each with its own base colour image.
fn property_folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-render-properties-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("shapes")).unwrap();
    std::fs::write(dir.join("shapes/Cube.glb"), bayleaf_assets::shapes::glb("Cube").unwrap()).unwrap();
    std::fs::write(dir.join("tinted.bmaterial"), tinted_material().to_json()).unwrap();
    plain_png(&dir.join("red.png"), [255, 0, 0, 255]);
    plain_png(&dir.join("blue.png"), [0, 0, 255, 255]);
    textured_square(&dir, "red", "red.png");
    textured_square(&dir, "blue", "blue.png");
    dir
}

/// Keeps a picture where `BAYLEAF_PICTURES` says, to look at.
fn keep_picture(image: &bayleaf_render::Image, name: &str) {
    if let Some(dir) = std::env::var_os("BAYLEAF_PICTURES") {
        image.write_png(&std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}

/// Two cubes, one at x -1.2 with `left` and one at 1.2 with `right` (their mesh fields), drawn
/// from the front: the picture and the colours at their middles.
fn two_cubes(
    gpu: &HeadlessGpu,
    dir: &std::path::Path,
    left: serde_json::Value,
    right: serde_json::Value,
    name: &str,
) -> (bayleaf_render::Frame, [u8; 4], [u8; 4]) {
    let mut scene = Scene::new();
    for (x, fields) in [(-1.2, left), (1.2, right)] {
        let id = mesh(&mut scene, "cube", [x, 0.0, 0.0]);
        let mut value = json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1});
        value.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        scene.set_component(id, "mesh", value).unwrap();
    }
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 50.0, 1.0);
    let frame = frame_with_files(&scene, dir, &mut bayleaf_render::MaterialLibrary::new(), camera);
    let image = gpu.render(&frame, 64, 64).unwrap();
    keep_picture(&image, name);
    let at = |x: f32| {
        let (px, py) = camera_pixel(&frame.camera, Vec3::new(x, 0.0, 0.5), 64);
        image.pixel(px, py).unwrap()
    };
    let (l, r) = (at(-1.2), at(1.2));
    (frame, l, r)
}

/// One material on two cubes, each with its own Tint: each draws in its own colour, with one
/// shader, and two cubes with the same Tint still draw from one set of values.
#[test]
fn two_cubes_with_one_material_and_their_own_tints_draw_in_their_own_colours() {
    let Some(gpu) = gpu() else { return };
    let dir = property_folder("tints");
    let tinted = |tint: [f32; 3]| json!({"material": "tinted.bmaterial", "materialValues": {"tint": tint}});
    let (frame, left, right) = two_cubes(&gpu, &dir, tinted([1.0, 0.0, 0.0]), tinted([0.0, 0.0, 1.0]), "material-property-tints");
    assert!(left[0] > left[2] + 100 && left[0] > 150, "the left cube is red: {left:?}");
    assert!(right[2] > right[0] + 100 && right[2] > 150, "the right cube is blue: {right:?}");
    let drawn: Vec<_> = frame.items.iter().filter_map(|i| i.material.as_ref()).collect();
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0].key, drawn[1].key, "one shader for both");
    assert_ne!(drawn[0].values_key, drawn[1].values_key, "each with its own values");
    // The same Tint on both: one set of values, so they draw together.
    let (frame, left, right) = two_cubes(&gpu, &dir, tinted([0.0, 1.0, 0.0]), tinted([0.0, 1.0, 0.0]), "material-property-same-tints");
    assert!(left[1] > left[0] + 100 && right[1] > right[0] + 100, "both green: {left:?} {right:?}");
    let drawn: Vec<_> = frame.items.iter().filter_map(|i| i.material.as_ref()).collect();
    assert_eq!(drawn[0].values_key, drawn[1].values_key);
    // Without a value of its own, a cube draws in the default, white.
    let (_, plain, _) = two_cubes(&gpu, &dir, json!({"material": "tinted.bmaterial"}), tinted([0.0, 0.0, 1.0]), "material-property-default");
    assert!(plain.iter().take(3).all(|c| *c > 200), "the default tint, white: {plain:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// One material on two imported models whose own materials have different base colour maps: its
/// image property, taken from the model, shows each model's own map.
#[test]
fn two_models_with_one_material_each_show_their_own_base_map() {
    let Some(gpu) = gpu() else { return };
    let dir = property_folder("maps");
    let on = |model: &str| json!({"model": model, "material": "tinted.bmaterial"});
    let (_, left, right) = two_cubes(&gpu, &dir, on("red.gltf"), on("blue.gltf"), "material-property-model-maps");
    assert!(left[0] > left[2] + 100 && left[0] > 150, "the left model shows its red map: {left:?}");
    assert!(right[2] > right[0] + 100 && right[2] > 150, "the right model shows its blue map: {right:?}");
    // An object's own image goes over the model's map.
    let own = json!({"model": "red.gltf", "material": "tinted.bmaterial", "materialValues": {"baseMap": "blue.png"}});
    let (_, left, _) = two_cubes(&gpu, &dir, own, on("blue.gltf"), "material-property-own-map");
    assert!(left[2] > left[0] + 100, "the object's own image: {left:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A material variant draws its base's graph with its own values.
#[test]
fn a_material_variant_draws_with_its_own_values() {
    let Some(gpu) = gpu() else { return };
    let dir = property_folder("variant");
    let mut red = bayleaf_render::material::variant::MaterialVariant::new("tinted.bmaterial");
    red.values.insert("tint".to_owned(), json!([1, 0, 0]));
    std::fs::write(dir.join("red.bmaterial"), red.to_json()).unwrap();
    let (frame, left, right) = two_cubes(&gpu, &dir, json!({"material": "red.bmaterial"}), json!({"material": "tinted.bmaterial"}), "material-variant");
    assert!(left[0] > left[1] + 100 && left[0] > left[2] + 100, "the variant's red: {left:?}");
    assert!(right.iter().take(3).all(|c| *c > 200), "the base's white: {right:?}");
    let drawn: Vec<_> = frame.items.iter().filter_map(|i| i.material.as_ref()).collect();
    assert_eq!(drawn[0].key, drawn[1].key, "the variant draws with its base's shader");
    std::fs::remove_dir_all(&dir).ok();
}

/// A mirror cube turned 45° and a mirror ball among a red, a green, a blue and a yellow cube on a
/// glossy floor under the sky, with Object Reflections on, seen at 1280 by 720 from `eye` toward
/// `target`.
fn mirror_among_cubes(eye: Vec3, target: Vec3) -> bayleaf_render::Frame {
    mirror_among_cubes_with(eye, target, true)
}

/// [`mirror_among_cubes`], with or without its red cube.
fn mirror_among_cubes_with(eye: Vec3, target: Vec3, with_red: bool) -> bayleaf_render::Frame {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.25, 0.45, 0.85], "horizonColor": [0.75, 0.8, 0.88], "groundColor": [0.25, 0.22, 0.2], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let put = |scene: &mut Scene, model: &str, color: [f32; 4], metallic: f32, roughness: f32, position: [f32; 3], turn: f32, scale: [f32; 3]| {
        let id = object(scene, "mesh", json!({"model": model, "color": color, "metallic": metallic, "roughness": roughness}), [0.0; 3], [0.0; 3]);
        scene.set_component(id, "transform", json!({"position": position, "rotation": [0, turn, 0], "scale": scale})).unwrap();
    };
    put(&mut scene, "shapes/Plane.glb", [0.45, 0.45, 0.47, 1.0], 0.0, 0.15, [0.0; 3], 0.0, [30.0, 1.0, 30.0]);
    put(&mut scene, "shapes/Cube.glb", [1.0; 4], 1.0, 0.0, [0.0, 1.0, 0.0], 45.0, [2.0; 3]);
    put(&mut scene, "shapes/Sphere.glb", [1.0; 4], 1.0, 0.02, [-3.2, 0.8, 2.2], 0.0, [1.6; 3]);
    if with_red {
        put(&mut scene, "shapes/Cube.glb", [0.9, 0.08, 0.08, 1.0], 0.0, 0.6, [3.2, 0.75, 0.0], 0.0, [1.5; 3]);
    }
    put(&mut scene, "shapes/Cube.glb", [0.1, 0.8, 0.15, 1.0], 0.0, 0.6, [-3.2, 0.75, -1.0], 0.0, [1.5; 3]);
    put(&mut scene, "shapes/Cube.glb", [0.1, 0.2, 0.9, 1.0], 0.0, 0.6, [0.0, 0.75, -3.5], 0.0, [1.5; 3]);
    put(&mut scene, "shapes/Cube.glb", [0.9, 0.8, 0.1, 1.0], 0.0, 0.6, [-1.4, 0.4, 3.6], 0.0, [0.8; 3]);
    object(&mut scene, "directionalLight", json!({"color": [1, 0.96, 0.9], "intensity": 3}), [0.0; 3], [-40.0, -35.0, 0.0]);
    extract(&scene, CameraView::look_at(eye, target, 50.0, 16.0 / 9.0), OPTIONS)
}

/// Down `rows`, the first (or, `last`, the last) pixel across `xs` that `is`, in each row that has
/// one.
fn edge_down(image: &bayleaf_render::Image, xs: std::ops::Range<u32>, rows: std::ops::Range<u32>, last: bool, is: impl Fn([u8; 4]) -> bool) -> Vec<i64> {
    rows.filter_map(|y| {
        let mut found = xs.clone().filter(|&x| is(image.pixel(x, y).unwrap()));
        if last { found.last() } else { found.next() }.map(i64::from)
    })
    .collect()
}

/// How many times an edge's place, row by row, turns back on itself by steps of 2 pixels or more:
/// a straight or gently bent edge none or a few, a comb of streaks reaching out of it many.
fn turns_back(edge: &[i64]) -> usize {
    let steps: Vec<i64> = edge.windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() >= 2).collect();
    steps.windows(2).filter(|s| s[0].signum() != s[1].signum()).count()
}

fn green(p: [u8; 4]) -> bool {
    u32::from(p[1]) > u32::from(p[0]) + 40 && u32::from(p[1]) > u32::from(p[2]) + 40
}

/// Where a cube's reflection in the mirror cube comes down to the floor, its edge stays one edge,
/// without streaks of the cube reaching into the floor's reflection beside it: the green cube's
/// right edge in the left face and the red cube's left edge in the right face, seen low.
#[test]
fn a_cube_s_reflection_in_a_mirror_cube_meets_the_floor_without_a_comb() {
    let Some(gpu) = gpu() else { return };
    let low = gpu.render(&mirror_among_cubes(Vec3::new(0.2, 1.05, 4.5), Vec3::new(0.2, 1.3, 0.0)), 1280, 720).unwrap();
    keep_picture(&low, "mirror_among_cubes_low");
    let red_left = edge_down(&low, 560..760, 345..545, false, red);
    let near = gpu.render(&mirror_among_cubes(Vec3::new(0.9, 1.3, 4.2), Vec3::new(0.6, 0.45, 0.6)), 1280, 720).unwrap();
    keep_picture(&near, "mirror_among_cubes_near");
    let green_right = edge_down(&near, 300..520, 150..340, true, green);
    assert!(red_left.len() > 150 && green_right.len() > 150, "both reflections show: {} {}", red_left.len(), green_right.len());
    assert!(turns_back(&red_left) <= 6, "the red cube's reflected edge turns back {} times: {red_left:?}", turns_back(&red_left));
    assert!(turns_back(&green_right) <= 6, "the green cube's reflected edge turns back {} times: {green_right:?}", turns_back(&green_right));
}

/// Seen low, the mirror cube reflects the floor up to its horizon and the sky above it: no pixels
/// along that line (or anywhere on the faces) stand out from all their neighbours.
#[test]
fn a_mirror_cube_s_reflected_horizon_is_one_clean_line() {
    let Some(gpu) = gpu() else { return };
    let frame = mirror_among_cubes(Vec3::new(0.2, 1.05, 4.5), Vec3::new(0.2, 1.3, 0.0));
    let image = gpu.render(&frame, 1280, 720).unwrap();
    keep_picture(&image, "mirror_among_cubes_horizon");
    let stray = stray_pixels(&image, 365..845, 250..560, 30);
    assert!(stray.len() <= 4, "pixels much darker or brighter than all four neighbours: {} of them, {:?}", stray.len(), &stray[..stray.len().min(12)]);
}

/// Seen close, a reflected cube's straight top edge runs straight in the mirror cube, not in steps
/// the size of the pictures' texels: across its columns its row strays little from the straight
/// line through them.
#[test]
fn a_close_up_of_a_reflected_edge_runs_straight() {
    let Some(gpu) = gpu() else { return };
    let image = gpu.render(&mirror_among_cubes(Vec3::new(1.0, 1.35, 1.75), Vec3::new(0.95, 1.3, 0.45)), 1280, 720).unwrap();
    keep_picture(&image, "mirror_among_cubes_close");
    // The first red row down each column: the red cube's reflected top edge.
    let edge: Vec<(f64, f64)> =
        (590..850u32).filter_map(|x| (270..330u32).find(|&y| red(image.pixel(x, y).unwrap())).map(|y| (f64::from(x), f64::from(y)))).collect();
    assert!(edge.len() > 200, "the edge shows: {}", edge.len());
    let n = edge.len() as f64;
    let (mx, my) = (edge.iter().map(|e| e.0).sum::<f64>() / n, edge.iter().map(|e| e.1).sum::<f64>() / n);
    let slope = edge.iter().map(|e| (e.0 - mx) * (e.1 - my)).sum::<f64>() / edge.iter().map(|e| (e.0 - mx).powi(2)).sum::<f64>();
    let rms = (edge.iter().map(|e| (e.1 - my - slope * (e.0 - mx)).powi(2)).sum::<f64>() / n).sqrt();
    assert!(rms < 0.6, "the edge strays {rms} pixels on average from a straight line: {edge:?}");
}

/// The red cube's upright edge in the mirror cube fades over a couple of pixels where the rays stop
/// meeting it, so from row to row its place moves little: a yes or no for each pixel's ray made it
/// step in and out by a pixel.
#[test]
fn a_reflected_edge_fades_instead_of_stepping_from_row_to_row() {
    let Some(gpu) = gpu() else { return };
    let image = gpu.render(&mirror_among_cubes(Vec3::new(0.2, 1.05, 4.5), Vec3::new(0.2, 1.3, 0.0)), 1280, 720).unwrap();
    keep_picture(&image, "mirror_among_cubes_edge");
    // Where the edge crosses each row, in parts of a pixel: how much of the row across it is red.
    let columns = 694..716u32;
    let places: Vec<f32> = (346..520u32)
        .map(|y| {
            let redness = |x: u32| image.pixel(x, y).map_or(0.0, |p| f32::from(p[0]) - f32::from(p[1]));
            let (beside, cube) = (redness(columns.start), redness(columns.end - 1));
            assert!(cube > beside + 60.0, "row {y} crosses the edge: {beside} {cube}");
            columns.clone().map(|x| ((redness(x) - beside) / (cube - beside)).clamp(0.0, 1.0)).sum()
        })
        .collect();
    let steps = places.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.5).count();
    assert!(steps <= 5, "the edge steps by more than half a pixel between {steps} pairs of rows of {}", places.len());
}

/// Seen close, the floor that the mirror cube's middle cannot see behind the red cube (where the
/// rays pass behind it) is guessed: it keeps close to the floor that shows there with the red cube
/// taken away, rather than a lighter wedge beside the cube's reflection.
#[test]
fn the_floor_a_mirror_cube_s_middle_cannot_see_behind_a_cube_keeps_close_to_the_floor_there() {
    let Some(gpu) = gpu() else { return };
    let (eye, target) = (Vec3::new(1.0, 1.35, 1.75), Vec3::new(0.95, 1.3, 0.45));
    let image = gpu.render(&mirror_among_cubes(eye, target), 1280, 720).unwrap();
    keep_picture(&image, "mirror_among_cubes_hidden_floor");
    let without = gpu.render(&mirror_among_cubes_with(eye, target, false), 1280, 720).unwrap();
    // Left of the red cube's reflection, below where its top shows: the floor behind it, and the
    // floor the middle sees in front of it.
    let mut differences: Vec<u32> = Vec::new();
    for y in (470..650).step_by(2) {
        for x in (470..572).step_by(2) {
            let (with, bare) = (image.pixel(x, y).unwrap(), without.pixel(x, y).unwrap());
            if !red(with) {
                differences.push((0..3).map(|c| u32::from(with[c].abs_diff(bare[c]))).max().unwrap_or(0));
            }
        }
    }
    assert!(differences.len() > 2000, "the floor shows: {}", differences.len());
    differences.sort_unstable();
    let most = differences[differences.len() * 9 / 10];
    assert!(most <= 6, "nine in ten of the floor's pixels there are within {most} levels of the floor without the cube");
}

/// Twelve mirror balls in a ring, seen from outside it: more shiny objects than reflect pictures
/// of their own ([`bayleaf_render::MAX_OBJECT_REFLECTIONS`]), the two furthest of those that do as
/// far from the camera as the two nearest of those that do not (one on each side, mirrored).
fn ring_of_mirror_balls() -> Scene {
    let mut scene = Scene::new();
    let env = json!({"skyColor": [0.25, 0.45, 0.85], "horizonColor": [0.75, 0.8, 0.88], "groundColor": [0.25, 0.22, 0.2], "ambient": 1, "showSky": true});
    object(&mut scene, "environment", env, [0.0; 3], [0.0; 3]);
    let floor =
        object(&mut scene, "mesh", json!({"model": "shapes/Plane.glb", "color": [0.4, 0.4, 0.4, 1], "metallic": 0, "roughness": 0.8}), [0.0; 3], [0.0; 3]);
    scene.set_component(floor, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [30, 1, 30]})).unwrap();
    for k in 0..12 {
        let turn = (k as f32 * 30.0).to_radians();
        let ball = json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0.05});
        let id = object(&mut scene, "mesh", ball, [0.0; 3], [0.0; 3]);
        scene
            .set_component(id, "transform", json!({"position": [6.0 * turn.sin(), 0.6, 6.0 * turn.cos()], "rotation": [0, 0, 0], "scale": [1.2, 1.2, 1.2]}))
            .unwrap();
    }
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 3}), [0.0; 3], [-40.0, -35.0, 0.0]);
    scene
}

/// With more shiny objects than reflect pictures of their own, a camera swaying a little does not
/// make two seen about as large take turns: each turn would draw the newcomer's six pictures again
/// and switch both reflections, a flicker.
#[test]
fn shiny_objects_past_the_most_do_not_take_turns_as_the_camera_sways() {
    let Some(gpu) = gpu() else { return };
    let scene = ring_of_mirror_balls();
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let mut captured = Vec::new();
    for step in 0..16 {
        // Side to side by a few centimetres, looking at the ring's middle: the two balls each side
        // of the furthest reflecting ones are by turns the nearer.
        let sway = if step % 2 == 0 { 0.04 } else { -0.04 };
        let eye = Vec3::new(sway, 2.5, 13.0);
        let frame = extract(&scene, CameraView::look_at(eye, Vec3::new(0.0, 0.5, 0.0), 60.0, 1.0), OPTIONS);
        renderer.render(&gpu.device, &gpu.queue, &target, &frame);
        let stats = renderer.stats();
        assert_eq!(stats.object_reflections as usize, bayleaf_render::MAX_OBJECT_REFLECTIONS, "as many as may, every frame");
        captured.push(stats.objects_captured);
    }
    assert_eq!(captured[0] as usize, bayleaf_render::MAX_OBJECT_REFLECTIONS, "the first frame draws each one's pictures");
    let again: u32 = captured[1..].iter().sum();
    assert!(again <= 1, "pictures drawn again as the camera swayed, frame by frame: {captured:?}");
}

/// Two views of the ring drawn by turns with one renderer, as the editor draws its camera preview
/// after the Scene view, each showing best shiny objects the other does not: once both have drawn
/// their objects' pictures (and the maps have grown to hold both), neither draws the other's out.
#[test]
fn two_views_drawn_by_turns_keep_both_their_shiny_objects_pictures() {
    let Some(gpu) = gpu() else { return };
    let scene = ring_of_mirror_balls();
    let mut renderer = bayleaf_render::Renderer::new(&gpu.device, PATHS);
    let target = bayleaf_render::RenderTarget::new(&gpu.device, 64, 64);
    let front = extract(&scene, CameraView::look_at(Vec3::new(0.0, 2.5, 13.0), Vec3::new(0.0, 0.5, 0.0), 60.0, 1.0), OPTIONS);
    let back = extract(&scene, CameraView::look_at(Vec3::new(0.0, 2.5, -13.0), Vec3::new(0.0, 0.5, 0.0), 60.0, 1.0), OPTIONS);
    let mut captured = Vec::new();
    for _ in 0..6 {
        for frame in [&front, &back] {
            renderer.render(&gpu.device, &gpu.queue, &target, frame);
            captured.push(renderer.stats().objects_captured);
        }
    }
    assert!(captured[0] > 0 && captured[1] > 0, "each view draws its objects' pictures first: {captured:?}");
    // The maps grow once to hold both views' pictures, which may draw some of them again.
    assert!(captured[4..].iter().all(|n| *n == 0), "then neither draws them again: {captured:?}");
}

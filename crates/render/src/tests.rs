use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec2, Vec3};
use bayleaf_scene::Scene;
use serde_json::json;

use bayleaf_graph::{Graph, Link, PinRef};

use crate::material::{CATALOG, compile};
use crate::{CameraView, FrameOptions, Viewport, extract, pick, scene_camera};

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

#[test]
fn pick_returns_the_nearest_object_under_the_point() {
    let mut scene = Scene::new();
    let far = mesh(&mut scene, "cube", [0.0, 0.0, -5.0]);
    let near = mesh(&mut scene, "sphere", [0.0, 0.0, -2.0]);
    let aside = mesh(&mut scene, "cube", [4.0, 0.0, -2.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::new(0.0, 0.0, -1.0), 60.0, 1.0);
    let frame = extract(&scene, camera, OPTIONS);
    assert_eq!(pick(&frame, Vec2::ZERO), Some(near));
    scene.delete_object(near).unwrap();
    let frame = extract(&scene, camera, OPTIONS);
    assert_eq!(pick(&frame, Vec2::ZERO), Some(far));
    assert_eq!(pick(&frame, Vec2::new(0.0, 0.95)), None);
    assert!(scene.contains(aside));
}

/// What the Scene view hides is not in its frame, so a click goes through a hidden object (and
/// what is under it) to the one behind, and its light is gone too.
#[test]
fn a_hidden_object_and_what_is_under_it_are_left_out_and_a_click_goes_through_them() {
    let mut scene = Scene::new();
    let far = mesh(&mut scene, "cube", [0.0, 0.0, -5.0]);
    let near = mesh(&mut scene, "sphere", [0.0, 0.0, -2.0]);
    let lamp = object(&mut scene, "pointLight", json!({"color": [1, 1, 1], "intensity": 2, "range": 5}), [0.0; 3], [0.0; 3]);
    scene.reparent(lamp, Some(near), None).unwrap();
    // A light of its own, so the scene never falls back to a light made up for it.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-90.0, 0.0, 0.0]);
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::new(0.0, 0.0, -1.0), 60.0, 1.0);
    let shown = extract(&scene, camera, OPTIONS);
    assert_eq!((pick(&shown, Vec2::ZERO), shown.lights.len()), (Some(near), 2));
    let options = FrameOptions { hidden: [near].into(), ..OPTIONS };
    let hidden = extract(&scene, camera, options);
    assert_eq!(pick(&hidden, Vec2::ZERO), Some(far), "the click meets the cube behind");
    assert_eq!(hidden.lights.len(), 1, "the light under the hidden sphere is left out too");
    assert!(hidden.items.iter().all(|i| i.object != near));
}

#[test]
fn light_direction_follows_the_object_rotation() {
    let mut scene = Scene::new();
    // Rotated −90° about X, the light's −Z axis points straight down.
    object(&mut scene, "directionalLight", json!({"color": [1, 1, 1], "intensity": 2}), [0.0; 3], [-90.0, 0.0, 0.0]);
    let frame = extract(&scene, CameraView::framing(bayleaf_core::math::DVec3::ZERO, 1.0, 1.0), OPTIONS);
    assert_eq!(frame.lights.len(), 1);
    assert!(frame.lights[0].direction.dot(Vec3::NEG_Y) > 0.99);
}

#[test]
fn sprites_are_unlit_transparent_and_sized() {
    let mut scene = Scene::new();
    object(&mut scene, "sprite", json!({"color": [1, 0, 0, 1], "size": [3, 1]}), [0.0; 3], [0.0; 3]);
    let frame = extract(&scene, CameraView::framing(bayleaf_core::math::DVec3::ZERO, 1.0, 1.0), OPTIONS);
    let sprite = &frame.items[0];
    assert!(sprite.unlit && sprite.is_transparent());
    assert!(sprite.model.x_axis.length() > sprite.model.y_axis.length());
}

#[test]
fn the_first_camera_object_is_the_scene_camera() {
    let mut scene = Scene::new();
    assert!(scene_camera(&scene, Viewport::shape(1.0)).is_none());
    object(&mut scene, "camera", json!({"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 100}), [0.0, 5.0, 0.0], [0.0; 3]);
    let view = scene_camera(&scene, Viewport::shape(1.0)).unwrap();
    assert!(view.eye().distance(bayleaf_core::math::DVec3::new(0.0, 5.0, 0.0)) < 1e-5);
}

#[test]
fn a_cutscene_s_live_camera_shows_blending_from_the_one_before_and_objects_turned_off_are_not_drawn() {
    let mut scene = Scene::new();
    let lens = json!({"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 100});
    let first = object(&mut scene, "camera", lens.clone(), [0.0, 0.0, 0.0], [0.0; 3]);
    let second = object(&mut scene, "camera", lens, [10.0, 0.0, 0.0], [0.0; 3]);
    let eye = |scene: &Scene| scene_camera(scene, Viewport::shape(1.0)).unwrap().eye();
    assert_eq!(crate::camera_object(&scene), Some(first));
    scene.set_live_camera(Some(bayleaf_scene::LiveCamera { camera: second, from: None, blend: 1.0 }));
    assert_eq!(crate::camera_object(&scene), Some(second), "the live camera is the one the game shows");
    assert!((eye(&scene).x - 10.0).abs() < 1e-5);
    scene.set_live_camera(Some(bayleaf_scene::LiveCamera { camera: second, from: Some(first), blend: 0.25 }));
    let x = eye(&scene).x;
    assert!(x > 1.0 && x < 4.0, "a quarter of the way from the first camera: {x}");

    let shown = mesh(&mut scene, "cube", [0.0, 0.0, -3.0]);
    let parent = mesh(&mut scene, "cube", [3.0, 0.0, -3.0]);
    let child = scene.create_object(Some(parent), "Child").unwrap();
    scene.add_component(child, "mesh").unwrap();
    let drawn = |scene: &Scene| extract(scene, CameraView::framing(DVec3::ZERO, 5.0, 1.0), OPTIONS).items.len();
    let all = drawn(&scene);
    scene.set_off(parent, true);
    assert_eq!(drawn(&scene), all - 2, "an object turned off is not drawn, nor what is under it");
    assert!(scene.contains(shown) && scene.is_shown(shown));
    scene.set_off(parent, false);
    assert_eq!(drawn(&scene), all);
}

#[test]
fn an_object_switched_off_is_not_drawn_nor_lights_nor_shows_the_game_through_its_camera() {
    let mut scene = Scene::new();
    let lens = json!({"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 100});
    let first = object(&mut scene, "camera", lens.clone(), [0.0, 0.0, 0.0], [0.0; 3]);
    let second = object(&mut scene, "camera", lens, [10.0, 0.0, 0.0], [0.0; 3]);
    let room = mesh(&mut scene, "cube", [3.0, 0.0, -3.0]);
    let inside = scene.create_object(Some(room), "Lamp").unwrap();
    scene.add_component(inside, "mesh").unwrap();
    scene.add_component(inside, "pointLight").unwrap();
    // A light of its own, so the scene never falls back to a light made up for it.
    let sun = scene.create_object(None, "Sun").unwrap();
    scene.add_component(sun, "directionalLight").unwrap();
    let frame = |scene: &Scene| extract(scene, CameraView::framing(DVec3::ZERO, 5.0, 1.0), OPTIONS);
    let (items, lights) = (frame(&scene).items.len(), frame(&scene).lights.len());
    scene.set_active(room, false).unwrap();
    let off = frame(&scene);
    assert!(off.items.len() < items && !off.items.iter().any(|i| i.object == inside), "the room and what is in it are not drawn");
    assert!(off.lights.len() < lights, "a light under an object switched off lights nothing");
    scene.set_active(room, true).unwrap();
    assert_eq!(frame(&scene).items.len(), items);
    scene.set_active(first, false).unwrap();
    assert_eq!(crate::camera_object(&scene), Some(second), "the game shows the first camera switched on");
}

#[test]
fn a_camera_with_pixels_per_unit_shows_whole_screen_pixels_and_moves_by_them() {
    use bayleaf_core::math::DMat4;
    use bayleaf_scene::components::{Camera, Projection};
    let camera = Camera { projection: Projection::Orthographic, size: 5.0, pixels_per_unit: 16.0, ..Camera::default() };
    let viewport = Viewport::new(640.0, 360.0);
    let view_at = |x: f64| CameraView::from_camera(DMat4::from_translation(DVec3::new(x, 0.0, 10.0)), &camera, viewport);
    let view = view_at(0.0);
    let half_height = 1.0 / view.proj.y_axis.y;
    assert!(half_height >= camera.size - 1e-4, "it still shows the camera's size");
    // Screen pixels per image pixel: a whole number.
    let scale = viewport.height / (2.0 * half_height * camera.pixels_per_unit);
    assert!(scale >= 1.0 && (scale - scale.round()).abs() < 1e-3);
    // A small move lands on the screen-pixel grid: between two places one screen pixel apart.
    let step = 1.0 / f64::from(scale.round() * camera.pixels_per_unit);
    let moved = view_at(step * 0.3).eye().x;
    assert!((moved / step - (moved / step).round()).abs() < 1e-6);
    let plain = Camera { pixels_per_unit: 0.0, ..camera.clone() };
    let free = CameraView::from_camera(DMat4::from_translation(DVec3::new(step * 0.3, 0.0, 10.0)), &plain, viewport);
    assert!((free.eye().x - step * 0.3).abs() < 1e-9, "without pixels per unit the camera stays where it is");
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
            link(&mut g, image, "alpha", out, "metallic");
        }
        // The output's Normal too, so the bent normal is compiled.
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
    // added into it, so each one is compiled.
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
fn a_material_using_every_node_compiles() {
    let graph = every_node_material();
    let compiled = compile(&graph).unwrap_or_else(|p| panic!("{p:?}"));
    // Custom Lighting Output is the other output: a material has one, so it has its own test.
    for def in CATALOG.nodes.iter().filter(|d| d.kind != "output" && d.kind != "customLighting") {
        assert!(graph.nodes.iter().any(|n| n.kind == def.kind), "{} is not in the test graph", def.kind);
    }
    assert!(compiled.animated, "the graph uses Time");
}

/// A changed number or colour changes only the material's values, not its shader, so dragging
/// one in the editor needs no new pipelines.
#[test]
fn a_changed_value_keeps_the_shader_and_changes_the_values() {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    let number = g.add_node(&CATALOG, "number", [0.0, 0.0]).unwrap();
    link(&mut g, number, "value", out, "roughness");
    g.set_value(&CATALOG, out, "baseColor", json!([0.2, 0.4, 0.6])).unwrap();
    g.set_value(&CATALOG, number, "value", json!(0.25)).unwrap();
    let before = compile(&g).unwrap();
    g.set_value(&CATALOG, number, "value", json!(0.75)).unwrap();
    g.set_value(&CATALOG, out, "baseColor", json!([0.9, 0.1, 0.1])).unwrap();
    let after = compile(&g).unwrap();
    assert_eq!(before.surface, after.surface, "the same shader");
    assert_eq!(before.key, after.key);
    assert_ne!(before.values_key, after.values_key, "other values");
    assert!(after.values.iter().any(|v| v[0] == 0.75) && after.values.iter().any(|v| v[..3] == [0.9, 0.1, 0.1]), "{:?}", after.values);
}

#[test]
fn a_vector_into_a_number_input_is_a_problem_on_that_node() {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    let position = g.add_node(&CATALOG, "position", [0.0, 0.0]).unwrap();
    let add = g.add_node(&CATALOG, "add", [0.0, 0.0]).unwrap();
    link(&mut g, position, "position", add, "a");
    // Add gives a vector here, so linking it into a number input is refused.
    let into_roughness = Link { from: PinRef::new(add, "result"), to: PinRef::new(out, "roughness") };
    assert!(g.connect(&CATALOG, into_roughness.clone()).is_err());
    // A file saved with such a link still opens, and the compiler names the node to mend.
    g.links.push(into_roughness);
    let g = Graph::from_json(&g.to_json(), &CATALOG).expect("it opens");
    let problems = compile(&g).unwrap_err();
    assert_eq!(problems[0].node, Some(out));
    assert!(problems[0].message.contains("Split Vector"), "{problems:?}");
}

#[test]
fn the_example_materials_compile() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo/materials");
    let mut seen = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "bmaterial") {
            continue;
        }
        let graph = Graph::from_json(&std::fs::read_to_string(&path).unwrap(), &CATALOG).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let compiled = compile(&graph).unwrap_or_else(|p| panic!("{}: {p:?}", path.display()));
        seen.push((path.file_stem().unwrap().to_string_lossy().into_owned(), compiled));
    }
    let toon = seen.iter().find(|(name, _)| name == "toon").map(|(_, m)| m).expect("the toon example ships");
    assert!(
        toon.outline.is_some() && toon.surface.contains("CUSTOM_LIGHTING: bool = true") && toon.surface.contains("EACH_LIGHT: bool = true"),
        "it shows the stylised nodes together"
    );
}

/// A toon material whose Each Light Output gives each light a hard band in its own colour, and
/// whose Custom Lighting Output shows their sum: (output, Each Light Output, This Light).
fn banded_each_light() -> (Graph, u32, u32, u32) {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let sum = g.add_node(&CATALOG, "eachLightSum", [0.0, 0.0]).unwrap();
    link(&mut g, sum, "color", out, "color");
    let each = g.add_node(&CATALOG, "eachLightOutput", [0.0, 0.0]).unwrap();
    let light = g.add_node(&CATALOG, "thisLight", [0.0, 0.0]).unwrap();
    let band = g.add_node(&CATALOG, "step", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, band, "edge", json!(0.3)).unwrap();
    link(&mut g, light, "nDotL", band, "value");
    let colored = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    link(&mut g, band, "result", colored, "a");
    link(&mut g, light, "color", colored, "b");
    link(&mut g, colored, "result", each, "color");
    (g, out, each, light)
}

#[test]
fn the_each_light_part_reads_only_this_light_and_the_rest_only_its_sum() {
    let (g, out, each, light) = banded_each_light();
    let compiled = compile(&g).unwrap_or_else(|p| panic!("{p:?}"));
    assert!(compiled.surface.contains("EACH_LIGHT: bool = true") && compiled.surface.contains("fn bl_each_light"), "{}", compiled.surface);
    assert!(compiled.lights && compiled.in_2d().is_err(), "it reads the 3D lights, which sprites do not take");

    // This Light read outside the part run for each light: refused, naming it.
    let mut outside = g.clone();
    outside.links.retain(|l| l.to.node != out);
    let times = outside.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
    link(&mut outside, light, "nDotL", times, "a");
    link(&mut outside, times, "result", out, "color");
    let problems = compile(&outside).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(light) && p.message.contains("Each Light Output")), "{problems:?}");

    // An image, or another Lights node, in the part run for each light: refused, naming it.
    for kind in ["texture", "mainLight", "allLights", "ambientLight", "litSurface"] {
        let mut inside = g.clone();
        inside.links.retain(|l| l.to.node != each);
        let node = inside.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
        if kind == "texture" {
            inside.set_value(&CATALOG, node, "image", json!("ramp.png")).unwrap();
        }
        let pin = CATALOG.get(kind).unwrap().outputs.iter().find(|p| p.ty == bayleaf_graph::PinType::Color).unwrap().name;
        link(&mut inside, node, pin, each, "color");
        let problems = compile(&inside).unwrap_err();
        assert!(problems.iter().any(|p| p.node == Some(node) && p.message.contains("each light")), "{kind}: {problems:?}");
    }

    // A sum with nothing to add up, and an output nothing reads: each said on its node.
    let mut alone = g.clone();
    alone.remove_node(each).unwrap();
    let sum = alone.nodes.iter().find(|n| n.kind == "eachLightSum").unwrap().id;
    let problems = compile(&alone).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(sum)), "{problems:?}");
    let mut unread = g.clone();
    unread.links.retain(|l| l.to.node != out);
    let problems = compile(&unread).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(each) && p.message.contains("Each Light Sum")), "{problems:?}");
}

/// A toon material that bands a normal-mapped surface: a normal map into the Custom Lighting
/// Output's Normal, and Lit Surface's light cut into bands as its colour. The normal is bent in a
/// function of its own, which the shader runs before the lights that read it.
#[test]
fn a_custom_lighting_normal_is_bent_before_the_lights_and_nothing_lit_leads_into_it() {
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "customLighting", [0.0, 0.0]).unwrap();
    let image = g.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, image, "image", json!("bumps.png")).unwrap();
    let map = g.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
    link(&mut g, image, "color", map, "color");
    link(&mut g, map, "normal", out, "normal");
    let lit = g.add_node(&CATALOG, "litSurface", [0.0, 0.0]).unwrap();
    let bands = g.add_node(&CATALOG, "posterize", [0.0, 0.0]).unwrap();
    link(&mut g, lit, "strength", bands, "value");
    link(&mut g, bands, "result", out, "color");
    let compiled = compile(&g).unwrap_or_else(|p| panic!("{p:?}"));
    let bent = compiled.surface.split("fn bl_surface_normal").nth(1).expect("the normal has its own function");
    assert!(compiled.surface.contains("BENT_NORMAL: bool = true") && bent.contains("textureSample"), "{}", compiled.surface);
    assert!(compiled.lights && compiled.in_2d().is_err(), "Lit Surface lights it in the 3D lights, which sprites do not take");
    // Left flat, the shader keeps its own normal.
    let mut flat = g.clone();
    flat.links.retain(|l| l.to.node != out || l.to.pin != "normal");
    assert!(compile(&flat).unwrap().surface.contains("BENT_NORMAL: bool = false"));

    // What reads the lights cannot lead into the Normal, which the lights are worked out from.
    for kind in ["allLights", "ambientLight", "litSurface"] {
        let mut lit_normal = g.clone();
        let node = lit_normal.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
        link(&mut lit_normal, node, "strength", map, "strength");
        let problems = compile(&lit_normal).unwrap_err();
        assert!(problems.iter().any(|p| p.node == Some(node) && p.message.contains("Normal")), "{kind}: {problems:?}");
    }
}

#[test]
fn what_an_outline_goes_round_is_its_own_shader() {
    use crate::material::OutlineAround;
    let mut g = Graph::empty(&CATALOG);
    let out = g.add_node(&CATALOG, "output", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, out, "outlineWidth", json!(0.05)).unwrap();
    let edges = compile(&g).unwrap();
    assert_eq!(edges.outline.map(|o| o.around), Some(OutlineAround::VisibleEdges), "unset, it goes round the visible edges as before");
    let mut keys = vec![edges.key];
    for (word, around) in [("Visible Part", OutlineAround::VisiblePart), ("Whole Shape", OutlineAround::WholeShape)] {
        g.set_value(&CATALOG, out, "outlineAround", json!(word)).unwrap();
        let banded = compile(&g).unwrap();
        assert_eq!(banded.outline.map(|o| o.around), Some(around));
        // The path keeps one set of pipelines per key: drawn another way, it needs another key.
        assert!(!keys.contains(&banded.key), "{word} has a shader of its own");
        keys.push(banded.key);
    }
}

/// Post-processing assets by path, and no other files.
struct Posts(std::collections::HashMap<&'static str, std::sync::Arc<bayleaf_scene::post::PostProcessing>>);

impl crate::AssetSource for Posts {
    fn material(&mut self, _: &str) -> Option<std::sync::Arc<crate::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn post(&mut self, path: &str) -> Option<std::sync::Arc<bayleaf_scene::post::PostProcessing>> {
        self.0.get(path).cloned()
    }
}

fn post_asset(value: serde_json::Value) -> std::sync::Arc<bayleaf_scene::post::PostProcessing> {
    std::sync::Arc::new(serde_json::from_value(value).unwrap())
}

/// The post-processing a frame seen from `eye` gets.
fn post_at(scene: &Scene, posts: &mut Posts, eye: [f32; 3]) -> crate::PostSettings {
    let camera = CameraView::look_at(Vec3::from(eye), Vec3::from(eye) + Vec3::NEG_Z, 60.0, 1.0);
    crate::extract_with(scene, camera, OPTIONS, posts).post
}

fn effects_area(scene: &mut Scene, post: &str, at: [f32; 3], strength: f32, priority: i32) -> StableId {
    let area = json!({"postProcessing": post, "size": [10, 10, 10], "fadeDistance": 4, "strength": strength, "priority": priority});
    object(scene, "effectsArea", area, at, [0.0; 3])
}

#[test]
fn an_effects_area_blends_its_effects_in_as_the_eye_comes_near_and_over_lower_priorities() {
    let mut posts = Posts(
        [
            ("base.bpost", post_asset(json!({"vignette": {"enabled": true, "strength": 0.2, "smoothness": 0.5}}))),
            ("cave.bpost", post_asset(json!({"vignette": {"enabled": true, "strength": 0.8, "smoothness": 0.5}, "depthFog": {"enabled": true, "color": [0, 0, 0], "start": 1, "end": 10}}))),
            ("grey.bpost", post_asset(json!({"color": {"enabled": true, "contrast": 1, "saturation": 0}, "vignette": {"enabled": true, "strength": 0.0, "smoothness": 0.5}}))),
        ]
        .into(),
    );
    let mut scene = Scene::new();
    let mut settings = scene.settings().clone();
    settings.post_processing = "base.bpost".to_owned();
    scene.set_settings(settings).unwrap();
    effects_area(&mut scene, "cave.bpost", [0.0; 3], 1.0, 0);

    let far = post_at(&scene, &mut posts, [50.0, 0.0, 0.0]);
    assert!((far.vignette - 0.2).abs() < 1e-6 && far.fog.is_none(), "far away the scene's own: {far:?}");
    let inside = post_at(&scene, &mut posts, [1.0, 2.0, 3.0]);
    assert!((inside.vignette - 0.8).abs() < 1e-6 && inside.fog.is_some() && (inside.fog_amount - 1.0).abs() < 1e-6, "inside the area's: {inside:?}");
    let edge = post_at(&scene, &mut posts, [7.0, 0.0, 0.0]);
    assert!(edge.vignette > far.vignette && edge.vignette < inside.vignette, "halfway through the fade, between: {}", edge.vignette);
    assert!(edge.fog_amount > 0.0 && edge.fog_amount < 1.0, "its fog fades in: {}", edge.fog_amount);

    // A weaker area at the same place goes part of the way; a higher priority one wins where they overlap.
    let mut weak = Scene::new();
    effects_area(&mut weak, "cave.bpost", [0.0; 3], 0.5, 0);
    let half = post_at(&weak, &mut posts, [0.0; 3]);
    assert!(half.vignette > 0.0 && half.vignette < 0.8, "{}", half.vignette);
    effects_area(&mut scene, "grey.bpost", [0.0; 3], 1.0, 5);
    effects_area(&mut scene, "cave.bpost", [0.0; 3], 1.0, -5);
    let overlap = post_at(&scene, &mut posts, [0.0; 3]);
    assert!(overlap.saturation.abs() < 1e-6 && overlap.vignette.abs() < 1e-6, "the highest priority blends last: {overlap:?}");
}

#[test]
fn a_cutscenes_post_processing_keys_go_over_the_scenes_and_its_areas_as_the_project_allows() {
    let mut posts = Posts([("base.bpost", post_asset(json!({"bloom": {"enabled": true, "strength": 0.5, "threshold": 2.0}})))].into());
    let mut scene = Scene::new();
    let mut settings = scene.settings().clone();
    settings.post_processing = "base.bpost".to_owned();
    scene.set_settings(settings).unwrap();
    let own = post_at(&scene, &mut posts, [0.0; 3]);
    scene.set_post_keys(bayleaf_scene::post::PostKeys { bloom: Some(3.0), saturation: Some(0.0), vignette: Some(0.7), ..Default::default() });
    let keyed = post_at(&scene, &mut posts, [0.0; 3]);
    assert!(keyed.bloom > own.bloom && keyed.saturation < own.saturation && keyed.vignette > own.vignette, "{own:?} then {keyed:?}");
    assert!((keyed.bloom_threshold - own.bloom_threshold).abs() < 1e-6, "the asset's other settings stay");
    assert!((keyed.exposure - own.exposure).abs() < 1e-6, "a value without a track stays the picture's");
    let options = FrameOptions {
        effects: crate::Effects { allowed: crate::EffectsAllowed { color: false, ..crate::EffectsAllowed::ALL }, ..OPTIONS.effects },
        ..OPTIONS
    };
    let camera = CameraView::look_at(Vec3::ZERO, Vec3::NEG_Z, 60.0, 1.0);
    let barred = crate::extract_with(&scene, camera, options, &mut posts).post;
    assert!((barred.saturation - own.saturation).abs() < 1e-6, "an effect the project turns off stays off");
    scene.set_post_keys(bayleaf_scene::post::PostKeys::default());
    assert!((post_at(&scene, &mut posts, [0.0; 3]).bloom - own.bloom).abs() < 1e-6, "cleared, the picture's own again");
}

#[test]
fn a_shape_s_file_the_project_lacks_draws_as_the_engine_s_own_shape_and_says_so() {
    let dir = std::env::temp_dir().join(format!("bayleaf-shape-file-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("shapes")).unwrap();
    let mut materials = crate::MaterialLibrary::new();
    let mut cache = bayleaf_assets::AssetCache::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut scene = Scene::new();
    let ball = mesh(&mut scene, "sphere", [0.0; 3]);
    let camera = CameraView::framing(DVec3::ZERO, 4.0, 1.0);
    let mut drawn = |scene: &Scene| {
        let mut assets = crate::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
        let frame = crate::extract_with(scene, camera, OPTIONS, &mut assets);
        let item = frame.items.iter().find(|i| i.object == ball).cloned().unwrap();
        (item, assets.warnings)
    };
    let (item, warnings) = drawn(&scene);
    assert!(item.mesh.is_none() && item.shape == bayleaf_scene::components::Shape::Sphere, "without the file, the engine's own sphere");
    assert!(warnings.iter().any(|w| w.contains("shapes/Sphere.glb") && w.contains("the engine's own sphere")), "{warnings:?}");
    // The project's file, once there, is what draws: it may be edited or replaced.
    let mut flat = (*bayleaf_assets::shapes::mesh("Plane").unwrap()).clone();
    flat.id = 0;
    std::fs::write(dir.join("shapes").join("Sphere.glb"), bayleaf_assets::shapes::write_glb(&flat, "Sphere")).unwrap();
    let (item, warnings) = drawn(&scene);
    assert_eq!(item.mesh.map(|m| m.indices.len()), Some(flat.indices.len()), "the file's triangles");
    assert!(warnings.is_empty(), "{warnings:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_s_morphs_are_drawn_as_its_animation_and_its_mesh_s_own_weights_set_them() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    let mut materials = crate::MaterialLibrary::new();
    let mut cache = bayleaf_assets::AssetCache::new();
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut assets = crate::FileAssets::new(files.clone(), &mut materials, &mut cache, &allow);
    let made = bayleaf_assets::load_model(&files.join("gltf-morph.gltf")).unwrap();
    let mut scene = Scene::new();
    let face = object(&mut scene, "mesh", json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "gltf-morph.gltf"}), [0.0; 3], [0.0; 3]);
    let camera = CameraView::framing(DVec3::ZERO, 4.0, 1.0);
    // The drawn corner's rise over the model as made, and the drawn mesh.
    let mut drawn = |scene: &Scene, time: f32| {
        let frame = crate::extract_with(scene, camera, FrameOptions { time, ..OPTIONS }, &mut assets);
        let mesh = frame.items.iter().find(|i| i.object == face).and_then(|i| i.mesh.clone()).unwrap();
        (mesh.positions[2][1] - made.positions[2][1], mesh)
    };

    // The file's weights: a quarter of a smile, moved in the bound pose skinning reads too.
    let (rise, mesh) = drawn(&scene, 0.0);
    assert!((rise - 0.25).abs() < 1e-4, "{rise}");
    let skeleton = made.skeleton.as_ref().unwrap();
    assert!((mesh.bound_pose(skeleton).0[2][1] - skeleton.positions[2][1] - 0.25).abs() < 1e-4);
    // Its Model Animation weighs them: all the way at the end of Talk.
    scene.add_component(face, "modelAnimation").unwrap();
    scene.set_component(face, "modelAnimation", json!({"animation": "Talk", "playing": true, "looping": false, "speed": 1})).unwrap();
    let (rise, _) = drawn(&scene, 2.0);
    assert!((rise - 1.0).abs() < 1e-4, "{rise}");
    // The Mesh's own weight holds it over the animation.
    let mut value = scene.component(face, "mesh").unwrap();
    value["morphs"] = json!({"Smile": 0.0});
    scene.set_component(face, "mesh", value).unwrap();
    let (rise, mesh) = drawn(&scene, 2.0);
    assert!(rise.abs() < 1e-4, "{rise}");
    assert!(mesh.positions[0][0] < made.positions[0][0] - 0.4, "Wide still follows the animation");
}

/// Images named by their path, and one sheet; nothing else.
struct Sheets;

impl crate::AssetSource for Sheets {
    fn material(&mut self, _: &str) -> Option<std::sync::Arc<crate::CompiledMaterial>> {
        None
    }
    fn image(&mut self, path: &str) -> Option<std::sync::Arc<bayleaf_assets::Image>> {
        let id = path.bytes().map(u64::from).sum();
        Some(std::sync::Arc::new(bayleaf_assets::Image::new(id, 2, 2, vec![255; 16])))
    }
    fn model(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn tile_set(&mut self, path: &str) -> Option<std::sync::Arc<bayleaf_scene::tiles::TileSet>> {
        // Tiles twice as tall as wide, tile 0 showing tiles 1 and 2 in turn, half a second each.
        if path == "tall.btileset" {
            let mut set = bayleaf_scene::tiles::TileSet::cut("sheet.png", 32, 64, [16, 32]).ok()?;
            let frame = |tile| bayleaf_scene::tiles::TileFrame { tile, seconds: 0.5 };
            set.animated = vec![bayleaf_scene::tiles::TileAnimation { tile: 0, frames: vec![frame(1), frame(2)] }];
            return Some(std::sync::Arc::new(set));
        }
        let normal = if path == "lit.btileset" { "sheet_normal.png" } else { "" };
        let mut set = bayleaf_scene::tiles::TileSet::cut("sheet.png", 32, 16, [16, 16]).ok()?;
        set.normal = normal.to_owned();
        // A sheet made from rendered frames: its own clip, and the feet as its pivot.
        if path == "feet.btileset" {
            set.clips = vec![bayleaf_scene::components::SpriteClip { name: "Idle".to_owned(), frames: vec![1], rate: 1.0, events: Vec::new() }];
            set.pivot = [0.5, 0.0];
        }
        Some(std::sync::Arc::new(set))
    }
}

#[test]
fn a_sprite_s_normal_map_is_drawn_from_its_own_field_its_sheet_or_its_tile_set() {
    let mut scene = Scene::new();
    let plain = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "image": "a.png"}), [0.0; 3], [0.0; 3]);
    let own =
        object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "image": "a.png", "normal": "a_normal.png"}), [2.0, 0.0, 0.0], [0.0; 3]);
    let sheet = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "normal": "a_normal.png"}), [4.0, 0.0, 0.0], [0.0; 3]);
    scene.add_component(sheet, "spriteAnimation").unwrap();
    let clip = json!({"name": "Walk", "frames": [0, 1], "rate": 2});
    scene
        .set_component(sheet, "spriteAnimation", json!({"sheet": "lit.btileset", "clips": [clip], "clip": "", "playing": true, "looping": true, "speed": 1}))
        .unwrap();
    let flat_sheet = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "normal": "a_normal.png"}), [6.0, 0.0, 0.0], [0.0; 3]);
    scene.add_component(flat_sheet, "spriteAnimation").unwrap();
    scene
        .set_component(
            flat_sheet,
            "spriteAnimation",
            json!({"sheet": "flat.btileset", "clips": [clip], "clip": "", "playing": true, "looping": true, "speed": 1}),
        )
        .unwrap();
    let map = object(
        &mut scene,
        "tileMap",
        json!({"tileSet": "lit.btileset", "cellSize": [1, 1], "cells": [[0, 0, 1]], "color": [1, 1, 1, 1]}),
        [0.0, 3.0, 0.0],
        [0.0; 3],
    );
    let frame = crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), OPTIONS, &mut Sheets);
    let slots = |id: StableId| {
        let item = frame.items.iter().find(|i| i.object == id).unwrap();
        item.textures.iter().map(|t| t.as_ref().map(|i| i.id)).collect::<Vec<_>>()
    };
    let id = |path: &str| Some(path.bytes().map(u64::from).sum::<u64>());
    assert_eq!(slots(plain), vec![id("a.png")], "no normal map: the image alone, and the shader's flat default");
    assert_eq!(slots(own), vec![id("a.png"), None, id("a_normal.png")], "its own, in slot 2");
    assert_eq!(slots(sheet), vec![id("sheet.png"), None, id("sheet_normal.png")], "the sheet's own wins over the sprite's");
    assert_eq!(slots(flat_sheet), vec![id("sheet.png"), None, id("a_normal.png")], "a sheet without one keeps the sprite's");
    assert_eq!(slots(map), vec![id("sheet.png"), None, id("sheet_normal.png")], "a tile map's tiles take their tile set's");
}

#[test]
fn a_tile_map_draws_its_visible_layers_tinted_its_animated_tiles_by_the_clock_and_tall_tiles_back_rows_first() {
    let mut scene = Scene::new();
    let layers = json!([
        {"name": "Ground", "cells": [[0, 0, 0], [1, 1, 3]]},
        {"name": "Hidden", "visible": false, "cells": [[0, 0, 3]]},
        {"name": "Shade", "color": [1, 0, 0, 0.5], "cells": [[0, 0, 3]]}
    ]);
    let map = object(
        &mut scene,
        "tileMap",
        json!({"tileSet": "tall.btileset", "cellSize": [2, 1], "color": [1, 1, 1, 1], "grid": "isometric", "tileLayers": layers}),
        [0.0; 3],
        [0.0; 3],
    );
    let set = bayleaf_scene::tiles::TileSet::cut("sheet.png", 32, 64, [16, 32]).unwrap();
    let at = |time: f32| crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), FrameOptions { time, ..OPTIONS }, &mut Sheets);
    let frame = at(0.0);
    let tiles: Vec<&crate::DrawItem> = frame.items.iter().filter(|i| i.object == map).collect();
    assert_eq!(tiles.len(), 3, "the hidden layer draws nothing");
    let order = |i: &crate::DrawItem| i.sprite.map(|s| s.tile_order);
    let (front, back, shade) = (tiles[0], tiles[1], tiles[2]);
    assert!(order(back) < order(front), "the cell farther up draws first: {:?} {:?}", order(back), order(front));
    assert!(order(front) < order(shade), "a later layer draws over the ones before");
    assert_eq!(shade.color, bayleaf_core::math::Vec4::new(1.0, 0.0, 0.0, 0.5), "tinted and faded by its layer");
    let (width, height) = (front.model.x_axis.length(), front.model.y_axis.length());
    assert!((width - 2.0).abs() < 1e-4 && (height - 4.0).abs() < 1e-4, "as wide as the cell, as tall as the tile is for that: {width} by {height}");
    let foot = front.model.transform_point3(Vec3::new(0.0, -0.5, 0.0));
    assert!(foot.y.abs() < 1e-4 && foot.x.abs() < 1e-4, "standing on the cell's lowest corner: {foot}");
    assert_eq!(Some(front.uv_rect), set.uv_rect(1), "the animated tile's first frame");
    let later = at(0.6);
    let shown = later.items.iter().find(|i| i.object == map).map(|i| i.uv_rect);
    assert_eq!(shown, set.uv_rect(2), "its second frame half a second on");
}

#[test]
fn a_sheet_s_pivot_stands_on_the_object_and_its_own_clips_play_when_the_sprite_has_none() {
    let mut scene = Scene::new();
    let animated = |scene: &mut Scene, sheet: &str, at: [f32; 3]| {
        let id = object(scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [2, 4]}), at, [0.0; 3]);
        scene.add_component(id, "spriteAnimation").unwrap();
        scene.set_component(id, "spriteAnimation", json!({"sheet": sheet, "clips": [], "clip": "", "playing": true, "looping": true, "speed": 1})).unwrap();
        id
    };
    let feet = animated(&mut scene, "feet.btileset", [0.0; 3]);
    let centred = animated(&mut scene, "lit.btileset", [5.0, 0.0, 0.0]);
    let frame = crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), OPTIONS, &mut Sheets);
    let item = |id: StableId| frame.items.iter().find(|i| i.object == id).unwrap();
    let bottom = item(feet).model.transform_point3(Vec3::new(0.0, -0.5, 0.0));
    let middle = item(centred).model.transform_point3(Vec3::ZERO);
    assert!(bottom.y.abs() < 1e-4 && bottom.x.abs() < 1e-4, "the feet are where the object is: {bottom}");
    assert!((middle.truncate() - Vec2::new(5.0, 0.0)).length() < 1e-4, "a sheet without a pivot stays centred: {middle}");
    let sheet = bayleaf_scene::tiles::TileSet::cut("sheet.png", 32, 16, [16, 16]).unwrap();
    assert_eq!(Some(item(feet).uv_rect), sheet.uv_rect(1), "the sheet's own clip is the one played");
}

/// One model, "rock.glb": a sphere, with a cube and then a plane as its simpler levels.
struct Rocks(std::sync::Arc<bayleaf_assets::MeshData>);

impl Rocks {
    fn new() -> Self {
        let full = crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Sphere);
        let levels = vec![crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Cube), crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Plane)];
        Rocks(std::sync::Arc::new(bayleaf_assets::MeshData { levels, detail_size: bayleaf_assets::detail::DEFAULT_SIZE, ..(*full).clone() }))
    }
}

impl crate::AssetSource for Rocks {
    fn material(&mut self, _: &str) -> Option<std::sync::Arc<crate::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        Some(self.0.clone())
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        Some(self.0.clone())
    }
}

#[test]
fn shadow_casters_2d_give_their_outline_s_edges_counter_clockwise_once_a_light_casts_shadows() {
    let mut scene = Scene::new();
    let caster = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [2, 4]}), [3.0, 0.0, 0.0], [0.0; 3]);
    scene.add_component(caster, "shadowCaster2d").unwrap();
    let round = object(
        &mut scene,
        "collider2d",
        json!({"shape": "circle", "size": [2, 2], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false}),
        [-3.0, 0.0, 0.0],
        [0.0; 3],
    );
    scene.add_component(round, "shadowCaster2d").unwrap();
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let light = |shadows: &str| json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 5, "falloff": 1, "angle": 60, "softness": 0.3, "shadows": shadows});
    let lamp = object(&mut scene, "light2d", light("none"), [0.0; 3], [0.0; 3]);
    assert!(extract(&scene, camera, OPTIONS).shadow_edges2d.is_empty(), "no light casts shadows, so no edges are sent");

    scene.set_component(lamp, "light2d", light("hard")).unwrap();
    let edges = extract(&scene, camera, OPTIONS).shadow_edges2d;
    let area = |edges: &[[Vec2; 2]]| edges.iter().map(|[a, b]| a.perp_dot(*b)).sum::<f32>() * 0.5;
    let (boxed, circle): (Vec<[Vec2; 2]>, Vec<[Vec2; 2]>) = edges.iter().partition(|[a, _]| a.x > 0.0);
    assert_eq!(boxed.len(), 4, "the sprite's rectangle, without a collider: {boxed:?}");
    assert!((area(&boxed) - 8.0).abs() < 1e-3, "counter-clockwise round 2 by 4: {}", area(&boxed));
    assert!(circle.len() > 8 && area(&circle) > 3.0 && area(&circle) < std::f32::consts::PI, "the collider's circle, many-sided: {}", area(&circle));

    // Mirrored, the outline still goes counter-clockwise.
    scene.set_component(caster, "transform", json!({"position": [3, 0, 0], "rotation": [0, 0, 0], "scale": [-1, 1, 1]})).unwrap();
    let edges = extract(&scene, camera, OPTIONS).shadow_edges2d;
    let boxed: Vec<[Vec2; 2]> = edges.into_iter().filter(|[a, _]| a.x > 0.0).collect();
    assert!(area(&boxed) > 0.0, "{boxed:?}");
}

/// One tile set, whose tile 1 is solid.
struct SolidTiles;

impl crate::AssetSource for SolidTiles {
    fn material(&mut self, _: &str) -> Option<std::sync::Arc<crate::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn tile_set(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_scene::tiles::TileSet>> {
        let set = bayleaf_scene::tiles::TileSet::cut("tiles.png", 32, 16, [16, 16]).ok()?;
        Some(std::sync::Arc::new(bayleaf_scene::tiles::TileSet { solid: vec![1], ..set }))
    }
}

#[test]
fn a_tile_map_casts_from_the_outline_of_its_solid_tiles_and_each_edge_stops_its_caster_s_share_of_light() {
    let mut scene = Scene::new();
    // A row of three solid cells and a cell that is not solid, at x = 1 to 5.
    let map = json!({"tileSet": "tiles.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "cells": [[0, 0, 1], [1, 0, 1], [2, 0, 1], [3, 0, 0]]});
    let ground = object(&mut scene, "tileMap", map, [1.0, 0.0, 0.0], [0.0; 3]);
    scene.add_component(ground, "shadowCaster2d").unwrap();
    let glass = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1]}), [-3.0, 0.0, 0.0], [0.0; 3]);
    scene.add_component(glass, "shadowCaster2d").unwrap();
    scene.set_component(glass, "shadowCaster2d", json!({"opacity": 0.25})).unwrap();
    let light = json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 5, "falloff": 1, "angle": 60, "softness": 0.3, "shadows": "hard"});
    object(&mut scene, "light2d", light, [0.0, 3.0, 0.0], [0.0; 3]);
    let camera = CameraView::flat(DVec3::ZERO, 5.0, 1.0);
    let frame = crate::extract_with(&scene, camera, OPTIONS, &mut SolidTiles);
    let tiles: Vec<([Vec2; 2], f32)> =
        frame.shadow_edges2d.iter().copied().zip(frame.shadow_opacity2d.iter().copied()).filter(|([a, _], _)| a.x > 0.0).collect();
    assert_eq!(tiles.len(), 4, "the row's solid cells are one box, the other cell none: {tiles:?}");
    assert!(tiles.iter().any(|([a, b], _)| (*a - Vec2::new(1.0, 0.0)).length() < 1e-4 && (*b - Vec2::new(4.0, 0.0)).length() < 1e-4), "{tiles:?}");
    assert!(tiles.iter().all(|(_, opacity)| *opacity == 1.0), "a caster stops all light unless it says otherwise");
    let sprite: Vec<f32> = frame.shadow_edges2d.iter().zip(&frame.shadow_opacity2d).filter(|([a, _], _)| a.x < 0.0).map(|(_, o)| *o).collect();
    assert!(sprite.len() == 4 && sprite.iter().all(|o| *o == 0.25), "the sprite's edges let three quarters through: {sprite:?}");
    // Without its tile set a map casts nothing.
    let bare = extract(&scene, camera, OPTIONS);
    assert!(bare.shadow_edges2d.iter().all(|[a, _]| a.x < 0.0));
}

#[test]
fn a_model_far_away_or_small_on_screen_draws_a_simpler_level() {
    let mut rocks = Rocks::new();
    let mut scene = Scene::new();
    let rock = |scene: &mut Scene, z: f32, scale: f32| {
        let id = object(scene, "mesh", json!({"model": "rock.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}), [0.0, 0.0, z], [0.0; 3]);
        scene.set_component(id, "transform", json!({"position": [0, 0, z], "rotation": [0, 0, 0], "scale": [scale, scale, scale]})).unwrap();
        id
    };
    let near = rock(&mut scene, -2.0, 1.0);
    let middle = rock(&mut scene, -5.0, 1.0);
    let far = rock(&mut scene, -40.0, 1.0);
    let big_far = rock(&mut scene, -40.0, 10.0);
    let ids: Vec<u64> = std::iter::once(rocks.0.id).chain(rocks.0.levels.iter().map(|l| l.id)).collect();
    let level_of = |frame: &crate::Frame, id: StableId| {
        let drawn = frame.items.iter().find(|i| i.object == id).and_then(|i| i.mesh.clone()).unwrap().id;
        ids.iter().position(|level| *level == drawn).unwrap()
    };
    let camera = CameraView::look_at(Vec3::ZERO, Vec3::NEG_Z, 60.0, 1.0);
    let frame = crate::extract_with(&scene, camera, OPTIONS, &mut rocks);
    let levels = [near, middle, far, big_far].map(|id| level_of(&frame, id));
    assert_eq!((levels[0], levels[2]), (0, 2), "the full rock near, the simplest far: {levels:?}");
    assert!(levels[0] <= levels[1] && levels[1] <= levels[2], "simpler with distance: {levels:?}");
    assert!(levels[3] < levels[2], "a rock ten times larger stays fuller at the same distance: {levels:?}");
    // Seen straight on, distance does not shrink it.
    let flat = crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), OPTIONS, &mut rocks);
    assert_eq!(level_of(&flat, near), level_of(&flat, far), "in 2D only its size on screen counts");
}

#[test]
fn just_past_a_switch_the_fuller_level_fades_out_where_the_simpler_one_fades_in() {
    let mut rocks = Rocks::new();
    let mut scene = Scene::new();
    let id = object(&mut scene, "mesh", json!({"model": "rock.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}), [0.0; 3], [0.0; 3]);
    let (full, simpler) = (rocks.0.id, rocks.0.levels[0].id);
    let drawn = |rocks: &mut Rocks, distance: f32| {
        let camera = CameraView::look_at(Vec3::new(0.0, 0.0, distance), Vec3::ZERO, 60.0, 1.0);
        let frame = crate::extract_with(&scene, camera, OPTIONS, rocks);
        frame.items.iter().filter(|i| i.object == id).map(|i| (i.mesh.as_ref().unwrap().id, i.fade)).collect::<Vec<_>>()
    };
    // Walk the camera away until the simpler level first shows.
    let mut distance = 1.0;
    while !drawn(&mut rocks, distance).iter().any(|(mesh, _)| *mesh == simpler) {
        distance *= 1.01;
        assert!(distance < 1000.0, "the rock never gets simpler");
    }
    let both = drawn(&mut rocks, distance);
    assert_eq!(both.iter().map(|(mesh, _)| *mesh).collect::<Vec<_>>(), [simpler, full], "both levels, the one switched to first: {both:?}");
    let ([done, coming], [same, leaving]) = (both[0].1.unwrap(), both[1].1.unwrap());
    assert!(coming < 0.0 && leaving < 0.0 && coming != leaving, "one fades in and the other out: {both:?}");
    assert!(done == same && done < 0.5, "at the same point, just begun: {both:?}");
    // Further away the switch is further along, and then done.
    let further = drawn(&mut rocks, distance * 1.1);
    assert!(further.len() == 2 && further[0].1.unwrap()[0] > done, "further along: {further:?}");
    assert_eq!(drawn(&mut rocks, distance * 1.5), [(simpler, None)], "the switch is done");
}

#[test]
fn a_sprite_with_a_region_shows_only_that_part_of_its_image() {
    let mut scene = Scene::new();
    let whole = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "image": "a.png"}), [0.0; 3], [0.0; 3]);
    let part = json!({"color": [1, 1, 1, 1], "size": [1, 1], "image": "a.png", "region": {"x": 1, "y": 0, "width": 1, "height": 2}});
    let right = object(&mut scene, "sprite", part, [2.0, 0.0, 0.0], [0.0; 3]);
    let frame = crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), OPTIONS, &mut Sheets);
    let shown = |id: StableId| frame.items.iter().find(|i| i.object == id).unwrap().uv_rect;
    assert_eq!(shown(whole), crate::WHOLE_IMAGE);
    assert_eq!(shown(right), [0.5, 0.0, 0.5, 1.0], "the right half of the 2 by 2 image");
}

#[test]
fn a_sprite_s_material_is_drawn_unless_it_reads_3d_lights_which_is_said_and_left_out() {
    let dir = std::env::temp_dir().join(format!("bayleaf-sprite-material-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let plain = Graph::new(&CATALOG);
    std::fs::write(dir.join("plain.bmaterial"), plain.to_json()).unwrap();
    let mut lit = Graph::new(&CATALOG);
    let out = lit.nodes[0].id;
    let light = lit.add_node(&CATALOG, "mainLight", [0.0, 0.0]).unwrap();
    lit.connect(&CATALOG, Link { from: PinRef::new(light, "color"), to: PinRef::new(out, "baseColor") }).unwrap();
    std::fs::write(dir.join("lit.bmaterial"), lit.to_json()).unwrap();
    let drawn = |material: &str| {
        let mut scene = Scene::new();
        let id = scene.create_object(None, "Sprite").unwrap();
        scene.add_component(id, "sprite").unwrap();
        scene.set_component(id, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "material": material})).unwrap();
        let (mut materials, mut cache) = (crate::MaterialLibrary::new(), bayleaf_assets::AssetCache::new());
        let allow = |p: &std::path::Path| Ok(p.to_path_buf());
        let mut assets = crate::FileAssets::new(dir.clone(), &mut materials, &mut cache, &allow);
        let options = FrameOptions::DEFAULT;
        let frame = crate::extract_with(&scene, CameraView::flat(DVec3::new(0.0, 0.0, 0.0), 4.0, 1.0), options, &mut assets);
        let item = frame.items.iter().find(|i| i.sprite.is_some()).unwrap();
        (item.material.is_some(), assets.warnings)
    };
    let (with, warnings) = drawn("plain.bmaterial");
    assert!(with && warnings.is_empty(), "{warnings:?}");
    let (with, warnings) = drawn("lit.bmaterial");
    assert!(!with, "drawn as a plain sprite");
    assert!(warnings.iter().any(|w| w.contains("lit.bmaterial") && w.contains("Main Light")), "{warnings:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A face from craft-fonts (`CRAFT_FONTS_DIR`), or `None` with a note when there is no checkout.
fn craft_font(relative: &str) -> Option<std::path::PathBuf> {
    let Some(dir) = std::env::var_os("CRAFT_FONTS_DIR").filter(|d| !d.is_empty()) else {
        eprintln!("skipped: set CRAFT_FONTS_DIR to a craft-fonts checkout to test with a real font");
        return None;
    };
    let path = std::path::PathBuf::from(dir).join("fonts").join(relative);
    path.is_file().then_some(path)
}

/// The glyphs a Text Label `label` on an object at `position` gives, seen by `camera`, with the
/// project folder `dir`; and the frame's warnings.
fn label_glyphs(dir: &std::path::Path, label: serde_json::Value, position: [f32; 3], camera: CameraView) -> (Vec<crate::DrawItem>, Vec<String>) {
    let mut scene = Scene::new();
    object(&mut scene, "textLabel", label, position, [0.0, 0.0, 0.0]);
    let (mut materials, mut cache) = (crate::MaterialLibrary::new(), bayleaf_assets::AssetCache::new());
    let allow = |p: &std::path::Path| Ok(p.to_path_buf());
    let mut assets = crate::FileAssets::new(dir.to_path_buf(), &mut materials, &mut cache, &allow);
    let options = FrameOptions::DEFAULT;
    let frame = crate::extract_with(&scene, camera, options, &mut assets);
    (frame.items.into_iter().filter(|i| i.text.is_some()).collect(), assets.warnings)
}

#[test]
fn a_text_label_is_a_quad_for_each_letter_from_its_font_s_atlas() {
    let Some(face) = craft_font("source-sans-3/SourceSans3-Regular.ttf") else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-text-label-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::copy(&face, dir.join("fonts/Body.ttf")).unwrap();
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 60.0, 1.0);
    let label = |text: &str, extra: serde_json::Value| {
        let mut value = json!({"text": text, "size": 1, "color": [1, 1, 1, 1], "font": "fonts/Body.ttf"});
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        value
    };
    let (short, warnings) = label_glyphs(&dir, label("Hi", json!({})), [0.0; 3], camera);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(short.len(), 2, "a quad for each letter");
    assert!(short.iter().all(|g| g.textures.first().is_some_and(Option::is_some) && g.is_transparent()), "each shows the atlas, blended");
    let (long, _) = label_glyphs(&dir, label("Hello there", json!({})), [0.0; 3], camera);
    assert_eq!(long.len(), 10, "spaces draw nothing");
    let across = |glyphs: &[crate::DrawItem]| {
        let xs: Vec<f32> = glyphs.iter().map(|g| g.model.w_axis.x).collect();
        xs.iter().copied().fold(f32::MIN, f32::max) - xs.iter().copied().fold(f32::MAX, f32::min)
    };
    assert!(across(&long) > across(&short), "longer text is wider");
    // Centred on the object, and moved with it.
    let middle = |glyphs: &[crate::DrawItem]| glyphs.iter().map(|g| g.model.w_axis.truncate()).sum::<Vec3>() / glyphs.len() as f32;
    assert!(middle(&long).x.abs() < 0.5, "centred: {}", middle(&long));
    let (moved, _) = label_glyphs(&dir, label("Hello there", json!({})), [3.0, 1.0, 0.0], camera);
    assert!((middle(&moved) - middle(&long) - Vec3::new(3.0, 1.0, 0.0)).length() < 1e-3);
    // Twice the size, twice as wide; left-aligned text starts at the object.
    let (big, _) = label_glyphs(&dir, label("Hello there", json!({"size": 2})), [0.0; 3], camera);
    assert!((across(&big) / across(&long) - 2.0).abs() < 0.05);
    let (left, _) = label_glyphs(&dir, label("Hello there", json!({"align": "left"})), [0.0; 3], camera);
    assert!(left.iter().all(|g| g.model.w_axis.x > -0.01), "starts at the object");
    // A narrow wrap breaks the line: two rows.
    let (wrapped, _) = label_glyphs(&dir, label("Hello there", json!({"wrap": 3})), [0.0; 3], camera);
    let rows: std::collections::BTreeSet<i32> = wrapped.iter().map(|g| (g.model.w_axis.y * 4.0).round() as i32).collect();
    assert!(rows.len() >= 2 && across(&wrapped) < across(&long), "{rows:?}");
    // The outline goes to the shader in the atlas's distance.
    let (outlined, _) = label_glyphs(&dir, label("Hi", json!({"outline": 0.05, "outlineColor": [1, 0, 0, 1]})), [0.0; 3], camera);
    let look = outlined[0].text.unwrap();
    assert!(look.distance && look.outline > 0.0 && look.outline_color.x == 1.0, "{look:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_text_label_facing_the_camera_turns_to_it_and_one_without_a_font_says_so() {
    let dir = std::env::temp_dir().join(format!("bayleaf-text-facing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // No font, and no built-in one given: nothing is drawn, and the frame says why.
    let camera = CameraView::look_at(Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO, 60.0, 1.0);
    let (none, warnings) = label_glyphs(&dir, json!({"text": "Hi", "size": 1, "color": [1, 1, 1, 1]}), [0.0; 3], camera);
    assert!(none.is_empty());
    assert!(warnings.iter().any(|w| w.contains("Text Label draws nothing")), "{warnings:?}");
    let Some(face) = craft_font("source-sans-3/SourceSans3-Regular.ttf") else { return };
    std::fs::copy(&face, dir.join("Body.ttf")).unwrap();
    let normal = |face_camera: bool| {
        let (glyphs, _) =
            label_glyphs(&dir, json!({"text": "H", "size": 1, "color": [1, 1, 1, 1], "font": "Body.ttf", "faceCamera": face_camera}), [0.0; 3], camera);
        glyphs[0].model.transform_vector3(Vec3::Z).normalize()
    };
    assert!(normal(false).dot(Vec3::Z) > 0.99, "fixed: in the object's XY plane");
    assert!(normal(true).dot(Vec3::X) > 0.99, "facing the camera on the X axis: {}", normal(true));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn blended_particles_on_the_gpu_are_sorted_farthest_first_where_they_are_now_unless_too_many() {
    use crate::particle_system::{GpuParticle, Motion, ParticleRing, ParticleSystem, SORT_MOST};
    use std::sync::Arc;
    let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 60.0, 1.0);
    let start = |z: f32, speed: f32, life: f32| GpuParticle { position: [0.0, 0.0, z], born: 0.0, velocity: [0.0, 0.0, speed], life, rotation: 0.0, spin: 0.0 };
    // Started near, moving away fast: by now the farthest. One started far and still; one near
    // whose life is over; one between.
    let ring = ParticleRing { slots: vec![start(5.0, -20.0, 9.0), start(-3.0, 0.0, 9.0), start(8.0, 0.0, 0.5), start(1.0, 0.0, 9.0)], started: 4 };
    let system = |ring: ParticleRing, additive: bool| ParticleSystem {
        key: 1,
        ring: Arc::new(ring),
        model: bayleaf_core::math::Mat4::IDENTITY,
        time: 1.0,
        motion: Motion { pull: Vec3::ZERO, drag: 0.0 },
        over_life: Arc::new(Vec::new()),
        over_life_key: 0,
        image: Arc::new(crate::assets::Image::new(1, 1, 1, vec![255; 4])),
        frames: [1, 1],
        additive,
        stretched: false,
    };
    let blended = system(ring.clone(), false);
    assert!(blended.sorts());
    let order: Vec<f32> = blended.back_to_front(camera.view).iter().map(|p| p.position[2]).collect();
    assert_eq!(order, vec![5.0, -3.0, 1.0], "the one moved farthest first, the dead one left out");
    assert!(!system(ring, true).sorts(), "added light needs no order");
    let many = system(ParticleRing { slots: vec![GpuParticle::EMPTY; SORT_MOST + 1], started: 0 }, false);
    assert!(!many.sorts() && many.unsorted(), "too many to sort: drawn as they started, and counted");
}

#[test]
fn a_frame_lights_with_the_baked_areas_nearest_the_camera_the_one_it_is_in_first() {
    use bayleaf_core::math::Mat4;
    use std::sync::Arc;
    let baked = Arc::new(bayleaf_scene::baked::BakedLight { counts: [1, 1, 1], light: vec![0.0; bayleaf_scene::baked::PER_POINT], light_map: None });
    // Boxes 2 units wide along x, at x = 0, 10, 20, ...; a large one around x = 100 holds the eye.
    let area = |x: f32, size: f32| crate::BakedLightItem {
        to_box: crate::bake::box_to(Mat4::from_translation(Vec3::new(x, 0.0, 0.0)), [size; 3]).inverse(),
        baked: baked.clone(),
    };
    let areas = vec![area(40.0, 2.0), area(10.0, 2.0), area(100.0, 300.0), area(30.0, 2.0), area(20.0, 2.0), area(0.0, 2.0)];
    let kept = crate::extract::nearest_baked(areas, Vec3::new(-3.0, 0.0, 0.0));
    let at = |item: &crate::BakedLightItem| item.to_box.inverse().transform_point3(Vec3::splat(0.5)).x;
    let places: Vec<f32> = kept.iter().map(at).collect();
    assert_eq!(kept.len(), crate::MAX_BAKED_AREAS);
    assert_eq!(places[0], 100.0, "the box the eye is in comes first: {places:?}");
    assert!(places[1..].windows(2).all(|w| w[0] < w[1]) && !places.contains(&40.0), "then the nearest, the farthest left out: {places:?}");
}

#[test]
fn a_tile_layer_with_a_depth_of_its_own_draws_there_among_sprites_and_the_others_at_the_maps() {
    let mut scene = Scene::new();
    let layers = json!([
        {"name": "Ground", "cells": [[0, 0, 0]]},
        {"name": "Treetops", "cells": [[0, 0, 1]], "depth": {"layer": 2, "order": 5}}
    ]);
    let map = object(
        &mut scene,
        "tileMap",
        json!({"tileSet": "lit.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 0, "order": 3, "tileLayers": layers}),
        [0.0; 3],
        [0.0; 3],
    );
    let walker = object(&mut scene, "sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "layer": 1}), [0.0; 3], [0.0; 3]);
    let frame = crate::extract_with(&scene, CameraView::flat(DVec3::ZERO, 10.0, 1.0), OPTIONS, &mut Sheets);
    let depth = |item: &crate::DrawItem| item.sprite.map(|s| (s.layer, s.order)).unwrap_or_default();
    let tiles: Vec<(i32, i32)> = frame.items.iter().filter(|i| i.object == map).map(depth).collect();
    let walking = frame.items.iter().find(|i| i.object == walker).map(depth).unwrap_or_default();
    assert_eq!(tiles, vec![(0, 3), (2, 5)], "the ground at the map's depth, the treetops at their own");
    assert!(tiles[0] < walking && walking < tiles[1], "the sprite walks over the ground and under the treetops: {tiles:?} {walking:?}");
}

/// The output's Normal bends the surface's normal only when it is linked or set, so a material
/// without one draws as before; Custom Lighting Output has none.
#[test]
fn a_material_s_normal_bends_the_surface_only_when_given() {
    let plain = Graph::new(&CATALOG);
    assert!(!compile(&plain).unwrap().surface.contains("bl_normal_map"), "no Normal: the surface's own");
    let mut set = Graph::new(&CATALOG);
    let out = set.nodes[0].id;
    set.set_value(&CATALOG, out, "normal", json!([0.3, 0.0, 1.0])).unwrap();
    assert!(compile(&set).unwrap().surface.contains("bl_normal_map"), "a Normal set: bent");
    let mut linked = Graph::new(&CATALOG);
    let out = linked.nodes[0].id;
    let map = linked.add_node(&CATALOG, "normalMap", [0.0, 0.0]).unwrap();
    let image = linked.add_node(&CATALOG, "texture", [0.0, 0.0]).unwrap();
    linked.set_value(&CATALOG, image, "image", json!("bumps.png")).unwrap();
    link(&mut linked, image, "color", map, "color");
    link(&mut linked, map, "normal", out, "normal");
    let compiled = compile(&linked).unwrap();
    assert!(compiled.surface.contains("bl_normal_map") && compiled.textures == ["bumps.png"], "{}", compiled.surface);
}

/// Gives one object a mesh of its own: a slope rising along X, made elsewhere than its components.
struct Given(StableId, std::sync::Arc<crate::GivenMesh>);

impl crate::AssetSource for Given {
    fn material(&mut self, _: &str) -> Option<std::sync::Arc<crate::CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<std::sync::Arc<bayleaf_assets::MeshData>> {
        None
    }
    fn given_meshes(&mut self, object: StableId) -> Vec<std::sync::Arc<crate::GivenMesh>> {
        if object == self.0 { vec![self.1.clone()] } else { Vec::new() }
    }
}

#[test]
fn a_given_mesh_is_drawn_and_met_like_a_model() {
    let mut scene = Scene::new();
    let ground = scene.create_object(None, "Ground").unwrap();
    scene.set_component(ground, "transform", json!({"position": [10, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    let plain = scene.create_object(None, "Plain").unwrap();
    let slope = bayleaf_assets::MeshData {
        positions: vec![[-1.0, 0.0, -1.0], [1.0, 2.0, -1.0], [1.0, 2.0, 1.0], [-1.0, 0.0, 1.0]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uvs: vec![[0.0; 2]; 4],
        indices: vec![0, 2, 1, 0, 3, 2],
        min: [-1.0, 0.0, -1.0],
        max: [1.0, 2.0, 1.0],
        ..(*crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Cube)).clone()
    };
    let given = crate::GivenMesh { mesh: std::sync::Arc::new(slope), material: None, color: bayleaf_core::math::Vec4::ONE, metallic: 0.0, roughness: 0.5 };
    let camera = CameraView::look_at(Vec3::new(10.0, 10.0, 0.0), Vec3::new(10.0, 0.0, 0.0), 60.0, 1.0);
    let frame = crate::extract_with(&scene, camera, OPTIONS, &mut Given(ground, std::sync::Arc::new(given)));
    let drawn: Vec<_> = frame.items.iter().filter(|i| i.mesh.is_some()).map(|i| i.object).collect();
    assert_eq!(drawn, [ground], "only the object given a mesh draws one");
    assert!(!frame.items.iter().any(|i| i.object == plain));
    // Straight down onto the slope's middle: it meets the triangles, tilted toward -X.
    let ray = crate::Ray { origin: Vec3::new(10.0, 10.0, 0.0) - frame.camera.origin.as_vec3(), direction: Vec3::NEG_Y };
    let hit = crate::surface::surface_hit(&frame.items, ray, &|_| false).expect("the ray meets the given mesh");
    assert_eq!(hit.object, ground);
    assert!((hit.point.y + frame.camera.origin.y as f32 - 1.0).abs() < 1e-3, "a height of 1 in the slope's middle: {:?}", hit.point);
    assert!(hit.normal.x < -0.1 && hit.normal.y > 0.1, "it faces up the slope's way: {:?}", hit.normal);
}

/// Where `&&` and `||` meet at one level of brackets in `source`, by line: WGSL needs brackets
/// there, and browsers refuse a shader without them, though wgpu's own reader takes it.
fn and_or_unbracketed(source: &str) -> Vec<usize> {
    let mut found = Vec::new();
    // For each open bracket, which of `&&` and `||` it has met so far.
    let mut levels: Vec<[bool; 2]> = vec![[false; 2]];
    for (number, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '(' | '[' => levels.push([false; 2]),
                ')' | ']' if levels.len() > 1 => {
                    levels.pop();
                }
                ';' | '{' | '}' => levels = vec![[false; 2]],
                '&' | '|' if chars.peek() == Some(&c) => {
                    chars.next();
                    if let Some(level) = levels.last_mut() {
                        level[usize::from(c == '|')] = true;
                        if level[0] && level[1] {
                            found.push(number + 1);
                            *level = [false; 2];
                        }
                    }
                }
                _ => {}
            }
        }
    }
    found
}

#[test]
fn every_shader_brackets_where_and_meets_or() {
    assert_eq!(and_or_unbracketed("let a = b || c && d;"), [1], "the check finds what it looks for");
    assert!(and_or_unbracketed("let a = b || (c && d);\nlet e = f && g;").is_empty());
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut seen = 0;
    for name in ["render", "render2d", "render3d"] {
        let Ok(files) = std::fs::read_dir(crates.join(name).join("src/shaders")) else { continue };
        for path in files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "wgsl")) {
            let source = std::fs::read_to_string(&path).unwrap();
            seen += 1;
            assert!(and_or_unbracketed(&source).is_empty(), "{} mixes && and || without brackets on lines {:?}", path.display(), and_or_unbracketed(&source));
        }
    }
    assert!(seen > 0, "the shaders are found");
}

#[test]
fn the_shiny_objects_seen_largest_reflect_their_own_pictures_and_the_rest_say_why_not() {
    let mut scene = Scene::new();
    let shiny = |scene: &mut Scene, roughness: f32, position: [f32; 3], scale: [f32; 3]| {
        let id = object(scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": roughness}), position, [0.0; 3]);
        scene.set_component(id, "transform", json!({"position": position, "rotation": [0, 0, 0], "scale": scale})).unwrap();
        id
    };
    // Nearer the camera ones first; a rough one is not shiny; a floor is too large.
    let near: Vec<StableId> = (0..crate::MAX_OBJECT_REFLECTIONS).map(|i| shiny(&mut scene, 0.1, [i as f32 * 1.5 - 5.0, 0.5, 0.0], [1.0; 3])).collect();
    let far = shiny(&mut scene, 0.0, [0.0, 0.5, -30.0], [1.0; 3]);
    let rough = shiny(&mut scene, 0.8, [0.0, 0.5, 2.0], [1.0; 3]);
    let floor = shiny(&mut scene, 0.0, [0.0, -0.05, 0.0], [40.0, 0.1, 40.0]);
    let frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO, 60.0, 1.0), OPTIONS);
    let (picked, left) = crate::choose_objects(&frame, crate::MAX_OBJECT_REFLECTIONS);
    let picked: Vec<StableId> = picked.iter().map(|p| p.object).collect();
    assert!(near.iter().all(|id| picked.contains(id)) && picked.len() == crate::MAX_OBJECT_REFLECTIONS, "the nearest shiny ones: {picked:?}");
    assert!(left.contains(&(far, crate::LeftOut::TooMany)) && left.contains(&(floor, crate::LeftOut::TooLarge)), "{left:?}");
    assert!(!picked.contains(&rough) && !left.iter().any(|(id, _)| *id == rough), "a rough object is not shiny at all");
    let mut off = frame.clone();
    off.object_reflections = false;
    assert!(crate::choose_objects(&off, crate::MAX_OBJECT_REFLECTIONS).0.is_empty(), "turned off, none");
}

#[test]
fn a_shiny_object_reflecting_its_own_pictures_keeps_them_until_another_shows_clearly_larger() {
    let mut scene = Scene::new();
    let shiny = |scene: &mut Scene, position: [f32; 3]| {
        object(scene, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0.0}), position, [0.0; 3])
    };
    // One place for two: `near` a little nearer the camera than `held`, `nearer` much nearer.
    let held = shiny(&mut scene, [-2.0, 0.5, -1.0]);
    let near = shiny(&mut scene, [2.0, 0.5, -0.6]);
    let camera = CameraView::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO, 60.0, 1.0);
    let chosen = |scene: &Scene, kept: &[StableId]| -> Vec<StableId> {
        crate::choose_objects_held(&extract(scene, camera, OPTIONS), 1, kept).0.iter().map(|p| p.object).collect()
    };
    assert_eq!(chosen(&scene, &[]), vec![near], "chosen afresh, the one seen larger");
    assert_eq!(chosen(&scene, &[held]), vec![held], "one already reflecting keeps its place against one a little larger");
    let nearer = shiny(&mut scene, [0.0, 0.5, 5.0]);
    assert_eq!(chosen(&scene, &[held]), vec![nearer], "but not against one clearly larger");
}

/// A material that glows in its colour property `tint`, times `images` image properties
/// (`map1`, `map2`, ...) each read once, the first taking the model's base colour map.
fn property_material(images: usize) -> Graph {
    let mut g = Graph::new(&CATALOG);
    let out = g.nodes[0].id;
    g.add_property("tint", bayleaf_graph::VariableType::Color, Some(json!([1, 1, 1]))).unwrap();
    let tint = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
    g.set_value(&CATALOG, tint, "name", json!("tint")).unwrap();
    g.set_value(&CATALOG, tint, "item", json!(["color"])).unwrap();
    let mut last = (tint, "value");
    for i in 1..=images {
        let name = format!("map{i}");
        g.add_property(&name, bayleaf_graph::VariableType::Image, None).unwrap();
        if i == 1 {
            g.properties.last_mut().unwrap().from_model = Some(bayleaf_graph::ModelMap::BaseColor);
        }
        let read = g.add_node(&CATALOG, "property", [0.0, 0.0]).unwrap();
        g.set_value(&CATALOG, read, "name", json!(name)).unwrap();
        g.set_value(&CATALOG, read, "item", json!(["image"])).unwrap();
        let times = g.add_node(&CATALOG, "multiply", [0.0, 0.0]).unwrap();
        link(&mut g, last.0, last.1, times, "a");
        link(&mut g, read, "color", times, "b");
        last = (times, "result");
    }
    link(&mut g, last.0, last.1, out, "emissive");
    g
}

/// An object's own values change only the material's values: the same shader, values of its own,
/// and the same values for objects that set the same; a value of the wrong type changes nothing.
#[test]
fn per_object_values_change_only_the_values_and_equal_values_are_shared() {
    let material = compile(&property_material(0)).unwrap();
    let values = |tint: serde_json::Value| std::collections::BTreeMap::from([("tint".to_owned(), tint)]);
    let red = material.with_slot_values(material.object_values(&values(json!([1, 0, 0]))).unwrap());
    let also_red = material.with_slot_values(material.object_values(&values(json!([1, 0, 0]))).unwrap());
    let blue = material.with_slot_values(material.object_values(&values(json!([0, 0, 1]))).unwrap());
    assert_eq!(red.key, material.key, "the same shader");
    assert_ne!(red.values_key, material.values_key);
    assert_ne!(red.values_key, blue.values_key);
    assert_eq!(red.values_key, also_red.values_key, "equal values draw together");
    assert!(material.object_values(&values(json!("red"))).is_none(), "a value of another type is not used");
    assert!(material.object_values(&values(json!([1, 1, 1]))).is_none(), "the material's own value changes nothing");
}

/// Image properties take texture slots like Image nodes: four fit, a fifth is refused.
#[test]
fn image_properties_count_towards_the_four_images_and_a_fifth_is_refused() {
    assert_eq!(compile(&property_material(4)).unwrap().textures.len(), 4);
    let refused = compile(&property_material(5)).err().unwrap();
    assert!(refused.iter().any(|p| p.message.contains("at most 4 images")), "{refused:?}");
}

/// An image property taking the model's map uses the drawn part's own map, the object's own image
/// over it, a variant's image in place of it, and a neutral one where the model has none.
#[test]
fn an_image_property_takes_the_model_s_map_unless_the_object_or_a_variant_chooses_one() {
    let material = compile(&property_material(1)).unwrap();
    assert!(material.from_model());
    let map = |id: u64| std::sync::Arc::new(bayleaf_assets::Image::new(id, 1, 1, vec![255; 4]));
    let model = bayleaf_assets::ModelMaterial { image: Some(map(7)), ..bayleaf_assets::ModelMaterial::default() };
    let bare = bayleaf_assets::ModelMaterial::default();
    let mut files = |path: &str| Some(map(if path == "own.png" { 11 } else { 13 }));
    let none = std::collections::BTreeMap::new();
    let id = |images: Vec<Option<std::sync::Arc<bayleaf_assets::Image>>>| images[0].as_ref().map(|i| i.id);
    assert_eq!(id(crate::material_images_from(&material, &none, Some(Some(&model)), &mut files)), Some(7), "the model's own map");
    assert_eq!(id(crate::material_images_from(&material, &none, Some(Some(&bare)), &mut files)), None, "white where the model has none");
    let own = std::collections::BTreeMap::from([("map1".to_owned(), json!("own.png"))]);
    assert_eq!(id(crate::material_images_from(&material, &own, Some(Some(&model)), &mut files)), Some(11), "the object's own image");
    let mut variant = material.clone();
    assert!(variant.set_values(&std::collections::BTreeMap::from([("map1".to_owned(), json!("variant.png"))])).is_empty());
    assert!(!variant.from_model(), "the variant chose its image");
    assert_eq!(id(crate::material_images_from(&variant, &none, Some(Some(&model)), &mut files)), Some(13), "the variant's image");
}

/// A variant draws its base's graph with its own values, through a variant of it too; one made
/// from itself is refused.
#[test]
fn variants_resolve_through_their_bases_and_one_made_from_itself_is_refused() {
    use crate::material::variant::MaterialVariant;
    let dir = std::env::temp_dir().join(format!("bayleaf-material-variants-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base.bmaterial"), property_material(0).to_json()).unwrap();
    let variant = |base: &str, tint: [f32; 3]| {
        let mut v = MaterialVariant::new(base);
        v.values.insert("tint".to_owned(), json!(tint));
        v.to_json()
    };
    std::fs::write(dir.join("wood.bmaterial"), variant("base.bmaterial", [0.5, 0.25, 0.125])).unwrap();
    std::fs::write(dir.join("dark wood.bmaterial"), variant("wood.bmaterial", [0.25, 0.125, 0.0])).unwrap();
    std::fs::write(dir.join("loop.bmaterial"), variant("loop.bmaterial", [1.0, 0.0, 0.0])).unwrap();
    let mut library = crate::MaterialLibrary::new();
    let base = library.get_in(&dir.join("base.bmaterial"), &dir).unwrap();
    let wood = library.get_in(&dir.join("wood.bmaterial"), &dir).unwrap();
    let dark = library.get_in(&dir.join("dark wood.bmaterial"), &dir).unwrap();
    assert_eq!(wood.key, base.key, "the base's shader");
    assert_eq!(wood.property("tint").unwrap().default, json!([0.5, 0.25, 0.125]));
    assert_eq!(dark.property("tint").unwrap().default, json!([0.25, 0.125, 0.0]), "the nearest variant's value");
    assert_ne!(dark.values_key, wood.values_key);
    let refused = library.get_in(&dir.join("loop.bmaterial"), &dir).err().unwrap();
    assert!(refused.contains("itself"), "{refused}");
    std::fs::remove_dir_all(&dir).ok();
}

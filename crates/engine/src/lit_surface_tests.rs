//! A toon material that bands a normal-mapped surface, built and drawn with commands alone: Lit
//! Surface's Strength cut into bands as the Custom Lighting Output's colour, and ridges from a
//! Normal Map in that output's Normal, on a block in the sun.

use bayleaf_core::StableId;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn pixel(image: &bayleaf_render::assets::Image, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * image.width + x) * 4) as usize;
    [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
}

#[test]
fn a_toon_material_banding_a_normal_mapped_surface_is_built_and_drawn_by_command_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-lit-surface-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Toon");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));

    // Lit Surface's Strength in three bands, as a Custom Lighting Output's colour.
    run(&mut session, "graph.new", json!({"domain": "material"}));
    let starter = u64::from(session.graph().unwrap().graph.nodes[0].id);
    run(&mut session, "graph.node.remove", json!({"node": starter}));
    let add = |session: &mut Session, kind: &str| run(session, "graph.node.add", json!({"kind": kind, "position": [0, 0]}))["node"].as_u64().unwrap();
    let set = |session: &mut Session, node: u64, name: &str, value: Value| {
        run(session, "graph.node.set", json!({"node": node, "name": name, "value": value}));
    };
    let link = |session: &mut Session, from: u64, from_pin: &str, to: u64, to_pin: &str| {
        run(session, "graph.link.add", json!({"from": {"node": from, "pin": from_pin}, "to": {"node": to, "pin": to_pin}}));
    };
    let out = add(&mut session, "customLighting");
    let lit = add(&mut session, "litSurface");
    let bands = add(&mut session, "posterize");
    set(&mut session, bands, "steps", json!(3.0));
    link(&mut session, lit, "strength", bands, "value");
    link(&mut session, bands, "result", out, "color");
    run(&mut session, "graph.save", json!({"path": project.join("flat.bmaterial")}));

    // Ridges across it: a Normal Map whose red swings with the position, into the output's Normal.
    let position = add(&mut session, "position");
    let split = add(&mut session, "split");
    link(&mut session, position, "position", split, "vector");
    let often = add(&mut session, "multiply");
    set(&mut session, often, "b", json!(12.0));
    link(&mut session, split, "x", often, "a");
    let wave = add(&mut session, "sine");
    link(&mut session, often, "result", wave, "value");
    let half = add(&mut session, "multiply");
    set(&mut session, half, "b", json!(0.45));
    link(&mut session, wave, "result", half, "a");
    let red = add(&mut session, "add");
    set(&mut session, red, "b", json!(0.5));
    link(&mut session, half, "result", red, "a");
    let color = add(&mut session, "vector");
    set(&mut session, color, "y", json!(0.5));
    set(&mut session, color, "z", json!(1.0));
    link(&mut session, red, "result", color, "x");
    let map = add(&mut session, "normalMap");
    link(&mut session, color, "vector", map, "color");
    link(&mut session, map, "normal", out, "normal");
    assert_eq!(run(&mut session, "graph.get", Value::Null)["problems"], json!([]), "it compiles");
    run(&mut session, "graph.save", json!({"path": project.join("bumpy.bmaterial")}));

    // A light read in what leads into the Normal: refused, naming the node; taken back.
    let all = add(&mut session, "allLights");
    link(&mut session, all, "strength", map, "strength");
    let refused = run(&mut session, "graph.get", Value::Null)["problems"].clone();
    let named = refused.as_array().unwrap().iter().any(|p| p["node"] == json!(all) && p["message"].as_str().unwrap().contains("Normal"));
    assert!(named, "{refused}");
    // Taken back (the link, then the node): the open graph is what the scene draws with.
    run(&mut session, "edit.undo", Value::Null);
    run(&mut session, "edit.undo", Value::Null);
    assert_eq!(run(&mut session, "graph.get", Value::Null)["problems"], json!([]));

    let transform = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({"position": position, "rotation": rotation, "scale": scale});
    let create = |session: &mut Session, params: Value| -> StableId {
        let made = run(session, "scene.object.create", params);
        StableId::parse_hex(made["id"].as_str().unwrap()).unwrap()
    };
    let block = json!({"model": "shapes/Cube.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "material": "flat.bmaterial"});
    let id = create(&mut session, json!({"name": "Block", "components": {"mesh": block, "transform": transform([0.0; 3], [0.0; 3], [2.4, 2.4, 0.4])}}));
    let sun = json!({"color": [1, 1, 1], "intensity": 2});
    create(&mut session, json!({"name": "Sun", "components": {"directionalLight": sun, "transform": transform([0.0; 3], [-30.0, -40.0, 0.0], [1.0; 3])}}));
    let lens = json!({"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100});
    create(&mut session, json!({"name": "Eye", "components": {"camera": lens, "transform": transform([0.0, 0.0, 3.0], [0.0; 3], [1.0; 3])}}));

    // The middle row across the block's face, drawn with each material.
    let row = |session: &mut Session, material: &str| -> Option<Vec<[u8; 3]>> {
        let mut mesh = session.scene().component(id, "mesh").unwrap();
        mesh["material"] = json!(material);
        run(session, "scene.component.set", json!({"id": id, "component": "mesh", "value": mesh}));
        let png = base.join(format!("{material}.png"));
        let result = registry.execute(session, "scene.render", &json!({"path": png, "width": 64, "height": 64})).ok()?;
        assert_eq!(result["warnings"], json!([]), "{result}");
        let image = bayleaf_render::assets::load_image(&png).unwrap();
        Some((14..50).map(|x| pixel(&image, x, 32)).collect())
    };
    let Some(flat) = row(&mut session, "flat.bmaterial") else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        return; // no GPU here
    };
    let bumpy = row(&mut session, "bumpy.bmaterial").unwrap();
    let shades = |side: &[[u8; 3]]| side.iter().collect::<std::collections::BTreeSet<_>>().len();
    assert!(shades(&flat) <= 2, "flat, the face is one band: {flat:?}");
    assert!(shades(&bumpy) > shades(&flat), "the ridges cross the bands: {bumpy:?}");
    std::fs::remove_dir_all(&base).ok();
}

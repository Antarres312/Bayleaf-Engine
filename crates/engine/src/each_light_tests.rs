//! A material that lights each light on its own, built and drawn with commands alone: an Each
//! Light Output that gives every light a hard band in its own colour, read by Each Light Sum into
//! a Custom Lighting Output, on a sphere between a red and a blue point light.

use bayleaf_core::StableId;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn pixel(image: &bayleaf_render::assets::Image, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * image.width + x) * 4) as usize;
    [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
}

#[test]
fn a_material_banding_each_light_in_its_own_colour_is_built_and_drawn_by_command_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-each-light-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Lights");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));

    // The graph: the Material Output swapped for a Custom Lighting Output showing Each Light Sum;
    // the Each Light Output gives Step(0.3, N·L) times the light's colour, made unit strength.
    run(&mut session, "graph.new", json!({"domain": "material"}));
    let starter = u64::from(session.graph().unwrap().graph.nodes[0].id);
    run(&mut session, "graph.node.remove", json!({"node": starter}));
    let add = |session: &mut Session, kind: &str| run(session, "graph.node.add", json!({"kind": kind, "position": [0, 0]}))["node"].as_u64().unwrap();
    let link = |session: &mut Session, from: u64, from_pin: &str, to: u64, to_pin: &str| {
        run(session, "graph.link.add", json!({"from": {"node": from, "pin": from_pin}, "to": {"node": to, "pin": to_pin}}));
    };
    let out = add(&mut session, "customLighting");
    let sum = add(&mut session, "eachLightSum");
    link(&mut session, sum, "color", out, "color");
    let each = add(&mut session, "eachLightOutput");
    let light = add(&mut session, "thisLight");
    let band = add(&mut session, "step");
    run(&mut session, "graph.node.set", json!({"node": band, "name": "edge", "value": 0.3}));
    link(&mut session, light, "nDotL", band, "value");
    let unit = add(&mut session, "multiply");
    run(&mut session, "graph.node.set", json!({"node": unit, "name": "b", "value": 0.07}));
    link(&mut session, light, "color", unit, "a");
    let colored = add(&mut session, "multiply");
    link(&mut session, unit, "result", colored, "a");
    link(&mut session, band, "result", colored, "b");
    link(&mut session, colored, "result", each, "color");
    let shown = run(&mut session, "graph.get", Value::Null);
    assert_eq!(shown["problems"], json!([]), "it compiles");
    run(&mut session, "graph.save", json!({"path": project.join("bands.bmaterial")}));

    // This Light into the Custom Lighting Output too: refused, naming the node.
    link(&mut session, light, "color", out, "color");
    let refused = run(&mut session, "graph.get", Value::Null)["problems"].clone();
    let named = refused.as_array().unwrap().iter().any(|p| p["node"] == json!(light) && p["message"].as_str().unwrap().contains("Each Light Output"));
    assert!(named, "{refused}");
    // Taken back: the open graph is what the scene draws with.
    run(&mut session, "edit.undo", Value::Null);
    assert_eq!(run(&mut session, "graph.get", Value::Null)["problems"], json!([]));

    let transform = |position: [f32; 3]| json!({"position": position, "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    let create = |session: &mut Session, params: Value| -> StableId {
        let made = run(session, "scene.object.create", params);
        StableId::parse_hex(made["id"].as_str().unwrap()).unwrap()
    };
    let ball = json!({"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "bands.bmaterial"});
    create(&mut session, json!({"name": "Ball", "components": {"mesh": ball, "transform": transform([0.0; 3])}}));
    for (name, color, x) in [("Red", [1, 0, 0], 2.0), ("Blue", [0, 0, 1], -2.0)] {
        let bulb = json!({"color": color, "intensity": 12, "range": 8});
        create(&mut session, json!({"name": name, "components": {"pointLight": bulb, "transform": transform([x, 0.0, 0.6])}}));
    }
    let lens = json!({"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100});
    create(&mut session, json!({"name": "Eye", "components": {"camera": lens, "transform": transform([0.0, 0.0, 2.0])}}));

    let png = base.join("bands.png");
    let Ok(result) = registry.execute(&mut session, "scene.render", &json!({"path": png, "width": 96, "height": 96})) else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        return; // no GPU here
    };
    assert_eq!(result["warnings"], json!([]), "{result}");
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    // Across the middle row: red toward the red light (right), blue toward the blue one (left),
    // each in a few flat shades.
    let row: Vec<[u8; 3]> = (24..72).map(|x| pixel(&image, x, 48)).collect();
    let (left, right) = row.split_at(row.len() / 2);
    let red = |p: &&[u8; 3]| p[0] > 100 && p[0] > p[2] + 80;
    let blue = |p: &&[u8; 3]| p[2] > 100 && p[2] > p[0] + 80;
    assert!(right.iter().filter(red).count() > 4 && !right.iter().any(|p| blue(&p)), "a red band on the right: {right:?}");
    assert!(left.iter().filter(blue).count() > 4 && !left.iter().any(|p| red(&p)), "a blue band on the left: {left:?}");
    let shades = |side: &[[u8; 3]]| side.iter().collect::<std::collections::BTreeSet<_>>().len();
    assert!(shades(left) <= 4 && shades(right) <= 4, "flat bands: {} and {} shades", shades(left), shades(right));
    std::fs::remove_dir_all(&base).ok();
}

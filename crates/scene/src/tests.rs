use serde_json::json;

use crate::components::{PropertyShape, PropertyType, PropertyValue};
use crate::doc::{self, SceneDoc};
use crate::{Scene, SceneError};

fn tree() -> (Scene, [bayleaf_core::StableId; 4]) {
    // root_a { child { grandchild } }, root_b
    let mut scene = Scene::new();
    let root_a = scene.create_object(None, "A").unwrap();
    let child = scene.create_object(Some(root_a), "Child").unwrap();
    let grandchild = scene.create_object(Some(child), "Grandchild").unwrap();
    let root_b = scene.create_object(None, "B").unwrap();
    (scene, [root_a, child, grandchild, root_b])
}

#[test]
fn new_objects_have_the_required_components() {
    let (scene, [a, ..]) = tree();
    let names: Vec<_> = scene.components(a).unwrap().into_iter().map(|(n, _)| n).collect();
    assert!(names.contains(&"name") && names.contains(&"transform"));
    assert_eq!(scene.name(a), Some("A"));
}

#[test]
fn an_object_switched_off_leaves_out_everything_under_it_and_its_file_keeps_only_the_off() {
    let (mut scene, [a, child, grandchild, b]) = tree();
    let all = scene.active_world_matrices().len();
    assert!(scene.set_active(child, false).unwrap(), "switching off changes the object");
    assert!(!scene.set_active(child, false).unwrap(), "and again changes nothing");
    // The grandchild keeps its own switch on, but is off in the world under its parent.
    assert!(scene.is_active_self(grandchild) && !scene.is_active(grandchild) && !scene.is_shown(grandchild));
    assert!(scene.is_active(a) && scene.is_active(b));
    let on: Vec<_> = scene.active_world_matrices().into_iter().map(|(id, _)| id).collect();
    assert!(on.len() < all && !on.contains(&child) && !on.contains(&grandchild) && on.contains(&b));
    assert_eq!(scene.world_matrices().len(), all, "every object is still in the scene");
    let reloaded = Scene::from_text(&scene.to_text()).unwrap();
    assert!(!reloaded.is_active_self(child) && reloaded.is_active_self(grandchild));
    assert!(scene.set_active(child, true).unwrap());
    assert!(scene.is_active(grandchild));
    assert!(scene.component(child, "active").is_err(), "an object switched on keeps no Active component");
}

#[test]
fn deleting_an_object_deletes_its_descendants_and_their_entities() {
    let (mut scene, [a, child, grandchild, b]) = tree();
    assert_eq!(scene.delete_object(a).unwrap(), 3);
    assert!(!scene.contains(child) && !scene.contains(grandchild));
    assert_eq!(scene.children(None), &[b]);
    assert_eq!(scene.world().len(), 1);
}

#[test]
fn reparenting_under_a_descendant_is_refused_and_changes_nothing() {
    let (mut scene, [a, _, grandchild, _]) = tree();
    let before = scene.to_doc();
    assert!(matches!(scene.reparent(a, Some(grandchild), None), Err(SceneError::Cycle)));
    assert!(matches!(scene.reparent(a, Some(a), None), Err(SceneError::Cycle)));
    assert_eq!(scene.to_doc(), before);
}

#[test]
fn reparent_places_the_object_at_the_requested_index() {
    let (mut scene, [a, child, _, b]) = tree();
    scene.reparent(b, Some(a), Some(0)).unwrap();
    assert_eq!(scene.children(Some(a)), &[b, child]);
    assert_eq!(scene.parent(b), Some(a));
    scene.reparent(b, None, Some(99)).unwrap();
    assert_eq!(scene.children(None), &[a, b]);
}

#[test]
fn invalid_component_values_are_refused() {
    let (mut scene, [a, ..]) = tree();
    let before = scene.component(a, "transform").unwrap();
    assert!(scene.set_component(a, "transform", json!({"position": "up"})).is_err());
    assert!(scene.set_component(a, "transform", json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1e300, 1, 1]})).is_err());
    assert!(scene.set_component(a, "nothing", json!(1)).is_err());
    assert_eq!(scene.component(a, "transform").unwrap(), before);
}

#[test]
fn required_components_cannot_be_removed_but_optional_ones_can() {
    let (mut scene, [a, ..]) = tree();
    assert!(matches!(scene.remove_component(a, "transform"), Err(SceneError::NotRemovable(_))));
    scene.add_component(a, "tags").unwrap();
    assert!(scene.add_component(a, "tags").is_err());
    scene.remove_component(a, "tags").unwrap();
    assert!(scene.component(a, "tags").is_err());
}

#[test]
fn save_and_load_round_trip_keeps_hierarchy_order_and_values() {
    let (mut scene, [a, child, _, b]) = tree();
    scene.reparent(b, Some(a), Some(0)).unwrap();
    scene.set_component(child, "transform", json!({"position": [1.5, 2.0, -3.0], "rotation": [0, 90, 0], "scale": [2, 2, 2]})).unwrap();
    scene.add_component(child, "tags").unwrap();
    scene.set_component(child, "tags", json!(["enemy"])).unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-scene-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("round-trip.{}", doc::EXTENSION));
    scene.save(&path).unwrap();
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(loaded.to_doc(), scene.to_doc());
}

#[test]
fn f32_numbers_are_written_short_and_read_back_the_same() {
    let (mut scene, [a, ..]) = tree();
    scene.set_component(a, "transform", json!({"position": [0.1, 2.5, -3.0], "rotation": [12.7, 1e-7, 0], "scale": [1.8, 0.3, 2]})).unwrap();
    let text = scene.to_text();
    assert!(text.contains("[12.7, 1e-7, 0.0]") && text.contains("[1.8, 0.3, 2.0]"), "f32 values are written short: {text}");
    assert!(text.contains("[0.1, 2.5, -3.0]"), "f64 values are written as they are: {text}");
    let read = Scene::from_text(&text).unwrap();
    assert_eq!(read.to_doc(), scene.to_doc(), "and read back as the same numbers");
}

#[test]
fn world_matrices_compose_parent_transforms() {
    let (mut scene, [a, child, grandchild, _]) = tree();
    scene.set_component(a, "transform", json!({"position": [10, 0, 0], "rotation": [0, 0, 0], "scale": [2, 2, 2]})).unwrap();
    scene.set_component(child, "transform", json!({"position": [1, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    let all = scene.world_matrices();
    let from_list = all.iter().find(|(id, _)| *id == grandchild).unwrap().1;
    let direct = scene.world_matrix(grandchild).unwrap();
    assert!(from_list.abs_diff_eq(direct, 1e-5));
    // The parent's scale stretches the child's offset: 10 + 2 * 1.
    assert!((direct.w_axis.x - 12.0).abs() < 1e-5);
    // Parents come before children.
    let pos = |id| all.iter().position(|(o, _)| *o == id).unwrap();
    assert!(pos(a) < pos(child) && pos(child) < pos(grandchild));
}

#[test]
fn reparenting_can_keep_the_world_placement() {
    let (mut scene, [a, _, _, b]) = tree();
    scene.set_component(a, "transform", json!({"position": [3, 1, 0], "rotation": [0, 90, 0], "scale": [2, 2, 2]})).unwrap();
    scene.set_component(b, "transform", json!({"position": [5, 0.5, -2], "rotation": [10, 0, 0], "scale": [1, 1, 1]})).unwrap();
    let before = scene.world_matrix(b).unwrap();
    scene.reparent_keeping_world(b, Some(a), None).unwrap();
    assert!(scene.world_matrix(b).unwrap().abs_diff_eq(before, 1e-3));
    scene.reparent_keeping_world(b, None, None).unwrap();
    assert!(scene.world_matrix(b).unwrap().abs_diff_eq(before, 1e-3));
}

#[test]
fn render_components_validate_their_ranges() {
    let (mut scene, [a, ..]) = tree();
    for (component, bad) in [
        ("mesh", json!({"model": "teapot.png", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5})),
        ("mesh", json!({"model": "shapes/Cube.glb", "color": [2, 1, 1, 1], "metallic": 0, "roughness": 0.5})),
        // A mesh draws only its model now: the shape it once had is not a field.
        ("mesh", json!({"shape": "cube", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5})),
        ("camera", json!({"projection": "perspective", "fov": 0, "size": 5, "near": 0.1, "far": 100})),
        ("camera", json!({"projection": "perspective", "fov": 60, "size": 5, "near": 10, "far": 1})),
        ("directionalLight", json!({"color": [1, 1, 1], "intensity": -1})),
        ("sprite", json!({"color": [1, 1, 1, 1], "size": [0, 1]})),
        ("sprite", json!({"color": [1, 1, 1, 1], "size": [1, 1], "material": "glow.png"})),
        ("textLabel", json!({"text": "Hi", "size": 0, "color": [1, 1, 1, 1]})),
        ("textLabel", json!({"text": "Hi", "size": 1, "color": [1, 1, 1, 1], "font": "title.png"})),
        ("textLabel", json!({"text": "Hi", "size": 1, "color": [1, 1, 1, 1], "outline": 0.5})),
        ("textLabel", json!({"text": "Hi", "size": 1, "color": [1, 1, 1, 1], "key": "no spaces"})),
        ("textLabel", json!({"text": "Hi", "size": 1, "color": [1, 1, 1, 1], "align": "justify"})),
        ("textLabel", json!({"text": "x".repeat(5000), "size": 1, "color": [1, 1, 1, 1]})),
    ] {
        scene.add_component(a, component).ok();
        assert!(scene.set_component(a, component, bad.clone()).is_err(), "{component} accepted {bad}");
    }
}

#[test]
fn spline_components_refuse_points_and_numbers_that_cannot_be_used() {
    let (mut scene, [a, ..]) = tree();
    let point = |x: f64| json!({"position": [x, 0, 0], "in": [0, 0, 0], "out": [0, 0, 0]});
    let many: Vec<_> = (0..=crate::spline::MAX_POINTS).map(|i| point(i as f64)).collect();
    for (component, bad) in [
        ("spline", json!({"points": many, "closed": false})),
        ("spline", json!({"points": [{"position": [0, 0, 0], "in": [0, 0, 0], "out": [0, 1e300, 0]}]})),
        ("spline", json!({"points": [{"position": [9e6, 0, 0], "in": [0, 0, 0], "out": [2e6, 0, 0]}]})),
        ("spline", json!({"points": [{"position": [0, 0, 0], "in": [0, 0], "out": [0, 0, 0]}]})),
        ("spline", json!({"points": [{"position": [0, 0, 0], "in": [0, 0, 0], "out": [0, 0, 0], "roll": 1e9}]})),
        ("spline", json!({"points": [{"position": [0, 0, 0], "in": [0, 0, 0], "out": [0, 0, 0], "mode": "bent"}]})),
        ("followSpline", json!({"speed": 1e30})),
        ("followSpline", json!({"start": -1, "repeat": "sometimes"})),
        ("spreadAlongSpline", json!({"spacing": 0})),
        ("spreadAlongSpline", json!({"model": "../notes.txt"})),
        ("spreadAlongSpline", json!({"scale": -1})),
        ("bendAlongSpline", json!({"scale": [0, 1]})),
        ("bendAlongSpline", json!({"material": "../notes.png", "fit": "squash"})),
    ] {
        scene.add_component(a, component).ok();
        let before = scene.component(a, component).unwrap();
        assert!(scene.set_component(a, component, bad.clone()).is_err(), "{component} accepted {bad}");
        assert_eq!(scene.component(a, component).unwrap(), before, "{component} changed on a refusal");
    }
    let fine = json!({"points": [point(0.0), point(1.0)], "closed": true});
    assert!(scene.set_component(a, "spline", fine).is_ok(), "a spline at most this large is kept");
}

#[test]
fn loading_rejects_broken_documents() {
    let (scene, _) = tree();
    let good = scene.to_doc();

    let mut wrong_format = good.clone();
    wrong_format.format = "something.else".into();
    let mut child_first = good.clone();
    child_first.objects.swap(0, 1);
    let mut duplicate = good.clone();
    duplicate.objects.push(good.objects[0].clone());
    let mut unknown_component = good.clone();
    unknown_component.objects[0].components.insert("mystery".into(), json!(1));

    for (what, broken) in [("format", wrong_format), ("order", child_first), ("duplicate", duplicate), ("component", unknown_component)] {
        assert!(Scene::from_doc(&broken).is_err(), "accepted a document with a bad {what}");
    }
    let _: SceneDoc = good;
}

#[test]
fn version_1_scenes_load_with_their_script_moved_into_the_list() {
    let v1 = json!({
        "format": "bayleaf.scene",
        "version": 1,
        "objects": [{"id": "0123456789abcdef0123456789abcdef", "parent": null, "components": {
            "name": "Old", "script": {"module": "scripts/spinner.wasm", "properties": {"speed": 60}}
        }}]
    });
    let doc: SceneDoc = serde_json::from_value(v1).unwrap();
    let scene = Scene::from_doc(&doc).unwrap();
    let id = scene.children(None)[0];
    let scripts = scene.get::<crate::components::Scripts>(id).unwrap();
    assert_eq!(scripts.0.len(), 1);
    assert_eq!(scripts.0[0].display_name(), "Spinner");
    assert_eq!(scene.to_doc().version, doc::VERSION);
}

#[test]
fn older_meshes_and_scatter_layers_get_their_shape_s_file_as_their_model() {
    let object = |id: &str, components: serde_json::Value| json!({"id": id, "parent": null, "components": components});
    let mesh = |extra: serde_json::Value| {
        let mut mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5});
        mesh.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        mesh
    };
    let layer = |extra: serde_json::Value| {
        let mut layer = json!({"name": "L", "color": [1, 1, 1, 1], "density": 1, "scale": [1, 1], "fade": [1, 2], "maxSlope": 30});
        layer.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        layer
    };
    let older = |version: u32| -> SceneDoc {
        serde_json::from_value(json!({"format": "bayleaf.scene", "version": version, "objects": [
            object("00000000000000000000000000000001", json!({"mesh": mesh(json!({"shape": "sphere"}))})),
            object("00000000000000000000000000000002", json!({"mesh": mesh(json!({"shape": "quad", "model": "models/rock.glb"}))})),
            object("00000000000000000000000000000003", json!({"mesh": mesh(json!({}))})),
            object("00000000000000000000000000000004", json!({"scatter": {"layers": [layer(json!({"shape": "plane"})), layer(json!({}))]}})),
        ]}))
        .unwrap()
    };
    let scene = Scene::from_doc(&older(53)).unwrap();
    let models: Vec<String> = scene.children(None).iter().filter_map(|id| scene.get::<crate::components::Mesh>(*id)).map(|m| m.model.clone()).collect();
    assert_eq!(models, ["shapes/Sphere.glb", "models/rock.glb", "shapes/Cube.glb"], "a model already named stays");
    let scatter = scene.children(None).iter().find_map(|id| scene.get::<crate::terrain::Scatter>(*id)).unwrap();
    assert_eq!(scatter.layers.iter().map(|l| l.model.as_str()).collect::<Vec<_>>(), ["shapes/Plane.glb", "shapes/Cube.glb"]);
    let saved = serde_json::to_string(&scene.to_doc()).unwrap();
    assert!(!saved.contains("\"shape\""), "saving writes only the model: {saved}");
    assert!(Scene::from_doc(&older(doc::VERSION)).is_err(), "a scene of this version has no shape to move");
}

#[test]
fn version_55_2d_objects_load_with_the_settings_57_added_left_off() {
    let v55 = json!({"format": "bayleaf.scene", "version": 55, "objects": [{"id": "00000000000000000000000000000001", "parent": null, "components": {
        "collider2d": {"shape": "box", "size": [1, 1], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false},
        "sprite": {"color": [1, 1, 1, 1], "size": [2, 1], "image": "panel.png"},
        "light2d": {"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 5, "falloff": 1, "angle": 60, "softness": 0.3},
    }}]});
    let scene = Scene::from_doc(&serde_json::from_value(v55).unwrap()).unwrap();
    let id = scene.children(None)[0];
    let collider = scene.get::<crate::components::Collider2d>(id).unwrap();
    assert!(!collider.one_way, "solid from every side, as before");
    assert!(!scene.get::<crate::components::Sprite>(id).unwrap().slices.cut(), "the whole image stretched, as before");
    assert!(!scene.get::<crate::components::Sprite>(id).unwrap().region.is_part(), "all of its image shown, as before");
    assert_eq!(scene.get::<crate::components::Light2d>(id).unwrap().shadows, crate::components::Shadows2d::None, "light passes everything, as before");
}

#[test]
fn version_57_spline_points_load_smooth_and_unrolled_and_save_without_either() {
    let v57 = json!({"format": "bayleaf.scene", "version": 57, "objects": [{"id": "00000000000000000000000000000001", "parent": null, "components": {
        "spline": {"points": [{"position": [0, 0, 0], "in": [-1, 0, 0], "out": [1, 0, 0]}, {"position": [4, 0, 0], "in": [-1, 0, 0], "out": [1, 0, 0]}], "closed": false},
    }}]});
    let scene = Scene::from_doc(&serde_json::from_value(v57).unwrap()).unwrap();
    let spline = scene.get::<crate::spline::Spline>(scene.children(None)[0]).unwrap();
    assert!(spline.points.iter().all(|p| p.mode == crate::spline::HandleMode::Smooth && p.roll == 0.0), "as they behaved before");
    let saved = serde_json::to_string(&scene.to_doc()).unwrap();
    assert!(!saved.contains("\"mode\"") && !saved.contains("\"roll\""), "the defaults are not written: {saved}");
}

#[test]
fn an_older_scene_s_tile_map_cells_open_as_its_one_layer_and_save_as_layers() {
    let older: SceneDoc = serde_json::from_value(json!({"format": "bayleaf.scene", "version": 55, "objects": [
        {"id": "00000000000000000000000000000001", "parent": null, "components": {
            "tileMap": {"tileSet": "", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 0, "order": 0, "cells": [[0, 0, 1], [3, 0, 2]]}
        }}
    ]}))
    .unwrap();
    let scene = Scene::from_doc(&older).unwrap();
    let map = scene.get::<crate::components::TileMap>(scene.children(None)[0]).unwrap();
    assert_eq!((map.tile_layers.len(), map.tile(0, 3, 0)), (1, Some(2)));
    assert_eq!(map.grid, crate::components::TileGrid::Square, "older maps were square");
    let saved = scene.to_doc();
    assert_eq!(saved.version, doc::VERSION);
    let map = &saved.objects[0].components["tileMap"];
    assert!(map.get("cells").is_none() && map["tileLayers"][0]["cells"] == json!([[0, 0, 1], [3, 0, 2]]), "{map}");
}

#[test]
fn script_names_come_from_the_module_file() {
    let name = |module: &str| crate::components::ScriptRef { module: module.into(), properties: Default::default() }.display_name();
    assert_eq!(name("scripts/player_controller.wasm"), "Player Controller");
    assert_eq!(name(r"a\b\mover.wasm"), "Mover");
    assert_eq!(name("scripts/door_opener.bscript"), "Door Opener", "visual scripts lose their extension too");
}

#[test]
fn exported_subtrees_import_as_copies_with_new_ids_in_place() {
    let mut scene = Scene::new();
    let a = scene.create_object(None, "A").unwrap();
    let b = scene.create_object(None, "B").unwrap();
    let child = scene.create_object(Some(a), "Child").unwrap();
    scene.create_object(Some(child), "Grandchild").unwrap();
    scene.set_component(a, "transform", serde_json::json!({"position": [1, 2, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();

    // A root inside another root is copied once.
    let copied = scene.export(&[a, child]).unwrap();
    assert_eq!(copied.len(), 3);
    let tops = scene.import(&copied, None, Some(1)).unwrap();
    assert_eq!(tops.len(), 1);
    let copy = tops[0];
    assert_ne!(copy, a, "copies get new ids");
    assert_eq!(scene.children(None), [a, copy, b], "placed at the index");
    assert_eq!(scene.component(copy, "transform").unwrap(), scene.component(a, "transform").unwrap());
    let copy_child = scene.children(Some(copy))[0];
    assert_eq!(scene.name(copy_child), Some("Child"));
    assert_eq!(scene.children(Some(copy_child)).len(), 1, "the whole subtree is copied");
    assert!(scene.is_inside(scene.children(Some(copy_child))[0], copy));

    // Broken data is refused.
    let mut orphan = copied.clone();
    orphan.remove(0);
    assert!(scene.import(&orphan, None, None).is_err(), "a child listed without its parent");
    let mut bad = copied;
    bad[0].components.insert("transform".into(), serde_json::json!({"position": "up"}));
    assert!(scene.import(&bad, None, None).is_err());
}

#[test]
fn an_inspector_layout_is_checked_against_the_declared_properties() {
    use crate::components::{DeclaredProperty, PropertyType, PropertyValue};
    use crate::inspector::{InspectorItem, parse};
    let declared = [
        DeclaredProperty {
            name: "speed".into(),
            ty: PropertyType::Number,
            shape: crate::components::PropertyShape::Single,
            default: PropertyValue::Number(1.0),
        },
        DeclaredProperty {
            name: "mode".into(),
            ty: PropertyType::WholeNumber,
            shape: crate::components::PropertyShape::Single,
            default: PropertyValue::Number(0.0),
        },
        DeclaredProperty {
            name: "label".into(),
            ty: PropertyType::Text,
            shape: crate::components::PropertyShape::Single,
            default: PropertyValue::Text(String::new()),
        },
    ];
    let layout = serde_json::json!([
        {"group": "Movement", "closed": true, "items": [
            {"property": "speed", "label": "Top speed", "hint": "Units a second", "range": [0, 20], "slider": true, "showIf": ["mode", 1]},
            {"button": "Jump", "message": "jump"}
        ]},
        {"property": "mode", "choices": ["Walk", "Run"]},
        {"note": "Careful", "warning": true}
    ]);
    let items = parse(&layout, &declared).unwrap();
    let InspectorItem::Group { closed: true, items: inner, .. } = &items[0] else { panic!("a closed group first: {items:?}") };
    let InspectorItem::Property(speed) = &inner[0] else { panic!("{inner:?}") };
    assert_eq!((speed.range, speed.slider), (Some((0.0, 20.0)), true));
    assert!(!speed.overridable, "a range holds typed values unless it says otherwise");
    let past = serde_json::json!([{"property": "speed", "range": [0, 20], "overridable": true}]);
    assert!(matches!(&parse(&past, &declared).unwrap()[0], InspectorItem::Property(p) if p.overridable), "overridable goes with a range");
    assert!(speed.show_if.as_ref().unwrap().holds(&PropertyValue::Number(1.0)));
    assert!(!speed.show_if.as_ref().unwrap().holds(&PropertyValue::Number(0.0)));

    for (bad, why) in [
        (serde_json::json!([{"property": "nope"}]), "does not declare"),
        (serde_json::json!([{"property": "speed"}, {"property": "speed"}]), "twice"),
        (serde_json::json!([{"property": "label", "range": [0, 1]}]), "a range is for numbers"),
        (serde_json::json!([{"property": "speed", "range": [5, 1]}]), "lower first"),
        (serde_json::json!([{"property": "speed", "slider": true}]), "needs a range"),
        (serde_json::json!([{"property": "speed", "overridable": true}]), "needs a range"),
        (serde_json::json!([{"note": "x", "overridable": true}]), "does not go with"),
        (serde_json::json!([{"property": "speed", "choices": ["a"]}]), "choices are for"),
        (serde_json::json!([{"button": "Go"}]), "needs the message"),
        (serde_json::json!([{"note": "x", "group": "y"}]), "exactly one"),
        (serde_json::json!([{"note": "x", "slider": true}]), "does not go with"),
        (serde_json::json!([{"property": "speed", "showIf": ["mode", "fast"]}]), "is not a"),
        (
            serde_json::json!([{"group": "a", "items": [{"group": "b", "items": [{"group": "c", "items": [{"group": "d", "items": [{"group": "e"}]}]}]}]}]),
            "nest",
        ),
    ] {
        let error = parse(&bad, &declared).expect_err(why);
        assert!(error.contains(why), "{bad}: {error}");
    }
}

#[test]
fn post_processing_antialiasing_reads_old_on_and_off_and_the_new_choices() {
    use crate::post::{Antialiasing, PostProcessing};
    let file = |version: u32, value: &str| format!(r#"{{"format": "bayleaf.post", "version": {version}, "post": {{"antialiasing": {value}}}}}"#);
    assert_eq!(PostProcessing::from_text(&file(2, "true")).unwrap().antialiasing, Antialiasing::Fast, "on was the quick blend");
    assert_eq!(PostProcessing::from_text(&file(2, "false")).unwrap().antialiasing, Antialiasing::Off);
    assert_eq!(PostProcessing::from_text(&file(3, r#""fine""#)).unwrap().antialiasing, Antialiasing::Fine);
    assert!(PostProcessing::from_text(&file(3, r#""best""#)).is_err(), "only off, fast or fine");
    let written = PostProcessing { antialiasing: Antialiasing::Fine, ..PostProcessing::default() }.to_text();
    assert!(written.contains(r#""antialiasing": "fine""#), "{written}");
}

#[test]
fn list_and_map_script_properties_come_back_from_the_file_as_they_went() {
    use crate::components::{PropertyShape, PropertyType, PropertyValue, ScriptRef, Scripts};
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Spawner").unwrap();
    // Three numbers in a list are a list, not a vector.
    let list = PropertyValue::List { list: [1.0, 2.0, 3.0].map(PropertyValue::Number).to_vec() };
    let map = PropertyValue::Map { map: [("easy".to_owned(), PropertyValue::Number(3.0))].into() };
    let script = ScriptRef { module: "waves.bscript".into(), properties: [("waves".to_owned(), list.clone()), ("by".to_owned(), map.clone())].into() };
    scene.set(id, Scripts(vec![script])).unwrap();
    let saved = serde_json::to_string(&scene.to_doc()).unwrap();
    let back = Scene::from_doc(&serde_json::from_str::<SceneDoc>(&saved).unwrap()).unwrap();
    let properties = &back.get::<Scripts>(id).unwrap().0[0].properties;
    assert_eq!(properties.get("waves"), Some(&list));
    assert_eq!(properties.get("by"), Some(&map));
    assert!(list.fits_shape(PropertyType::WholeNumber, PropertyShape::List) && !list.fits_shape(PropertyType::Vector, PropertyShape::Single));
}

#[test]
fn a_key_sets_its_object_s_transform_until_the_object_is_deleted() {
    use crate::components::Transform;
    let (mut scene, [a, _, _, b]) = tree();
    let key = scene.key(a).unwrap();
    let mark = scene.transform_mark();
    let moved = Transform { position: [3.0, 0.0, 0.0], ..Transform::default() };
    assert!(scene.set_transform(key, moved.clone()));
    assert_eq!(scene.get::<Transform>(a), Some(&moved));
    assert_eq!(scene.transforms_written_since(mark), Some(&[a][..]), "logged as a write");
    assert!(!scene.set_transform(key, Transform { position: [f64::NAN, 0.0, 0.0], ..Transform::default() }), "not finite");
    scene.delete_object(a).unwrap();
    // The deleted object's place may be another object's now; the key reaches neither.
    let c = scene.create_object(None, "C").unwrap();
    assert!(!scene.set_transform(key, moved.clone()));
    assert_ne!(scene.get::<Transform>(c), Some(&moved));
    assert_ne!(scene.get::<Transform>(b), Some(&moved));
}

#[test]
fn transform_writes_since_a_mark_are_listed_and_a_mark_too_old_says_so() {
    let (mut scene, [a, child, _, b]) = tree();
    let mark = scene.transform_mark();
    let moved = crate::components::Transform { position: [1.0, 2.0, 3.0], rotation: [0.0; 3], scale: [1.0; 3] };
    scene.set(a, moved.clone()).unwrap();
    scene.set_component(b, "transform", json!({"position": [4, 5, 6], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    scene.set(child, crate::components::Name("Renamed".to_owned())).unwrap();
    assert_eq!(scene.transforms_written_since(mark), Some(&[a, b][..]), "the moved objects, not the renamed one");
    assert_eq!(scene.transforms_written_since(scene.transform_mark()), Some(&[][..]), "nothing since now");
    // Many more writes than objects: the log starts again, and the first mark no longer reaches.
    for _ in 0..5000 {
        scene.set(a, moved.clone()).unwrap();
    }
    assert_eq!(scene.transforms_written_since(mark), None);
}

#[test]
fn changes_since_a_mark_name_the_objects_and_say_when_they_cannot() {
    let (mut scene, [a, child, _, b]) = tree();
    let (mark, order) = (scene.change_mark(), scene.order());
    scene.set(a, crate::components::Transform { position: [1.0, 2.0, 3.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    assert_eq!(scene.changed_since(mark), Some(&[][..]), "a transform is not a change of the object's own");
    scene.set(child, crate::components::Name("Renamed".to_owned())).unwrap();
    scene.set_component(b, "pointLight", json!({"color": [1, 1, 1], "intensity": 2, "range": 4})).unwrap_err();
    scene.add_component(b, "pointLight").unwrap();
    scene.set_component(b, "pointLight", json!({"color": [1, 1, 1], "intensity": 2, "range": 4})).unwrap();
    assert_eq!(scene.changed_since(mark), Some(&[child, b, b][..]), "each change, in order");
    let structure = scene.structure();
    scene.add_component(a, "pointLight").unwrap();
    assert_ne!(scene.structure(), structure, "a component added");
    assert_eq!(scene.order(), order, "the same objects in the same places");
    let c = scene.create_object(Some(b), "C").unwrap();
    assert!(scene.changed_since(mark).is_some_and(|changed| changed.ends_with(&[c])) && scene.order() != order, "a new object");
    let order = scene.order();
    scene.reparent(c, None, None).unwrap();
    assert!(scene.changed_since(mark).is_some_and(|changed| changed.ends_with(&[c])) && scene.order() != order, "an object moved in the hierarchy");
    let order = scene.order();
    scene.delete_object(c).unwrap();
    assert_ne!(scene.order(), order, "an object gone");
    assert_eq!(scene.changed_since(scene.change_mark()), Some(&[][..]), "nothing since now");
    assert_eq!(Scene::new().changed_since(mark), None, "another scene's mark");
    let now = scene.change_mark();
    scene.note_changed();
    assert_eq!(scene.changed_since(now), None, "a change in place that names no objects");
    // Many more changes than objects: the log starts again, and the first mark no longer reaches.
    let now = scene.change_mark();
    for i in 0..5000 {
        scene.set(a, crate::components::Name(format!("A {i}"))).unwrap();
    }
    assert_eq!(scene.changed_since(now), None);
}

#[test]
fn data_files_read_their_values_where_they_fit_and_the_shape_defaults_elsewhere() {
    use crate::data::{DataField, DataFile, DataShape};
    let mut health = DataField::new("health", PropertyType::Number, PropertyShape::Single);
    health.default = PropertyValue::Number(100.0);
    let mut waves = DataField::new("waves", PropertyType::WholeNumber, PropertyShape::List);
    waves.default = PropertyValue::List { list: vec![PropertyValue::Number(3.0)] };
    let shape = DataShape {
        fields: vec![health, waves, DataField::new("drop", PropertyType::Prefab, PropertyShape::Single)],
        menu: "Enemies/Enemy Type".to_owned(),
        description: "A foe and its waves".to_owned(),
    };
    shape.validate().unwrap();
    let mut data = DataFile::new("data/enemy.bshape");
    data.values.insert("health".to_owned(), PropertyValue::Number(40.0));
    data.values.insert("drop".to_owned(), PropertyValue::Text("coin.bsound".to_owned()));
    data.values.insert("gone".to_owned(), PropertyValue::Flag(true));
    let read = data.resolved(&shape);
    assert_eq!(read["health"].value, PropertyValue::Number(40.0), "its own value");
    assert_eq!(read["waves"].value, PropertyValue::List { list: vec![PropertyValue::Number(3.0)] }, "unset: the default");
    assert_eq!(read["drop"].value, PropertyValue::Text(String::new()), "a path of the wrong kind reads as the default");
    assert!(!read.contains_key("gone"), "only the shape's fields are read");
    assert_eq!(data.problems(&shape).len(), 2, "the misfit and the unknown value are reported: {:?}", data.problems(&shape));
    // The files read back as written.
    assert_eq!(DataShape::from_text(&shape.to_text()).unwrap(), shape);
    assert_eq!(DataFile::from_text(&data.to_text()).unwrap(), data);
}

/// engine-issues 24: a data file's text may be longer than a script property's, up to
/// `data::MAX_TEXT`; past it, and for any value that is none, the error names the value and why.
#[test]
fn data_file_text_goes_past_a_property_s_limit_and_errors_say_which_value_and_why() {
    use crate::components::MAX_PROPERTY_TEXT;
    use crate::data::{DataFile, DataShape, MAX_TEXT};
    // A map field's default written as a plain object, as a script's description writes one.
    let shape_text = r#"{"format": "bayleaf.shape", "version": 4, "fields": [
        {"name": "start", "type": "text", "default": "start"},
        {"name": "nodes", "type": "map:text:text", "default": {}},
        {"name": "steps", "type": "list:whole", "default": [1, 2]}]}"#;
    let shape = DataShape::from_text(shape_text).unwrap();
    assert_eq!(shape.fields[1].default, PropertyValue::Map { map: Default::default() }, "a plain {{}} is an empty map");
    assert_eq!(shape.fields[2].default, PropertyValue::List { list: vec![PropertyValue::Number(1.0), PropertyValue::Number(2.0)] });
    assert!(shape.to_text().contains("\"map\": {}"), "and is written as the scene keeps maps");
    assert_eq!(DataShape::from_text(&shape.to_text()).unwrap(), shape);
    let wrong = shape_text.replace(r#""default": {}"#, r#""default": 5"#);
    let said = DataShape::from_text(&wrong).unwrap_err().to_string();
    assert!(said.contains("nodes") && said.contains("map"), "a default that is no map says which field and what a map is: {said}");

    // A line of 1214 bytes, past a script property's limit, is kept.
    let long = "ą".repeat(607);
    assert!(long.len() > MAX_PROPERTY_TEXT);
    let mut data = DataFile::new("data/dialogue.bshape");
    let nodes = PropertyValue::Map { map: [("start".to_owned(), PropertyValue::Text(long.clone()))].into() };
    data.values.insert("nodes".to_owned(), nodes.clone());
    data.validate().unwrap();
    assert_eq!(DataFile::from_text(&data.to_text()).unwrap(), data, "it reads back as written");
    assert_eq!(data.resolved(&shape)["nodes"].value, nodes, "and reads as its own value, not the default");
    assert!(data.problems(&shape).is_empty(), "{:?}", data.problems(&shape));

    // Past the data file's limit, the error says which value, how long and the limit.
    let too_long = PropertyValue::Map { map: [("start".to_owned(), PropertyValue::Text("x".repeat(MAX_TEXT + 1)))].into() };
    data.values.insert("nodes".to_owned(), too_long.clone());
    let said = data.validate().unwrap_err();
    assert!(said.contains("nodes") && said.contains(&(MAX_TEXT + 1).to_string()) && said.contains(&MAX_TEXT.to_string()), "{said}");
    let why = shape.fields[1].misfit(&too_long).unwrap();
    assert!(why.contains("\"start\"") && why.contains("bytes"), "against its field, the key that does not fit is named: {why}");
    // A script property keeps its own, shorter limit.
    assert!(!PropertyValue::Text(long).fits(PropertyType::Text), "a script property's text stays at most {MAX_PROPERTY_TEXT} bytes");

    // A value that is none says what values are.
    let plain = serde_json::from_value::<PropertyValue>(json!({"start": "Hello"})).unwrap_err().to_string();
    assert!(plain.contains("{\"map\""), "a plain object as a kept value says how a map is written: {plain}");
}

#[test]
fn enums_read_back_as_written_and_refuse_names_that_cannot_be_chosen() {
    use crate::enums::{EnumList, MAX_FLAGS, MAX_VALUES};
    let names = |values: &[&str]| EnumList { values: values.iter().map(|v| (*v).to_owned()).collect(), flags: false };
    let list = names(&["Easy", "Normal", "Hard"]);
    assert_eq!(EnumList::from_text(&list.to_text()).unwrap(), list);
    assert!(names(&["Easy", "Easy"]).validate().is_err(), "two alike");
    assert!(names(&[" Easy"]).validate().is_err(), "spaces around");
    assert!(names(&[""]).validate().is_err(), "empty");
    assert!(
        names(&["two
lines"])
        .validate()
        .is_err(),
        "two lines"
    );
    let many: Vec<String> = (0..=MAX_VALUES).map(|i| format!("v{i}")).collect();
    assert!(EnumList { values: many, flags: false }.validate().is_err(), "too many");

    // Flags read back as flags, and a version 1 file (before flags) reads as one choice at a time.
    let flags = EnumList { flags: true, ..names(&["Fire", "Ice"]) };
    assert_eq!(EnumList::from_text(&flags.to_text()).unwrap(), flags);
    let older = EnumList::from_text(r#"{"format": "bayleaf.enum", "version": 1, "values": ["A", "B"]}"#).unwrap();
    assert!(!older.flags, "a version 1 enum is one choice at a time");
    // Each flag is a bit of a whole number, so there are fewer of them; a comma would split a text.
    let bits: Vec<String> = (0..=MAX_FLAGS).map(|i| format!("v{i}")).collect();
    assert!(EnumList { values: bits.clone(), flags: false }.validate().is_ok(), "as many names as choices");
    assert!(EnumList { values: bits, flags: true }.validate().is_err(), "more flags than a whole number has bits");
    assert!(names(&["Hot, wet"]).validate().is_ok(), "a comma in a choice");
    assert!(EnumList { flags: true, ..names(&["Hot, wet"]) }.validate().is_err(), "a comma in a flag");
}

#[test]
fn a_text_holding_flags_keeps_the_names_in_the_enums_order_and_leaves_out_the_rest() {
    use crate::enums::{flag_bit, flags_in_text, flags_text, unknown_flags};
    let names: Vec<String> = ["Fire", "Ice", "Poison"].iter().map(|n| (*n).to_owned()).collect();
    assert_eq!(flags_in_text(&names, "Poison,Fire , Gone"), vec![0, 2], "found in the enum's order, spaces ignored");
    assert_eq!(flags_text(&names, &[2, 0]), "Fire, Poison", "written in the enum's order");
    assert_eq!(flags_in_text(&names, &flags_text(&names, &[0, 2])), vec![0, 2], "reads back");
    assert_eq!(unknown_flags(&names, "Fire, Gone, "), vec!["Gone"], "a name the enum lacks");
    assert!(flags_in_text(&names, "").is_empty(), "no flags");
    let (first, second) = (flag_bit(0).unwrap(), flag_bit(1).unwrap());
    assert!(first & second == 0, "each flag has a bit of its own");
    assert!(flag_bit(crate::enums::MAX_FLAGS - 1).is_some_and(|bit| bit <= i64::from(i32::MAX)), "the last fits a whole number");
    assert!(flag_bit(crate::enums::MAX_FLAGS).is_none(), "none past the last");
}

#[test]
fn choices_from_an_enum_are_only_for_one_text_or_whole_number() {
    use crate::data::{DataField, DataShape};
    let mut text = DataField::new("level", PropertyType::Text, PropertyShape::Single);
    text.choices_from = Some("enums/difficulty.benum".to_owned());
    assert!(DataShape { fields: vec![text.clone()], ..DataShape::default() }.validate().is_ok());
    let mut number = DataField::new("speed", PropertyType::Number, PropertyShape::Single);
    number.choices_from = text.choices_from.clone();
    assert!(DataShape { fields: vec![number], ..DataShape::default() }.validate().is_err(), "a number");
    let mut list = DataField::new("levels", PropertyType::Text, PropertyShape::List);
    list.choices_from = text.choices_from.clone();
    assert!(DataShape { fields: vec![list], ..DataShape::default() }.validate().is_err(), "a list");
    text.choices_from = Some("enums/difficulty.bdata".to_owned());
    assert!(DataShape { fields: vec![text], ..DataShape::default() }.validate().is_err(), "not an enum file");

    let declared = [crate::components::DeclaredProperty {
        name: "level".to_owned(),
        ty: PropertyType::Text,
        shape: PropertyShape::Single,
        default: PropertyValue::Text(String::new()),
    }];
    let parse = |item: serde_json::Value| crate::inspector::parse(&serde_json::json!([item]), &declared);
    let from = parse(serde_json::json!({"property": "level", "choicesFrom": "enums/difficulty.benum"})).unwrap();
    assert!(matches!(&from[0], crate::inspector::InspectorItem::Property(p) if p.choices_from.as_deref() == Some("enums/difficulty.benum")));
    assert!(parse(serde_json::json!({"property": "level", "choicesFrom": "a.benum", "choices": ["A"]})).is_err(), "both");
}

#[test]
fn shapes_refuse_fields_that_cannot_be_read_and_lay_groups_out_together() {
    use crate::data::{DataField, DataShape};
    use crate::inspector::InspectorItem;
    let field = |name: &str| DataField::new(name, PropertyType::Number, PropertyShape::Single);
    assert!(DataShape { fields: vec![field("a"), field("a")], ..DataShape::default() }.validate().is_err(), "two fields of one name");
    let mut bad = field("a");
    bad.default = PropertyValue::Text("x".to_owned());
    assert!(DataShape { fields: vec![bad], ..DataShape::default() }.validate().is_err(), "a default of another type");
    let mut ranged = DataField::new("name", PropertyType::Text, PropertyShape::Single);
    ranged.range = Some([0.0, 1.0]);
    assert!(DataShape { fields: vec![ranged], ..DataShape::default() }.validate().is_err(), "a range on text");
    let loose = DataField { overridable: true, ..field("a") };
    assert!(DataShape { fields: vec![loose.clone()], ..DataShape::default() }.validate().is_err(), "overridable without a range");
    let past = DataField { range: Some([0.0, 1.0]), ..loose };
    let shape = DataShape { fields: vec![past], ..DataShape::default() };
    assert!(shape.validate().is_ok(), "overridable goes with a range");
    assert!(matches!(&shape.layout()[0], InspectorItem::Property(p) if p.overridable), "and reaches the Inspector");
    assert_eq!(DataShape::from_text(&shape.to_text()).unwrap(), shape, "and is kept in the file");
    let mut unknown = field("a");
    unknown.code = "lists:number".to_owned();
    assert!(DataShape { fields: vec![unknown], ..DataShape::default() }.validate().is_err(), "a type code that names nothing");
    assert!(DataShape { menu: "Enemies//Boss".to_owned(), ..DataShape::starter() }.validate().is_err(), "a Create menu path with an empty part");
    assert!(
        DataShape {
            description: "two
lines"
                .to_owned(),
            ..DataShape::starter()
        }
        .validate()
        .is_err(),
        "a description of two lines"
    );

    let grouped = |name: &str| DataField { group: Some("Combat".to_owned()), ..field(name) };
    let shape = DataShape { fields: vec![grouped("damage"), field("speed"), grouped("range")], ..DataShape::default() };
    let layout = shape.layout();
    assert_eq!(layout.len(), 2, "the group's fields show together where its first is");
    assert!(matches!(&layout[0], InspectorItem::Group { items, .. } if items.len() == 2));
}

/// What this engine writes back after reading `path` (a scene, lighting, post-processing, baked
/// light, data shape, data or timeline file), or `refused` when it does not read it.
fn rewrite(path: &std::path::Path) -> Option<String> {
    let refused = || "refused\n".to_owned();
    let text = match path.extension().and_then(|e| e.to_str())? {
        "bscene" => Scene::load(path).map(|s| s.to_text()).unwrap_or_else(|_| refused()),
        "blight" => crate::lighting::Lighting::load(path).map(|l| l.to_text()).unwrap_or_else(|_| refused()),
        "bpost" => crate::post::PostProcessing::load(path).map(|p| p.to_text()).unwrap_or_else(|_| refused()),
        "bbake" => crate::baked::BakedLight::load(path).map(|b| b.to_text()).unwrap_or_else(|_| refused()),
        "bshape" => crate::data::DataShape::load(path).map(|s| s.to_text()).unwrap_or_else(|_| refused()),
        "bdata" => crate::data::DataFile::load(path).map(|d| d.to_text()).unwrap_or_else(|_| refused()),
        "benum" => crate::enums::EnumList::load(path).map(|e| e.to_text()).unwrap_or_else(|_| refused()),
        "btext" => crate::text::TextTable::load(path).map(|t| t.to_text()).unwrap_or_else(|_| refused()),
        "btileset" => crate::tiles::TileSet::load(path).map(|t| t.to_text()).unwrap_or_else(|_| refused()),
        "bsave" => std::fs::read_to_string(path).ok().and_then(|t| crate::save_game::SaveGame::from_text(&t).ok()).map_or_else(refused, |s| s.to_text()),
        "btimeline" => std::fs::read_to_string(path)
            .ok()
            .and_then(|t| crate::timeline::Timeline::from_json(&t).ok())
            .map_or_else(refused, |t| format!("{}\n", t.to_json())),
        _ => return None,
    };
    Some(text)
}

fn files_below(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "expected") {
                files_below(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

/// Every file of the examples and of `tests/files` keeps reading and writing back as
/// `tests/files/expected/` says, which this test writes when `BAYLEAF_BLESS=1` is set.
#[test]
fn the_shared_files_rewrite_as_the_expected_files_say() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let expected_dir = root.join("tests").join("files").join("expected");
    let bless = std::env::var_os("BAYLEAF_BLESS").is_some_and(|v| v == "1");
    let mut inputs = Vec::new();
    files_below(&root.join("examples"), &mut inputs);
    files_below(&root.join("tests").join("files"), &mut inputs);
    let mut checked = 0;
    for input in inputs {
        let Some(written) = rewrite(&input) else { continue };
        let relative = input.strip_prefix(&root).unwrap_or(&input).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>();
        let name = relative.iter().skip_while(|c| *c == "tests" || *c == "files").cloned().collect::<Vec<_>>().join("__");
        let expected_path = expected_dir.join(&name);
        if bless {
            std::fs::create_dir_all(&expected_dir).unwrap();
            std::fs::write(&expected_path, &written).unwrap();
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(written, expected, "{} rewrites differently from {}", input.display(), expected_path.display());
        checked += 1;
    }
    assert!(checked > 20, "only {checked} shared files were found");
}

#[test]
fn file_properties_hold_paths_of_their_kind_or_nothing() {
    let path = |t: &str| PropertyValue::Text(t.to_owned());
    assert!(path("").fits(PropertyType::Data), "none");
    assert!(path("data/Goblin.BDATA").fits(PropertyType::Data), "the extension in any case");
    assert!(!path("data/goblin.bshape").fits(PropertyType::Data));
    assert!(path("sounds/hit.ogg").fits(PropertyType::Sound) && !path("sounds/hit.ogg").fits(PropertyType::Prefab));
    assert!(!path(&format!("{}.bprefab", "a".repeat(600))).fits(PropertyType::Prefab), "too long a path");
    for ty in [PropertyType::Prefab, PropertyType::Sound, PropertyType::Material, PropertyType::Data] {
        assert_eq!(PropertyType::from_code(ty.code()), Some(ty), "{} reads back", ty.code());
        assert!(ty.zero().fits(ty), "{}'s none fits", ty.code());
    }
}

#[test]
fn a_plane_collider_writes_its_plane_and_other_shapes_do_not() {
    use crate::components::{Collider, ColliderShape, PlaneAxes};
    let wall = Collider { shape: ColliderShape::Plane, plane: PlaneAxes::Yz, size: [7.0, 2.0, 3.0], ..Collider::default() };
    let written = serde_json::to_value(&wall).unwrap();
    assert_eq!(written["plane"], "yz");
    assert_eq!(serde_json::from_value::<Collider>(written).unwrap(), wall, "it reads back the same");
    assert_eq!(wall.extent(), [0.0, 2.0, 3.0], "no size along the axis it faces");
    let block = Collider { plane: PlaneAxes::Yz, ..Collider::default() };
    assert!(serde_json::to_value(&block).unwrap().get("plane").is_none(), "a box leaves it out");
    assert_eq!(block.extent(), block.size);
    let older: Collider = serde_json::from_value(json!({"shape": "plane", "size": [2, 2, 2], "friction": 0.5, "restitution": 0, "trigger": false})).unwrap();
    assert_eq!(older.plane, PlaneAxes::Xz, "without one it lies across X and Z");
}

#[test]
fn a_polygon_collider_takes_only_an_outline_that_does_not_bend_inward() {
    use crate::components::{Collider2d, ColliderShape2d, SceneComponent, convex_outline};
    let polygon = |points: &[[f32; 2]]| Collider2d { shape: ColliderShape2d::Polygon, points: points.to_vec(), ..Collider2d::default() }.validate();
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    assert!(polygon(&square).is_ok());
    let mut clockwise = square;
    clockwise.reverse();
    let (turned, outline) = (convex_outline(&clockwise).unwrap(), convex_outline(&square).unwrap());
    let same_round = (0..outline.len()).any(|start| {
        let mut from = turned.clone();
        from.rotate_left(start);
        from == outline
    });
    assert!(same_round, "either way round gives the counter-clockwise outline: {turned:?} and {outline:?}");
    assert_eq!(
        convex_outline(&[[0.0, 0.0], [0.5, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).map(|c| c.len()),
        Some(4),
        "a corner on a straight edge is dropped"
    );
    assert!(polygon(&[[0.0, 0.0], [1.0, 0.0], [0.2, 0.2], [0.0, 1.0]]).is_err(), "a dart bends inward");
    assert!(polygon(&[[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]).is_err(), "a bow tie crosses itself");
    assert!(polygon(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).is_err(), "a line has no area");
    assert!(polygon(&[[0.0, 0.0], [1.0, 0.0]]).is_err());
    let box_with_a_dart = Collider2d { shape: ColliderShape2d::Box, points: vec![[0.0, 0.0], [1.0, 0.0], [0.2, 0.2], [0.0, 1.0]], ..Collider2d::default() };
    assert!(box_with_a_dart.validate().is_ok(), "other shapes leave the points alone");
}

#[test]
fn game_text_falls_back_to_the_default_language_then_the_key() {
    use crate::text::{GameTexts, TextTable};
    let mut table = TextTable::default();
    table.set("menu.start", "en", "Start");
    table.set("menu.start", "pl", "Rozpocznij");
    table.set("menu.quit", "en", "Quit");
    let mut texts = GameTexts::new(vec!["en".to_owned(), "pl".to_owned()], "en".to_owned());
    assert!(texts.add(&table).is_empty());
    assert_eq!(texts.text("menu.start", "PL"), "Rozpocznij", "codes compare in any case");
    assert_eq!(texts.text("menu.quit", "pl"), "Quit", "a missing translation shows the default language");
    assert_eq!(texts.text("menu.gone", "pl"), "menu.gone", "a missing key shows itself");
    let mut other = TextTable::default();
    other.set("menu.quit", "pl", "Wyjdź");
    assert_eq!(texts.add(&other), vec!["menu.quit".to_owned()], "a key a table already gave is a clash");
    assert_eq!(texts.text("menu.quit", "pl"), "Quit", "and the first table's texts stay");
}

#[test]
fn counted_game_text_takes_the_languages_form_for_the_count() {
    use crate::text::{GameTexts, TextTable, missing};
    let mut table = TextTable::default();
    table.set("apples.one", "en", "{count} apple");
    table.set("apples.other", "en", "{count} apples");
    table.set("apples.one", "pl", "{count} jabłko");
    table.set("apples.few", "pl", "{count} jabłka");
    table.set("apples.many", "pl", "{count} jabłek");
    table.set("lives", "en", "Lives: {count}");
    let mut texts = GameTexts::new(vec!["en".to_owned(), "pl".to_owned(), "de".to_owned()], "en".to_owned());
    texts.add(&table);
    assert_eq!(texts.text_count("apples", "en", 1), "1 apple");
    assert_eq!(texts.text_count("apples", "en", 3), "3 apples");
    assert_eq!(texts.text_count("apples", "pl", 22), "22 jabłka");
    assert_eq!(texts.text_count("apples", "pl", 25), "25 jabłek");
    assert_eq!(texts.text_count("apples", "de", 2), "2 apples", "a language without the text takes the default's, by its own form");
    assert_eq!(texts.text_count("lives", "pl", 3), "Lives: 3", "a text without forms serves every count");
    assert_eq!(texts.text_count("pears", "en", 3), "pears", "a missing key shows itself");
    let gaps = missing(&table, &["en".to_owned(), "pl".to_owned()]);
    let gaps: Vec<(&str, &str)> = gaps.iter().map(|m| (m.language.as_str(), m.key.as_str())).collect();
    assert_eq!(gaps, [("pl", "lives")], "forms a language does not use (few and many in English, other in Polish) are not missing in it");
}

#[test]
fn a_language_is_named_in_itself_for_the_language_menu() {
    use crate::text::own_name;
    assert_eq!(own_name("PL"), Some("Polski"));
    assert_eq!(own_name("zh-TW"), Some("繁體中文"), "Taiwan writes Traditional characters");
    assert_eq!(own_name("de-AT"), Some("Deutsch"), "a region falls back to its language");
    assert_eq!(own_name("tlh"), None);
}

#[test]
fn game_text_placeholders_fill_by_name() {
    use crate::text::{fill, placeholders};
    let value = |name: &str| (name == "score").then(|| "12".to_owned());
    assert_eq!(fill("Score: {score}!", &value), "Score: 12!");
    assert_eq!(fill("{other} and {score}", &value), "{other} and 12", "an unknown name stays as written");
    assert_eq!(fill("{{score}} {", &value), "{score} {", "doubled braces are braces");
    assert_eq!(placeholders("{a} {b} {a} {{c}}"), vec!["a".to_owned(), "b".to_owned()]);
}

#[test]
fn the_starting_language_is_the_saved_one_then_the_systems_then_the_default() {
    use crate::text::choose_language;
    let offered = vec!["en".to_owned(), "pl".to_owned(), "pt-BR".to_owned()];
    assert_eq!(choose_language(&offered, "en", Some("PL"), Some("pt-BR")), "pl", "the player's own choice first");
    assert_eq!(choose_language(&offered, "en", Some("de"), Some("pl_PL.UTF-8")), "pl", "a choice the game no longer offers is passed over");
    assert_eq!(choose_language(&offered, "en", None, Some("pt-PT")), "pt-BR", "a language of the same family");
    assert_eq!(choose_language(&offered, "en", None, Some("ja-JP")), "en");
    // Whichever of a family's scripts comes first, the system's own script is chosen.
    for chinese in [["en", "zh-Hans", "zh-Hant"], ["en", "zh-Hant", "zh-Hans"]] {
        let offered: Vec<String> = chinese.iter().map(|c| (*c).to_owned()).collect();
        assert_eq!(choose_language(&offered, "en", None, Some("zh-Hant-TW")), "zh-Hant", "{offered:?}: a shorter form of the system's code");
        assert_eq!(choose_language(&offered, "en", None, Some("zh_TW")), "zh-Hant", "{offered:?}: Taiwan writes Traditional characters");
        assert_eq!(choose_language(&offered, "en", None, Some("zh-HK")), "zh-Hant", "{offered:?}");
        assert_eq!(choose_language(&offered, "en", None, Some("zh-CN")), "zh-Hans", "{offered:?}");
    }
    let serbian = vec!["en".to_owned(), "sr-Cyrl".to_owned(), "sr-Latn".to_owned()];
    assert_eq!(choose_language(&serbian, "en", None, Some("sr-Latn-RS")), "sr-Latn");
}

#[test]
fn a_text_table_too_large_to_read_back_is_not_written() {
    use crate::text::{MAX_TEXT, TextTable};
    let dir = std::env::temp_dir().join(format!("bayleaf-scene-text-size-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("big.btext");
    let mut small = TextTable::default();
    small.set("menu.start", "en", "Start");
    small.save(&path).unwrap();
    // Every key and text within the limits, but the file larger than a table is read.
    let mut big = TextTable::default();
    let text = "x".repeat(MAX_TEXT);
    for n in 0..=crate::data::MAX_FILE_BYTES as usize / MAX_TEXT {
        big.set(&format!("line.{n}"), "en", &text);
    }
    assert!(big.validate().is_ok() && big.to_text().len() as u64 > crate::data::MAX_FILE_BYTES);
    assert!(big.save(&path).is_err(), "a table that would not read back is refused");
    assert_eq!(TextTable::load(&path).unwrap(), small, "and the old file is kept");
    std::fs::remove_dir_all(&dir).ok();
}

/// Spreadsheets save a tab-separated cell holding a quote in quotes, with its quotes doubled.
#[test]
fn tsv_cells_a_spreadsheet_quoted_come_back_as_they_were() {
    use crate::text::{TextTable, from_delimited, to_delimited};
    let (_, rows) = from_delimited("key\ten\r\nintro\t\"Say \"\"hi\"\"\"\r\nquit\tSay \"bye\"\r\n", '\t').unwrap();
    assert_eq!(rows, vec![("intro".to_owned(), vec!["Say \"hi\"".to_owned()]), ("quit".to_owned(), vec!["Say \"bye\"".to_owned()])]);
    let mut table = TextTable::default();
    table.set("intro", "en", "\"Run!\" she said");
    let written = to_delimited(&table, &["en".to_owned()], '\t');
    assert!(written.contains("\"\"\"Run!\"\" she said\""), "a cell holding a quote goes out quoted, as a spreadsheet reads it: {written}");
    let (_, rows) = from_delimited(&written, '\t').unwrap();
    assert_eq!(rows[0].1, vec!["\"Run!\" she said".to_owned()]);
}

/// A TSV cell that only starts with a quote, as typed or as an older export wrote it, keeps its
/// quotes, and an unclosed one does not run on into the rows after it.
#[test]
fn tsv_cells_that_only_start_with_a_quote_are_kept_as_they_are() {
    use crate::text::from_delimited;
    let (_, rows) = from_delimited("key\ten\nhalt\t\"Halt!\" shouted the guard\nopen\t\"never closed\nnext\tStill here\n", '\t').unwrap();
    assert_eq!(
        rows,
        vec![
            ("halt".to_owned(), vec!["\"Halt!\" shouted the guard".to_owned()]),
            ("open".to_owned(), vec!["\"never closed".to_owned()]),
            ("next".to_owned(), vec!["Still here".to_owned()]),
        ]
    );
}

/// A file for translators is read a row at a time: blank rows are never kept, and reading stops at
/// the first row refused, so a hostile file costs no more memory than a table may hold.
#[test]
fn tables_for_translators_are_read_a_row_at_a_time() {
    use crate::text::{MAX_LANGUAGES, delimited_rows};
    for separator in [',', '\t'] {
        let blank = "\n".repeat(1 << 16);
        let text = format!("key{separator}en{blank}a{separator}1{blank}b{separator}2\nc{separator}3\n");
        let mut taken = Vec::new();
        let result = delimited_rows(&text, separator, |row| {
            taken.push(row);
            if taken.len() == 3 { Err("enough".to_owned()) } else { Ok(()) }
        });
        assert_eq!(result, Err("enough".to_owned()), "{separator:?}");
        assert_eq!(taken.len(), 3, "{separator:?}: no blank row is taken, and none after the one refused");
        let wide = separator.to_string().repeat(1 << 16);
        let mut cells = 0;
        let refused = delimited_rows(&wide, separator, |row| {
            cells = row.len();
            Ok(())
        });
        assert!(refused.is_err(), "{separator:?}: a row of more cells than languages");
        assert_eq!(cells, 0);
        let widest = separator.to_string().repeat(MAX_LANGUAGES);
        assert!(delimited_rows(&format!("key{widest}"), separator, |_| Ok(())).is_ok(), "{separator:?}: a key and every language");
    }
}

#[test]
fn text_tables_check_keys_languages_and_sizes() {
    use crate::text::{MAX_TEXT, TextTable};
    let with = |key: &str, code: &str, text: &str| {
        let mut table = TextTable::default();
        table.texts.entry(key.to_owned()).or_default().insert(code.to_owned(), text.to_owned());
        table.validate()
    };
    assert!(with("menu.start", "pt-BR", "Iniciar").is_ok());
    assert!(with("menu start", "en", "x").is_err(), "a space in a key");
    assert!(with("{score}", "en", "x").is_err(), "braces in a key");
    assert!(with("a", "english", "x").is_err(), "not a language code");
    assert!(with("a", "en", &"x".repeat(MAX_TEXT + 1)).is_err(), "a text too long");
    let mut twice = TextTable::default();
    twice.texts.entry("a".to_owned()).or_default().extend([("en".to_owned(), "x".to_owned()), ("EN".to_owned(), "y".to_owned())]);
    assert!(twice.validate().is_err(), "one language twice in different cases");
}

#[test]
fn text_tables_go_to_translators_and_back_as_csv_and_tsv() {
    use crate::text::{TextTable, from_delimited, to_delimited};
    let mut table = TextTable::default();
    table.set("intro", "en", "Hello, \"traveller\"\nWelcome\tin");
    table.set("intro", "pl", "Witaj\\");
    table.set("menu.quit", "en", " Quit ");
    let languages = vec!["en".to_owned(), "pl".to_owned()];
    for separator in [',', '\t', ';'] {
        let written = to_delimited(&table, &languages, separator);
        let (columns, rows) = from_delimited(&format!("\u{feff}{written}\r\n"), separator).unwrap();
        assert_eq!(columns, languages, "separator {separator:?}");
        let mut back = TextTable::default();
        for (key, cells) in rows {
            for (language, cell) in columns.iter().zip(cells) {
                back.set(&key, language, &cell);
            }
        }
        assert_eq!(back, table, "separator {separator:?}: every text comes back as it was");
    }
    assert!(from_delimited("language,en\nintro,Hi\n", ',').is_err(), "the first column is the key");
    assert!(from_delimited("key,en\nbad key,Hi\n", ',').is_err(), "a row's key is checked");
    assert!(from_delimited("key,en\nintro,\"Hi\n", ',').is_err(), "an open quote");
    assert!(from_delimited("key,en\nintro,a,b\n", ',').is_err(), "more cells than languages");
}

#[test]
fn a_shadow_caster_2d_s_opacity_and_a_light_2d_s_size_read_from_older_files_and_are_checked() {
    use crate::components::{Light2d, SceneComponent, ShadowCaster2d};
    let older: ShadowCaster2d = serde_json::from_value(json!({})).unwrap();
    assert_eq!(older.opacity, 1.0, "a caster from before opacity stops all light");
    let lamp: Light2d =
        serde_json::from_value(json!({"kind": "point", "color": [1, 1, 1], "intensity": 1, "radius": 5, "falloff": 1, "angle": 60, "softness": 0.3})).unwrap();
    assert_eq!(lamp.size, 0.0, "a light from before size takes a tenth of its radius");
    for bad in [-0.1, 1.5, f32::NAN] {
        assert!(ShadowCaster2d { opacity: bad }.validate().is_err(), "opacity {bad}");
    }
    for bad in [-1.0, f32::INFINITY, 1e9] {
        assert!(Light2d { size: bad, ..Light2d::default() }.validate().is_err(), "size {bad}");
    }
}

#[test]
fn arabic_hebrew_and_their_scripts_read_from_the_right_and_others_do_not() {
    for code in ["ar", "he", "fa-IR", "ur", "az-Arab", "AR-eg"] {
        assert!(crate::text::right_to_left(code), "{code}");
    }
    for code in ["en", "pl", "ja", "ku-Latn", "zh-Hant", "x"] {
        assert!(!crate::text::right_to_left(code), "{code}");
    }
}

#[test]
fn a_plugin_component_no_type_stands_for_is_kept_as_written_through_files_and_undo() {
    let (mut scene, [a, ..]) = tree();
    let key = "test.keptOnly.wobble";
    let value = json!({"amount": 2.5, "mode": "soft"});
    scene.add_plugin_component(a, key, value.clone()).unwrap();
    assert!(scene.add_plugin_component(a, key, json!({})).is_err(), "an object has a component once");
    assert!(scene.add_plugin_component(a, "nodots", json!({})).is_err(), "only dotted plugin keys are kept this way");
    assert!(scene.components(a).unwrap().iter().any(|(name, v)| *name == key && *v == value));
    // Read back from a file without the plugin's code.
    let doc = scene.to_doc();
    let again = Scene::from_doc(&serde_json::from_str::<SceneDoc>(&serde_json::to_string(&doc).unwrap()).unwrap()).unwrap();
    assert_eq!(again.component(a, key).unwrap(), value, "a scene file keeps it as written");
    assert_eq!(again.to_doc(), doc);
    // Changed and removed while recording, then taken back.
    scene.record_changes();
    scene.set_component(a, key, json!({"amount": 9})).unwrap();
    scene.remove_component(a, key).unwrap();
    assert!(!scene.has_component(a, key));
    let changes = scene.take_changes().unwrap();
    scene.undo_changes(&changes).unwrap();
    assert_eq!(scene.component(a, key).unwrap(), value, "undo brings it back as it was");
    assert!(matches!(scene.component(a, "test.keptOnly.other"), Err(SceneError::MissingComponent { .. })));
}

#[test]
fn a_plugin_component_of_a_registered_type_is_stored_as_that_type() {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(default)]
    struct Spin {
        speed: f64,
    }
    let key = "test.typed.spin";
    crate::registry::register_native(crate::registry::ComponentKind::of_value::<Spin>(key, "Spin", "Test/Spin")).unwrap();
    assert!(
        crate::registry::register_native(crate::registry::ComponentKind::of_value::<Spin>("spin", "Spin", "")).is_err(),
        "a plugin's key has the plugin's id"
    );
    let mut scene = Scene::new();
    let a = scene.create_object(None, "A").unwrap();
    scene.add_component(a, key).unwrap();
    scene.set_component(a, key, json!({"speed": 3.0})).unwrap();
    assert_eq!(scene.get::<Spin>(a), Some(&Spin { speed: 3.0 }), "systems reach it as itself");
    let doc = scene.to_doc();
    let again = Scene::from_doc(&doc).unwrap();
    assert_eq!(again.get::<Spin>(a), Some(&Spin { speed: 3.0 }));
    assert!(scene.set_component(a, key, json!({"speed": "fast"})).is_err(), "a value of the wrong shape is refused");
}

#[test]
fn a_claimed_key_is_one_name_none_of_the_scenes_own_components_has() {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(default)]
    struct Ground {
        size: f64,
    }
    let kind = |key: &'static str| crate::registry::ComponentKind::of_value::<Ground>(key, "Ground", "");
    for taken in ["transform", "mesh", "a.b.c", "Ground", ""] {
        assert!(crate::registry::register_claimed(kind(taken)).is_err(), "{taken:?}");
    }
    crate::registry::register_claimed(kind("testClaimedGround")).unwrap();
    let mut scene = Scene::new();
    let a = scene.create_object(None, "A").unwrap();
    scene.add_component(a, "testClaimedGround").unwrap();
    scene.set_component(a, "testClaimedGround", json!({"size": 3.0})).unwrap();
    assert_eq!(scene.component(a, "testClaimedGround").unwrap(), json!({"size": 3.0}), "stored as its type, by its claimed key");
    crate::registry::unregister_native("testClaimedGround");
    assert!(Scene::new().registry().find("testClaimedGround").is_none(), "taken away for scenes made after");
}

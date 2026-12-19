//! Camera Pictures, built and checked with commands alone: a camera drawing into a picture that a
//! material shows on a plane, `scene.render` showing it, and `picture.save` reading it back.

use bayleaf_core::StableId;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn pixel(image: &bayleaf_render::assets::Image, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * image.width + x) * 4) as usize;
    [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
}

fn red(p: [u8; 3]) -> bool {
    u32::from(p[0]) > u32::from(p[1]) + 60 && u32::from(p[0]) > u32::from(p[2]) + 60
}

/// The share of `image`'s middle half (each way) that is red.
fn red_middle(image: &bayleaf_render::assets::Image) -> f32 {
    let (w, h) = (image.width, image.height);
    let seen: Vec<bool> = (h / 4..h * 3 / 4).flat_map(|y| (w / 4..w * 3 / 4).map(move |x| (x, y))).map(|(x, y)| red(pixel(image, x, y))).collect();
    seen.iter().filter(|r| **r).count() as f32 / seen.len().max(1) as f32
}

#[test]
fn a_camera_picture_of_a_red_cube_shows_on_a_plane_by_command_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-camera-pictures-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Pictures");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));

    // The picture file, and a material whose Image node shows it as the plane's own light.
    run(&mut session, "asset.create", json!({"kind": "cameraPicture", "folder": project, "name": "monitor"}));
    run(&mut session, "picture.setSize", json!({"path": "monitor.bpicture", "width": 128, "height": 96}));
    assert!(registry.execute(&mut session, "picture.setSize", &json!({"path": "monitor.bpicture", "width": 4096, "height": 96})).is_err(), "too wide");
    run(&mut session, "graph.new", json!({"domain": "material"}));
    let output = u64::from(session.graph().unwrap().graph.nodes[0].id);
    let image = run(&mut session, "graph.node.add", json!({"kind": "texture", "position": [0, 0]}))["node"].as_u64().unwrap();
    run(&mut session, "graph.node.set", json!({"node": image, "name": "image", "value": "monitor.bpicture"}));
    let black = run(&mut session, "graph.node.add", json!({"kind": "color", "position": [0, 200]}))["node"].as_u64().unwrap();
    run(&mut session, "graph.node.set", json!({"node": black, "name": "color", "value": [0, 0, 0]}));
    for (from, pin, to) in [(image, "color", "emissive"), (black, "color", "baseColor")] {
        run(&mut session, "graph.link.add", json!({"from": {"node": from, "pin": pin}, "to": {"node": output, "pin": to}}));
    }
    run(&mut session, "graph.save", json!({"path": project.join("screen.bmaterial")}));

    let transform = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({"position": position, "rotation": rotation, "scale": scale});
    let create = |session: &mut Session, params: Value| -> StableId {
        let made = run(session, "scene.object.create", params);
        StableId::parse_hex(made["id"].as_str().unwrap()).unwrap()
    };
    let lens = json!({"projection": "perspective", "fov": 40, "size": 5, "near": 0.1, "far": 200});
    // The security camera comes first in the hierarchy, far behind the plane, looking at a red cube.
    let security =
        create(&mut session, json!({"name": "Security Camera", "components": {"camera": lens, "transform": transform([0.0, 1.0, -30.0], [0.0; 3], [1.0; 3])}}));
    let cube = json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9});
    create(&mut session, json!({"name": "Red Cube", "components": {"mesh": cube, "transform": transform([0.0, 1.0, -36.0], [0.0; 3], [3.0; 3])}}));
    let screen = json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "screen.bmaterial"});
    create(&mut session, json!({"name": "Monitor", "components": {"mesh": screen, "transform": transform([0.0, 1.0, 0.0], [90.0, 0.0, 0.0], [3.0; 3])}}));
    let sun = json!({"color": [1, 1, 1], "intensity": 3, "shadows": false});
    create(&mut session, json!({"name": "Sun", "components": {"directionalLight": sun, "transform": transform([0.0; 3], [-30.0, 20.0, 0.0], [1.0; 3])}}));
    let viewer = create(&mut session, json!({"name": "Viewer", "components": {"camera": lens, "transform": transform([0.0, 1.0, 4.0], [0.0; 3], [1.0; 3])}}));

    let render = |session: &mut Session, name: &str| -> Option<(bayleaf_render::assets::Image, Value)> {
        let png = base.join(name);
        let result = registry.execute(session, "scene.render", &json!({"path": png, "width": 96, "height": 96})).ok()?;
        Some((bayleaf_render::assets::load_image(&png).ok()?, result))
    };
    // Without the Camera Picture, the security camera is the game's and sees the red cube; then
    // the plane shows only the picture's stand-in.
    let Some((before, _)) = render(&mut session, "before.png") else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        return; // no GPU here
    };
    assert!(red_middle(&before) > 0.5, "the first camera sees the red cube: {}", red_middle(&before));
    let png = base.join("viewer.png");
    run(&mut session, "scene.render", json!({"path": png, "width": 96, "height": 96, "camera": viewer}));
    let plain = bayleaf_render::assets::load_image(&png).unwrap();
    assert!(red_middle(&plain) < 0.1, "before it shows a picture, the plane in front of the viewer is dark: {}", red_middle(&plain));

    run(&mut session, "scene.component.add", json!({"id": security, "component": "cameraPicture"}));
    let settings = json!({"on": true, "picture": "monitor.bpicture", "refresh": "everyFrame", "every": 2});
    run(&mut session, "scene.component.set", json!({"id": security, "component": "cameraPicture", "value": settings}));
    let mut bad = settings.clone();
    bad["picture"] = json!("monitor.png");
    assert!(
        registry.execute(&mut session, "scene.component.set", &json!({"id": security, "component": "cameraPicture", "value": bad})).is_err(),
        "not a picture file"
    );
    assert_eq!(bayleaf_render::camera_object(session.scene()), Some(viewer), "a camera drawing a picture is not the game's");

    let (after, result) = render(&mut session, "after.png").unwrap();
    assert_eq!(result["camera"], json!("scene"));
    assert!(red_middle(&after) > 0.5, "the plane shows the red cube the security camera sees: {}", red_middle(&after));

    // Turned off, the security camera is the game's again.
    let mut off = settings.clone();
    off["on"] = json!(false);
    run(&mut session, "scene.component.set", json!({"id": security, "component": "cameraPicture", "value": off}));
    assert_eq!(bayleaf_render::camera_object(session.scene()), Some(security));
    run(&mut session, "scene.component.set", json!({"id": security, "component": "cameraPicture", "value": settings}));

    // Turned to see its own monitor, the camera draws without a loop: inside its picture, the
    // picture shows as it was last drawn.
    let around = transform([0.0, 1.0, -30.0], [0.0, 180.0, 0.0], [1.0; 3]);
    run(&mut session, "scene.component.set", json!({"id": security, "component": "transform", "value": around}));
    let (itself, _) = render(&mut session, "itself.png").unwrap();
    assert!(red_middle(&itself) < 0.1, "turned away from the cube, the monitor shows no red: {}", red_middle(&itself));
    let back = transform([0.0, 1.0, -30.0], [0.0; 3], [1.0; 3]);
    run(&mut session, "scene.component.set", json!({"id": security, "component": "transform", "value": back}));

    // The picture read back, at its own size.
    let saved = run(&mut session, "picture.save", json!({"id": security, "path": base.join("picture.png")}));
    let picture = bayleaf_render::assets::load_image(&base.join("picture.png")).unwrap();
    assert_eq!((picture.width, picture.height), (128, 96), "{saved}");
    assert!(red_middle(&picture) > 0.5, "the picture is of the red cube: {}", red_middle(&picture));
    assert!(registry.execute(&mut session, "picture.save", &json!({"id": viewer, "path": base.join("viewer.png")})).is_err(), "no Camera Picture");
    run(&mut session, "picture.refresh", json!({"id": security}));
    assert!(registry.execute(&mut session, "picture.refresh", &json!({"id": viewer})).is_err(), "no Camera Picture to draw");

    // A second camera on the same picture, and more pictures than a frame draws: left out, and said.
    let mut extra = Vec::new();
    for name in ["one", "two", "three", "four"] {
        run(&mut session, "asset.create", json!({"kind": "cameraPicture", "folder": project, "name": name}));
        run(&mut session, "picture.setSize", json!({"path": format!("{name}.bpicture"), "width": 16, "height": 16}));
        let drawn = json!({"on": true, "picture": format!("{name}.bpicture"), "refresh": "whenAsked", "every": 2});
        extra.push(create(&mut session, json!({"name": name, "components": {"camera": lens, "cameraPicture": drawn}})));
    }
    let twin = json!({"camera": lens, "cameraPicture": settings});
    create(&mut session, json!({"name": "Twin", "components": twin}));
    let (_, result) = render(&mut session, "crowded.png").unwrap();
    let warnings = result["warnings"].to_string();
    assert!(warnings.contains("another camera already draws this Camera Picture"), "{warnings}");
    assert!(warnings.contains(&format!("camera {} is left out: at most 4", extra[3])), "the fifth picture is left out: {warnings}");
    assert_eq!(bayleaf_render::camera_object(session.scene()), Some(viewer), "none of them is the game's camera");

    // Inside the automation folders only.
    let outside = base.join("outside.png");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&project), std::slice::from_ref(&project)).unwrap()));
    assert!(registry.execute(&mut session, "picture.save", &json!({"id": security, "path": outside})).is_err(), "outside the write folder");
    assert!(!outside.exists());
    std::fs::remove_dir_all(&base).ok();
}

/// A script switches a Camera Picture off and on, sets when it is drawn, and asks one drawn When
/// Asked to draw again, built and checked with commands alone (no GPU: what decides a drawing is
/// the scene's, which the renderer follows).
#[test]
fn a_script_switches_a_camera_picture_off_and_asks_one_drawn_when_asked_to_draw_again() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-scripted-pictures-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Scripted");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));
    run(&mut session, "asset.create", json!({"kind": "cameraPicture", "folder": project, "name": "map"}));

    // Two visual scripts, each one On Start chain on its own object: one asks for the picture
    // again, the other switches it off and has it drawn every frame.
    let add = |session: &mut Session, kind: &str| run(session, "graph.node.add", json!({"kind": kind, "position": [0, 0]}))["node"].as_u64().unwrap();
    let start = |session: &Session| u64::from(session.graph().unwrap().graph.nodes.iter().find(|n| n.kind == "start").unwrap().id);
    let link = |session: &mut Session, from: u64, pin: &str, to: u64, into: &str| {
        run(session, "graph.link.add", json!({"from": {"node": from, "pin": pin}, "to": {"node": to, "pin": into}}));
    };
    run(&mut session, "graph.new", json!({"domain": "script"}));
    let redraw = add(&mut session, "refreshPicture");
    let first = start(&session);
    link(&mut session, first, "then", redraw, "run");
    run(&mut session, "graph.save", json!({"path": project.join("redraw.bscript")}));
    run(&mut session, "graph.new", json!({"domain": "script"}));
    let set = add(&mut session, "setComponent");
    run(&mut session, "graph.node.set", json!({"node": set, "name": "component", "value": "Camera Picture"}));
    let off = add(&mut session, "and"); // false, with nothing linked
    let every_frame = add(&mut session, "wholeNumber");
    let first = start(&session);
    link(&mut session, first, "then", set, "run");
    link(&mut session, off, "result", set, "on");
    link(&mut session, every_frame, "result", set, "refresh");
    run(&mut session, "graph.save", json!({"path": project.join("off.bscript")}));

    let lens = json!({"projection": "perspective", "fov": 40, "size": 5, "near": 0.1, "far": 200});
    let asked = json!({"on": true, "picture": "map.bpicture", "refresh": "whenAsked", "every": 2});
    let scripted = |module: &str| json!([{"module": module}]);
    let made = run(
        &mut session,
        "scene.object.create",
        json!({"name": "Map Camera", "components": {"camera": lens, "cameraPicture": asked, "scripts": scripted("redraw.bscript")}}),
    );
    let camera = StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
    let asks = |session: &Session| session.scene().picture_refreshes(camera);

    // Asked once at the start, the picture is asked for once, not again each step.
    run(&mut session, "play.start", json!({}));
    let started = asks(&session);
    run(&mut session, "play.step", json!({"seconds": 0.1}));
    let once = asks(&session);
    assert_eq!(once.1, started.1 + 1, "the script's request asks this camera's picture again, once");
    run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 3}));
    assert_eq!(asks(&session), once, "nothing asks again, so the picture keeps what it drew");
    assert!(!session.console().iter().any(|l| l.text.contains("Camera Picture")), "nothing went wrong");
    run(&mut session, "play.stop", json!({}));

    // A script switches it off: it draws no picture, and is the game's camera again.
    let picture = |session: &Session| session.scene().component(camera, "cameraPicture").unwrap();
    run(&mut session, "scene.component.set", json!({"id": camera, "component": "scripts", "value": scripted("off.bscript")}));
    run(&mut session, "play.start", json!({}));
    run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 2}));
    assert_eq!(picture(&session)["on"], json!(false), "{}", picture(&session));
    assert_eq!(picture(&session)["refresh"], json!("everyFrame"), "a choice set by its place");
    assert!(!bayleaf_scene::components::draws_picture(session.scene(), camera), "off, it is no longer drawn");
    assert_eq!(bayleaf_render::camera_object(session.scene()), Some(camera), "the game's camera again");
    assert!(registry.execute(&mut session, "picture.refresh", &json!({"id": camera})).is_err(), "an off picture is not drawn again");
    run(&mut session, "play.stop", json!({}));
    assert_eq!(picture(&session)["on"], json!(true), "stopping play puts it back");

    // Asking a picture that is off is said in the console, as `picture.refresh` refuses it.
    run(
        &mut session,
        "scene.component.set",
        json!({"id": camera, "component": "cameraPicture", "value": {"on": false, "picture": "map.bpicture", "refresh": "whenAsked", "every": 2}}),
    );
    run(&mut session, "scene.component.set", json!({"id": camera, "component": "scripts", "value": scripted("redraw.bscript")}));
    run(&mut session, "play.start", json!({}));
    run(&mut session, "play.step", json!({"seconds": 0.1}));
    assert!(session.console().iter().any(|l| l.text.contains("could not draw a Camera Picture again") && l.text.contains("is off")), "{:?}", session.console());
    run(&mut session, "play.stop", json!({}));
    std::fs::remove_dir_all(&base).ok();
}

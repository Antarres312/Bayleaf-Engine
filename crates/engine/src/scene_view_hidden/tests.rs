//! Hidden in Scene View, driven only by commands (as an agent drives it through MCP).

use bayleaf_core::StableId;
use serde_json::{Value, json};

use crate::{CommandError, CommandRegistry, Session};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn create(registry: &CommandRegistry, session: &mut Session, params: Value) -> StableId {
    let id = run(registry, session, "scene.object.create", params)["id"].as_str().unwrap().to_owned();
    StableId::parse_hex(&id).unwrap()
}

/// The objects drawn: in the Scene view's frame (with what it hides left out), else as the Game
/// view and the game gather them.
fn drawn(session: &Session, scene_view: bool) -> Vec<StableId> {
    let camera = bayleaf_render::CameraView::framing(bayleaf_core::math::DVec3::ZERO, 10.0, 1.0);
    let hidden = if scene_view { session.hidden_in_scene_view().clone() } else { Default::default() };
    let options = bayleaf_render::FrameOptions { hidden, ..bayleaf_render::FrameOptions::DEFAULT };
    bayleaf_render::extract(session.scene(), camera, options).items.iter().map(|i| i.object).collect()
}

fn hidden(registry: &CommandRegistry, session: &mut Session) -> Value {
    run(registry, session, "scene.view.hidden", Value::Null)["hidden"].clone()
}

/// A scene saved in a fresh folder: a Room holding a Crate (a cube), and a Lamp (a cube) beside it.
fn room(name: &str) -> (CommandRegistry, Session, std::path::PathBuf, [StableId; 3]) {
    let dir = std::env::temp_dir().join(format!("bayleaf-hidden-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    run(&registry, &mut session, "scene.saveAs", json!({ "path": dir.join("room.bscene") }));
    let cube = json!({ "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 });
    let room = create(&registry, &mut session, json!({ "name": "Room" }));
    let crate_id = create(&registry, &mut session, json!({ "name": "Crate", "parent": room, "components": { "mesh": cube } }));
    let lamp = create(
        &registry,
        &mut session,
        json!({ "name": "Lamp", "components": { "mesh": cube, "transform": { "position": [3, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1] } } }),
    );
    run(&registry, &mut session, "scene.save", Value::Null);
    (registry, session, dir, [room, crate_id, lamp])
}

/// The picture `scene.render` draws (with what the Scene view hides left out, when asked), or
/// `None` without a graphics adapter.
fn rendered(registry: &CommandRegistry, session: &mut Session, without_hidden: bool) -> Option<String> {
    match registry.execute(session, "scene.render", &json!({ "width": 32, "height": 32, "withoutHidden": without_hidden })) {
        Ok(result) => Some(result["png"].as_str().unwrap().to_owned()),
        Err(e) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => {
            eprintln!("no GPU, pictures skipped: {e}");
            None
        }
        Err(e) => panic!("scene.render: {e}"),
    }
}

#[test]
fn hiding_a_parent_leaves_it_and_what_is_under_it_out_of_the_scene_view_only() {
    let (registry, mut session, dir, [room, crate_id, lamp]) = room("parent");
    let file = std::fs::read_to_string(dir.join("room.bscene")).unwrap();
    let (doc, steps) = (session.scene().to_doc(), session.history().len());
    let before = rendered(&registry, &mut session, false);

    let result = run(&registry, &mut session, "scene.view.hide", json!({ "ids": [room], "hidden": true }));
    assert_eq!((result["changed"].clone(), result["hidden"].clone()), (json!(1), json!([room])));
    // The child goes with its parent from the Scene view, and only from it.
    assert!(!drawn(&session, true).contains(&crate_id), "the Scene view leaves out what is under a hidden object");
    assert!(drawn(&session, true).contains(&lamp), "and draws the rest");
    assert!(drawn(&session, false).contains(&crate_id), "the Game view still draws it");
    assert!(session.is_hidden_in_scene_view(crate_id) && !session.is_hidden_in_scene_view(lamp));
    // An editor choice: the scene, its file and the undo history do not change.
    assert!(!session.is_dirty(), "hiding does not mark the scene modified");
    assert_eq!(session.history().len(), steps, "and is no undo step");
    assert_eq!(session.scene().to_doc(), doc);
    run(&registry, &mut session, "scene.save", Value::Null);
    assert_eq!(std::fs::read_to_string(dir.join("room.bscene")).unwrap(), file, "nothing hidden is written to the file");

    // scene.render draws everything unless asked to leave out what is hidden.
    if let Some(before) = before {
        assert_eq!(rendered(&registry, &mut session, false).as_deref(), Some(before.as_str()), "by default the picture is as before");
        assert_ne!(rendered(&registry, &mut session, true).as_deref(), Some(before.as_str()), "withoutHidden leaves the Crate out");
    }

    // The game draws it; the Scene view keeps hiding it while the game plays and after.
    run(&registry, &mut session, "play.start", Value::Null);
    assert!(drawn(&session, false).contains(&crate_id), "the running game draws a hidden object");
    assert!(!drawn(&session, true).contains(&crate_id));
    run(&registry, &mut session, "play.stop", Value::Null);
    assert_eq!(hidden(&registry, &mut session), json!([room]));

    // Show All brings it back, and is then not offered.
    assert_eq!(run(&registry, &mut session, "scene.view.showAll", Value::Null)["shown"], 1);
    assert!(drawn(&session, true).contains(&crate_id));
    assert_eq!(hidden(&registry, &mut session), json!([]));
    assert!(matches!(registry.execute(&mut session, "scene.view.showAll", &Value::Null), Err(CommandError::Disabled { .. })));
    assert!(!session.is_dirty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn what_is_hidden_follows_the_object_through_undo_and_a_new_scene_starts_with_nothing_hidden() {
    let (registry, mut session, dir, [room, crate_id, _]) = room("undo");
    run(&registry, &mut session, "scene.view.hide", json!({ "ids": [room, crate_id], "hidden": true }));
    // Showing the child alone leaves it hidden through its parent.
    let shown = run(&registry, &mut session, "scene.view.hide", json!({ "ids": [crate_id], "hidden": false }));
    assert_eq!(shown["changed"], 1);
    assert!(session.is_hidden_in_scene_view(crate_id));
    // A deleted object is not listed; undo brings it back hidden.
    run(&registry, &mut session, "scene.object.delete", json!({ "id": room }));
    assert_eq!(hidden(&registry, &mut session), json!([]));
    run(&registry, &mut session, "edit.undo", Value::Null);
    assert_eq!(hidden(&registry, &mut session), json!([room]));
    // Another scene starts with nothing hidden.
    run(&registry, &mut session, "scene.new", Value::Null);
    assert!(session.hidden_in_scene_view().is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

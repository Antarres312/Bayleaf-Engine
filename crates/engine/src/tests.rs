use std::path::Path;

use serde_json::{Value, json};

use crate::{CommandError, CommandRegistry, Session};

fn create(registry: &CommandRegistry, session: &mut Session, params: Value) -> String {
    let result = registry.execute(session, "scene.object.create", &params).unwrap();
    result["id"].as_str().unwrap().to_owned()
}

#[test]
fn command_ids_are_unique() {
    let registry = CommandRegistry::with_builtins();
    let mut ids: Vec<_> = registry.list(&Session::default()).into_iter().map(|c| c.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

/// Hostile-input sweep: every command, every hostile params value. Nothing may panic, nothing
/// hostile may succeed in changing the scene.
#[test]
fn hostile_params_are_refused_for_every_command() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let real = create(&registry, &mut session, json!({"name": "Target"}));
    // A spline, so the spline commands reach their checks of points, handles and numbers.
    let curve = json!({"points": [{"position": [0, 0, 0], "in": [0, 0, 0], "out": [1, 0, 0]}, {"position": [5, 0, 0], "in": [-1, 0, 0], "out": [0, 0, 0]}]});
    let road = create(&registry, &mut session, json!({"name": "Road", "components": {"spline": curve}}));
    // A cutscene open, so the cutscene edits reach their checks.
    registry.execute(&mut session, "timeline.new", &json!({"cutscene": true})).unwrap();
    let ids: Vec<_> = registry.list(&session).into_iter().map(|c| c.id).collect();
    for id in &ids {
        for bad in [json!(1), json!("x"), json!([1, 2]), json!(true)] {
            assert!(matches!(registry.execute(&mut session, id, &bad), Err(CommandError::ParamsNotObject)), "{id} accepted {bad}");
        }
    }
    let hostile_objects = [
        json!({"id": 5, "path": [], "parent": {}, "component": 3}),
        json!({"id": "not-hex", "component": "transform", "value": null}),
        json!({"id": "0".repeat(32), "component": "transform", "value": {}}),
        json!({"id": real, "component": "transform", "value": {"position": "up"}}),
        json!({"id": real, "component": "../../etc", "value": 1}),
        json!({"id": real, "parent": real}),
        json!({"id": real, "index": -1}),
        json!({"id": real, "component": "transform", "script": 0}),
        json!({"unexpected": true}),
        json!({"wait": "yes", "safe": 7, "program": "C:/Windows/notepad.exe"}),
        json!({"id": real, "from": [i32::MIN, i32::MIN], "to": [i32::MAX, i32::MAX], "tile": 0}),
        json!({"id": real, "cells": [[i32::MAX, 0]], "tile": 4_000_000_000_u32}),
        json!({"id": real, "from": [1e300, -1e300, 0], "to": [0, 0], "point": "here"}),
        json!({"ids": [real], "layer": 4_000_000_000_u32}),
        json!({"ids": [real], "layer": "No Such Layer"}),
        json!({"ids": [real], "active": "yes"}),
        json!({"ids": [], "active": false}),
        json!({"ids": ["0".repeat(32), real], "active": true}),
        json!({"ids": "not-a-list", "active": null}),
        // scene.view.hide: a setting that is not one, no objects, one no scene has, too many.
        json!({"ids": [real], "hidden": "yes"}),
        json!({"ids": [], "hidden": true}),
        json!({"ids": ["0".repeat(32), real], "hidden": true}),
        json!({"ids": vec![real.clone(); 10_001], "hidden": true}),
        json!({"ids": [real], "hidden": true, "withoutHidden": "yes"}),
        json!({"skyColor": "blue", "ambient": 1e9}),
        json!({"sunRotation": [f64::MAX, 0, 0], "nowhere": 1}),
        json!({"path": "../../outside.btileset", "normal": "../../etc/passwd.png"}),
        json!({"path": "../../outside.btileset", "name": "G", "kind": "sidesAndCorners", "first": u32::MAX, "tiles": [[255, u32::MAX]]}),
        json!({"path": "../../outside.btileset", "tile": u32::MAX, "frames": [{"tile": 0, "seconds": f64::NAN}, {"tile": 1, "seconds": -1}]}),
        json!({"path": "../../outside.btileset", "tiles": [u32::MAX], "oneWay": "yes", "angle": f64::MAX}),
        json!({"id": real, "group": "../../etc", "cells": [[i32::MIN, i32::MAX]], "tileLayer": usize::MAX}),
        json!({"id": real, "tileLayer": 4_000_000_000_u32, "to": -1, "name": "\u{0}", "visible": "yes", "color": [2, 2, 2, 2], "collides": 1}),
        json!({"id": real, "tileLayer": 0, "depth": {"layer": i64::MAX, "order": "deep"}}),
        json!({"id": real, "tileLayer": 0, "depth": {"layer": 40_000, "order": 0, "z": 1}}),
        json!({"id": real, "name": "x".repeat(10_000), "index": usize::MAX}),
        json!({"id": real, "at": [f64::MAX, f64::NAN, 0], "cell": [i32::MAX, i32::MIN]}),
        json!({"from": "../../etc", "rate": -1, "pivot": [1e30, 0], "pixelsPerUnit": 0, "viewWidth": f64::NAN}),
        json!({"id": real, "name": 5, "value": {"x": 1}, "succeeded": "yes"}),
        json!({"name": "../../etc", "to": "", "files": ["../../outside.png"], "pack": 7, "packs": [1], "tagged": "no"}),
        json!({"name": "Base", "version": 0, "mode": "sideways", "pack": "Base", "folder": "../../outside", "game": "../../nowhere"}),
        json!({"name": "Nowhere", "version": u64::MAX, "mode": 7, "pack": "../../etc", "folder": [], "game": 3}),
        json!({"path": "../../outside", "color": "chartreuse", "badge": 7}),
        json!({"path": "C:/Windows", "color": "red", "badge": "star"}),
        json!({"base": "a<b:c", "type": "../../etc", "node": u32::MAX, "object": u64::MAX, "function": "\u{0}"}),
        json!({"script": "../../etc", "object": "0".repeat(32)}),
        json!({"script": "x".repeat(10_000), "object": "not-hex"}),
        json!({"path": "../../outside.btext", "key": "{bad key}", "language": "english", "text": 5, "to": "../../outside.csv", "from": "../../etc/passwd.tsv"}),
        json!({"file": "../../outside.png", "language": "../pl", "standIn": "C:/Windows/win.ini"}),
        json!({"file": format!("{}.png", "x".repeat(10_000)), "language": "pl", "standIn": "\u{0}.wav"}),
        json!({"file": "art/sign.png", "language": "pl", "standIn": 7}),
        json!({"id": real, "tool": "raise", "points": [[f64::MAX, 0], [1, 2, 3, 4]], "radius": f64::NAN, "strength": 1e30}),
        json!({"id": real, "tool": "flatten", "points": [[0, 0]], "radius": 1e9, "strength": -1, "falloff": 2, "height": "high"}),
        json!({"id": real, "layer": -1, "points": [], "radius": 0, "count": 1_000_000_000_u64, "erase": "yes"}),
        json!({"id": real, "layer": "No Such Layer", "points": [[0, 0, 0]], "radius": 1, "strength": 0.5}),
        json!({"resolution": u32::MAX, "size": [-1, 0], "height": f64::NAN, "path": "../../outside.bterrain"}),
        json!({"id": real, "path": "../../outside.png"}),
        json!({"id": real, "path": "C:/Windows/heights.png"}),
        json!({"id": real, "tiles": u32::MAX}),
        json!({"id": real, "tiles": 0, "folder": "../../outside"}),
        json!({"id": real, "tool": "cutHole", "points": [[f64::MAX, f64::MIN]], "radius": -1, "strength": 2}),
        json!({"id": real, "layer": 0, "points": [[0, 0, 0]], "radius": 1e9, "count": 1000, "onto": "everything"}),
        json!({"id": real, "layer": 0, "points": [[f64::MAX, 0, f64::MIN]], "radius": 1, "onto": "surfaces"}),
        json!({"id": road, "index": usize::MAX, "position": [f64::MAX, f64::MIN, 0], "world": true}),
        json!({"id": road, "index": 0, "position": [1e300, 0, 0]}),
        json!({"id": road, "after": 1, "position": [9e6, 0, 0]}),
        json!({"id": road, "index": 1, "handle": "sideways", "offset": [0, 0, 1]}),
        json!({"id": road, "index": 1, "handle": "out", "offset": [1e300, 0, 0], "end": [0, 0, 0]}),
        json!({"id": road, "index": 0, "handle": "in", "end": [f64::MAX, 0, 0]}),
        json!({"id": road, "distance": f64::MAX, "fraction": f64::NAN, "point": [f64::MAX, 0, 0], "closed": "yes"}),
        json!({"id": road, "fraction": 1e308}),
        json!({"id": road, "point": [1e308, -1e308, 1e308]}),
        json!({"id": road, "index": 0, "mode": "sideways", "roll": f64::MAX}),
        json!({"id": road, "index": 1, "roll": 1e9}),
        json!({"id": road, "index": usize::MAX, "mode": "corner"}),
        json!({"id": road, "indices": [usize::MAX, 0], "offset": f64::MAX, "distance": -1}),
        json!({"id": road, "indices": "all", "offset": 1e300}),
        json!({"id": road, "collider": "sideways"}),
        json!({"name": "Master", "rename": "\u{0}", "parent": "Master", "volume": f64::NAN, "muted": "yes", "duck": {"group": "x".repeat(10_000)}}),
        json!({"name": "Music", "lowPass": {"on": true, "cutoff": 1e30}, "echo": {"on": true, "delay": -1, "feedback": 2, "mix": f64::NAN}}),
        json!({"name": "x".repeat(10_000), "parent": "../../etc"}),
        json!({"group": "Music", "volume": f64::INFINITY}),
        json!({"group": "\u{0}".repeat(1000), "volume": 0.5}),
        json!({"name": "../../etc/passwd", "label": 5, "keepScene": "yes", "picture": 1}),
        json!({"name": "CON", "label": "x".repeat(10_000), "keepScene": true}),
        json!({"track": {"kind": "cuts"}, "time": f64::MAX, "camera": "0".repeat(32), "blend": 1e30}),
        json!({"track": {"kind": "cuts"}, "time": 0, "camera": real, "blend": -1}),
        json!({"track": {"kind": "sound", "index": usize::MAX}, "sound": "../../etc/passwd.wav", "volume": -1}),
        json!({"kind": "sound", "name": "\u{0}".repeat(100)}),
        json!({"kind": "clips", "part": real, "name": "x"}),
        json!({"kind": "teleport"}),
        json!({"track": {"kind": "event", "index": 0}, "time": 1e30, "to": f64::MIN}),
        json!({"track": {"kind": "active", "part": "0".repeat(32)}, "time": 0, "on": "yes"}),
        json!({"track": {"kind": "sound", "index": 0}, "at": "0".repeat(32), "range": f64::MAX, "name": "\u{0}"}),
        json!({"track": {"kind": "sound", "index": usize::MAX}, "at": real, "range": -1}),
        json!({"track": {"kind": "cuts"}, "name": "x".repeat(10_000), "at": null}),
        json!({"kind": "light", "part": real, "value": "warmth"}),
        json!({"kind": "post", "value": "../../etc", "part": real}),
        json!({"track": {"kind": "light", "part": real, "value": "color"}, "time": 0, "value": [2, -1, f64::MAX], "ease": "bounce"}),
        json!({"track": {"kind": "post", "value": "exposure"}, "time": f64::NAN, "value": 1e30}),
        json!({"track": {"kind": "post", "value": "bloom"}, "time": 0, "value": "bright"}),
        json!({"id": real, "time": f64::MAX, "paused": "yes"}),
        json!({"id": real, "model": "../../outside.glb"}),
        json!({"id": real, "model": "C:/Windows/model.glb"}),
        json!({"id": real, "mass": f64::NAN, "thickness": 1e30}),
        json!({"id": real, "mass": -1, "thickness": 0}),
        json!({"id": real, "joint": "x".repeat(10_000), "weight": f64::INFINITY, "target": 5}),
        json!({"id": real, "joint": "Hand.L", "weight": 2, "target": "x".repeat(10_000)}),
        json!({"id": real, "limp": "yes"}),
        json!({"id": real, "joint": "x".repeat(10_000), "lower": f64::NAN, "upper": 1e30, "limited": "yes"}),
        json!({"id": real, "joint": "Spine", "lower": 90, "upper": -90}),
        json!({"base": "../../outside.bprefab", "path": "../../outside.bprefab"}),
        json!({"base": "no-such-base.bprefab", "path": "../../etc/passwd.bprefab"}),
        json!({"path": "../../outside.ttf", "text": 5}),
        json!({"language": "zz", "font": "../../outside.ttf"}),
        json!({"font": "C:/Windows/Fonts/arial.ttf"}),
        json!({"path": "C:/Windows/Fonts/arial.ttf", "text": "\u{0}".repeat(200_000)}),
        json!({"path": "fonts/title.ttf", "settings": {"font": {"atlasSize": u32::MAX, "ranges": ["klingon"], "atlas": "sdf"}}}),
        json!({"base": "C:/Windows/base.bprefab", "path": "variant.txt"}),
        json!({"id": real, "component": "../../etc", "field": "x".repeat(10_000)}),
        json!({"id": real, "component": "pointLight", "field": 5}),
        json!({"action": "x".repeat(10_000), "bindings": ["key:".repeat(1000), "screen:", "touch:Nothing"]}),
        json!({"action": "Player/Jump", "slot": usize::MAX, "cancel": "yes"}),
        json!({"keys": [], "touches": [{"id": 1, "x": f64::MAX, "y": 0}, {"id": 1, "x": 0, "y": 0}], "screen": {"": {"x": 1e30}}, "padVibrates": 5}),
        json!({"paths": ["../../bayleaf-no-such-file", "C:/Windows/bayleaf-no-such-file"], "folder": "../../bayleaf-no-such-folder"}),
        json!({"paths": [], "folder": "C:/Windows/bayleaf-no-such-folder"}),
        json!({"paths": ["x".repeat(10_000)], "permanent": true}),
        json!({"paths": ["bayleaf-no-such-file"]}),
        json!({"path": "bayleaf-no-such-file", "paths": ["bayleaf-no-such-file"], "permanent": "yes"}),
        json!({"ids": [real, real], "axis": "x", "to": "min"}),
        json!({"ids": [real, "0".repeat(32)], "axis": "w", "to": "middle"}),
        json!({"ids": [real], "axis": "y"}),
        json!({"name": "x".repeat(10_000), "target": [f64::MAX, f64::NAN, 0], "yaw": f64::INFINITY, "distance": -1}),
        json!({"name": "\u{0}", "target": [0, 0, 0], "pitch": 1e30, "distance": 1e30, "flat": "yes"}),
        json!({"view": "../../etc", "mode": "xray", "camera": real}),
        json!({"path": "../../outside.png", "folder": "../../outside"}),
        json!({"folder": "bayleaf-no-such-folder"}),
        json!({"folder": 5}),
        json!({"id": real, "selected": ["not-hex", 5]}),
        json!({"selected": ["0".repeat(32)]}),
        json!({"nodes": [u32::MAX, 0, u32::MAX], "name": "\u{0}", "value": {"deep": [1e308]}}),
        json!({"nodes": [], "name": "x".repeat(10_000), "value": null}),
        json!({"ours": "bayleaf-no-such-file.bscene", "theirs": "../../outside.bscene", "base": "C:/Windows/bayleaf-no-such.bscene", "output": "../../bayleaf-out.bscene"}),
        json!({"ours": 5, "theirs": [], "base": {}}),
        json!({"path": "bayleaf-no-such-file.bscene", "pick": "theirs", "conflicts": [usize::MAX]}),
        json!({"path": "../../outside.bscene", "pick": "both"}),
        json!({"cli": "../../etc", "attributes": 1}),
        json!({"undo": -1, "redo": "all", "steps": u64::MAX}),
        json!({"id": "../../etc", "path": "../../outside", "on": "yes", "mode": "root", "grant": {"components": ["../../etc"], "network": true, "hosts": ["../../etc", "*", "a.com:99999"]}, "trust": 5}),
        json!({"id": "example.spinner", "grant": {"network": "yes", "hosts": [5, null, "x".repeat(100_000)]}, "url": "file:///etc/passwd"}),
        json!({"id": "example.spinner", "path": "C:/Windows", "on": true, "mode": "builtin", "trust": true, "build": true, "folder": "C:/Windows"}),
        json!({"plugin": "../../etc", "panel": 5, "tool": "", "phase": "explode", "ray": {"origin": [f64::MAX, 0, 0], "direction": [0, 0, 0]}}),
        json!({"plugin": "example.spinner", "tool": "give", "phase": "press", "ray": {"origin": "here", "direction": [1, 2]}, "hit": {"point": [f64::NAN, 0, 0], "object": "not-hex"}, "options": [], "selected": [5]}),
        json!({"plugin": "example.spinner", "panel": "spinners", "fields": {"speed": "fast", "../../etc": 1}, "id": real, "component": "example.spinner.spin"}),
        json!({"plugin": "example.ground", "tool": "raise", "phase": "press", "ray": {"origin": [0, 10, 0], "direction": [0, -1, 0]}, "surface": {"point": [f64::MAX, f64::NAN, 0], "normal": [0, 0, 0], "object": "0".repeat(32)}}),
        json!({"plugin": "example.ground", "tool": "raise", "ray": {"origin": [0, 10, 0], "direction": [0, -1, 0]}, "surface": {"point": [0, 0], "normal": "up"}}),
        json!({"id": "0".repeat(32), "plugin": 5}),
        // picture.*: a picture file outside the folders, sizes out of range, and a camera without one.
        json!({"path": "../../outside.bpicture", "width": u32::MAX, "height": 0}),
        json!({"path": "C:/Windows/screen.bpicture", "width": 64, "height": 64}),
        json!({"path": "screen.png", "width": 64, "height": 64}),
        json!({"id": real, "path": "C:/Windows/picture.png"}),
        // pack.load, pack.unload, pack.status, pack.wait and play.packsAsExported: names no pack
        // could have, waits out of range, and a switch that is not one.
        json!({"name": "x".repeat(10_000), "seconds": -1, "on": "yes"}),
        json!({"name": "../../etc", "seconds": 1e300}),
        json!({"name": "", "on": 5}),
        // edit.reloadFromDisk, edit.keepMine and the saves' force: kinds and ids no document has,
        // and switches that are not ones.
        json!({"kind": "../../etc", "id": u64::MAX, "discard": "yes"}),
        json!({"kind": "graph", "id": u64::MAX, "discard": true}),
        json!({"kind": "timeline", "id": 1}),
        json!({"kind": "scene", "discard": true, "force": 1}),
        json!({"force": "yes", "path": "../../outside.bscene"}),
        // material.variant.*: a variant outside the folders, a base out of the project, values of no type.
        json!({"path": "../../outside.bmaterial", "base": "../../etc/base.bmaterial", "name": "x".repeat(10_000), "value": {"deep": 1}}),
        json!({"path": "C:/Windows/variant.bmaterial", "base": "C:/Windows/base.bmaterial", "name": "tint", "value": [f64::MAX, 0, 0]}),
        json!({"id": real, "path": "x.bmaterial", "name": "\u{0}", "value": null}),
        // play.ui.focus, play.ui.style and play.ui.class (outside play): names no element has,
        // properties and values that do not read, classes with spaces, and changes that are none.
        json!({"id": real, "element": "x".repeat(10_000), "property": "background", "value": "#zz"}),
        json!({"id": real, "element": "Start", "property": "../../etc", "value": "x".repeat(10_000)}),
        json!({"id": real, "element": "\u{0}", "class": "a b", "change": "add"}),
        json!({"id": real, "element": "Start", "class": "x".repeat(65), "change": "explode"}),
        json!({"id": real, "element": "", "class": "", "change": "only"}),
        // scene.component.set with add: a value that does not fit adds nothing; add that is no switch.
        json!({"id": real, "component": "mesh", "value": {"model": "../../etc/passwd.png"}, "add": true}),
        json!({"id": real, "component": "pointLight", "value": {}, "add": "yes"}),
        // game.state and game.state.set: a prefix and values of the wrong types, a name too long.
        json!({"prefix": 5, "values": {"": 1}}),
        json!({"values": {"x".repeat(65): 1}, "name": "both", "value": 1}),
        json!({"values": [], "saved": true, "player": real}),
        // play.ui.text, value, show, add and remove: names no element has, kinds no element is,
        // parts outside the project, text past its limit.
        json!({"id": real, "element": "", "visible": "yes", "text": "x".repeat(5000)}),
        json!({"id": real, "name": "a:b", "what": "x".repeat(600), "into": "../../etc"}),
        json!({"id": real, "name": "Part", "what": "../../outside.bui", "into": "Nobody"}),
        // scene.component.get: a component name past any type's.
        json!({"id": real, "component": "x".repeat(10_000)}),
        // project.files.bringIn: a path of the wrong type, and a folder for one.
        json!({"path": ["C:/\\/bayleaf-no-such-folder/x.png"]}),
        json!({"path": {"folder": "assets/imported"}}),
    ];
    for id in ids.iter().filter(|id| !matches!(**id, "scene.new" | "edit.undo" | "edit.redo")) {
        for bad in &hostile_objects {
            let before = session.scene().to_doc();
            let result = registry.execute(&mut session, id, bad);
            if result.is_err() {
                assert_eq!(session.scene().to_doc(), before, "{id} changed the scene on failure with {bad}");
            }
        }
    }
    let real = bayleaf_core::StableId::parse_hex(&real).unwrap();
    assert!(session.scene().component(real, "transform").is_ok());
}

#[test]
fn unknown_command_is_an_error() {
    let registry = CommandRegistry::with_builtins();
    assert!(matches!(registry.execute(&mut Session::default(), "no.suchCommand", &json!({})), Err(CommandError::Unknown(_))));
}

#[test]
fn undo_and_redo_walk_the_history() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let empty = session.scene().to_doc();
    create(&registry, &mut session, json!({"name": "A"}));
    let with_a = session.scene().to_doc();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), empty);
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), with_a);
    assert!(registry.execute(&mut session, "edit.redo", &Value::Null).is_err());
}

#[test]
fn the_history_keeps_the_newest_steps_up_to_its_limit() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "Moved"}));
    let extra = 10;
    for x in 0..crate::MAX_UNDO_STEPS + extra {
        let params = json!({"id": id, "component": "transform", "value": {"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
        registry.execute(&mut session, "scene.component.set", &params).unwrap();
    }
    assert!(session.history_bytes() <= crate::UNDO_BUDGET_BYTES);
    let mut undone = 0;
    while registry.execute(&mut session, "edit.undo", &Value::Null).is_ok() {
        undone += 1;
    }
    assert_eq!(undone, crate::MAX_UNDO_STEPS, "the oldest steps were dropped");
    let x = session.scene().get::<bayleaf_scene::components::Transform>(bayleaf_core::StableId::parse_hex(&id).unwrap()).unwrap().position[0];
    assert!(x > 0.0, "undo stops at the oldest kept step, not at the start: x = {x}");
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
}

#[test]
fn a_new_change_clears_redo() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    create(&registry, &mut session, json!({}));
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.can_redo());
    create(&registry, &mut session, json!({}));
    assert!(!session.can_redo());
}

#[test]
fn merged_edits_undo_as_one_step() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({}));
    let before_drag = session.scene().to_doc();
    for x in 1..=5 {
        let params = json!({"id": id, "component": "transform", "value": {"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
        registry.execute_merging(&mut session, "scene.component.set", &params, Some("drag-1")).unwrap();
    }
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before_drag);
}

#[test]
fn read_only_commands_record_no_history() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({}));
    let steps = session.history().len();
    for cmd in ["app.version", "scene.objects", "scene.components"] {
        registry.execute(&mut session, cmd, &Value::Null).unwrap();
    }
    registry.execute(&mut session, "scene.object.inspect", &json!({"id": id})).unwrap();
    assert_eq!(session.history().len(), steps);
}

#[test]
fn create_with_components_is_one_undo_step_and_fails_atomically() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Ball", "components": {"mesh": {"model": "shapes/Sphere.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.5}, "tags": null}}),
    );
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    assert_eq!(session.scene().component(id, "mesh").unwrap()["model"], "shapes/Sphere.glb");
    assert!(session.scene().component(id, "tags").is_ok());
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().object_count(), 0);
    // An invalid component value refuses the whole creation.
    assert!(registry.execute(&mut session, "scene.object.create", &json!({"components": {"mesh": {"model": "teapot.png"}}})).is_err());
    assert_eq!(session.scene().object_count(), 0);
}

#[test]
fn setting_a_missing_component_with_add_adds_it_in_one_undo_step() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "Ball"}));
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let mesh = json!({"model": "shapes/Sphere.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.5});
    let set = |session: &mut Session, params: Value| registry.execute(session, "scene.component.set", &params);
    assert!(set(&mut session, json!({"id": id, "component": "mesh", "value": mesh})).is_err(), "without add, a missing component is an error");
    let steps = session.history().len();
    set(&mut session, json!({"id": id, "component": "mesh", "value": mesh, "add": true})).unwrap();
    assert_eq!(session.scene().component(object, "mesh").unwrap()["model"], "shapes/Sphere.glb", "added with the value");
    assert_eq!(session.history().len(), steps + 1, "one undo step");
    // With add, a component the object has is only set.
    let cube = json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.5});
    set(&mut session, json!({"id": id, "component": "mesh", "value": cube, "add": true})).unwrap();
    assert_eq!(session.scene().component(object, "mesh").unwrap()["model"], "shapes/Cube.glb");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().component(object, "mesh").is_err(), "the undo takes the added component away");
    // A value that does not fit adds nothing.
    assert!(set(&mut session, json!({"id": id, "component": "mesh", "value": {"model": "teapot.png"}, "add": true})).is_err());
    assert!(session.scene().component(object, "mesh").is_err());
}

#[test]
fn step_moves_reorder_and_nest_and_refuse_at_the_edges() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let a = create(&registry, &mut session, json!({"name": "A"}));
    let b = create(&registry, &mut session, json!({"name": "B"}));
    let roots = |s: &Session| s.scene().children(None).iter().map(|id| id.to_hex()).collect::<Vec<_>>();
    assert!(registry.execute(&mut session, "scene.object.moveUp", &json!({"id": a})).is_err(), "first object cannot move up");
    registry.execute(&mut session, "scene.object.moveUp", &json!({"id": b})).unwrap();
    assert_eq!(roots(&session), [b.clone(), a.clone()]);
    registry.execute(&mut session, "scene.object.indent", &json!({"id": a})).unwrap();
    assert_eq!(roots(&session), std::slice::from_ref(&b));
    registry.execute(&mut session, "scene.object.outdent", &json!({"id": a})).unwrap();
    assert_eq!(roots(&session), [b, a.clone()]);
    assert!(registry.execute(&mut session, "scene.object.outdent", &json!({"id": a})).is_err(), "a root cannot move out");
}

#[test]
fn render_refuses_bad_sizes_and_non_camera_objects_before_writing() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({}));
    let path = std::env::temp_dir().join(format!("bayleaf-render-refused-{}.png", std::process::id()));
    for params in [
        json!({"path": path, "width": 0}),
        json!({"path": path, "height": 100_000}),
        json!({"path": path, "camera": id}),
        json!({"path": path, "time": -1}),
        json!({"path": path, "time": 1e9}),
        json!({"path": path, "time": "noon"}),
    ] {
        assert!(registry.execute(&mut session, "scene.render", &params).is_err(), "accepted {params}");
    }
    assert!(!path.exists());
}

#[test]
fn saving_clears_dirty_and_reopening_restores_the_scene() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    assert!(registry.execute(&mut session, "scene.save", &Value::Null).is_err(), "save without a file must be refused");
    create(&registry, &mut session, json!({"name": "Saved"}));
    assert!(session.is_dirty());
    let dir = std::env::temp_dir().join(format!("bayleaf-engine-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.bscene");
    registry.execute(&mut session, "scene.saveAs", &json!({"path": path})).unwrap();
    assert!(!session.is_dirty());
    let saved = session.scene().to_doc();
    registry.execute(&mut session, "scene.new", &Value::Null).unwrap();
    registry.execute(&mut session, "scene.open", &json!({"path": path})).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(session.scene().to_doc(), saved);
    assert!(!session.can_undo());
}

/// A spinner module: turns its object `speed` degrees per second around Y.
fn spinner_wasm() -> Vec<u8> {
    wat::parse_str(
        r#"(module
            (import "bayleaf" "transform_get" (func $get (param i32)))
            (import "bayleaf" "transform_set" (func $set (param i32)))
            (import "bayleaf" "property" (func $prop (param i32 i32) (result f32)))
            (import "bayleaf" "log" (func $log (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "speed")
            (data (i32.const 120) "spinning")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_start") (call $log (i32.const 120) (i32.const 8)))
            (func (export "bayleaf_update") (param $dt f32)
              (call $get (i32.const 0))
              (f32.store (i32.const 16)
                (f32.add (f32.load (i32.const 16)) (f32.mul (call $prop (i32.const 100) (i32.const 5)) (local.get $dt))))
              (call $set (i32.const 0))))"#,
    )
    .unwrap()
}

/// A saved scene in a temp folder with one object running `module` (written as `spin.wasm`).
fn scripted_scene(name: &str, module: &[u8]) -> (CommandRegistry, Session, String, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-play-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("spin.wasm"), module).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "Spinner", "components": {"scripts": [{"module": "spin.wasm", "properties": {"speed": 90}}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("play.bscene")})).unwrap();
    (registry, session, id, dir)
}

fn rotation_y(session: &Session, id: &str) -> f64 {
    let id = bayleaf_core::StableId::parse_hex(id).unwrap();
    session.scene().component(id, "transform").unwrap()["rotation"][1].as_f64().unwrap()
}

#[test]
fn play_runs_scripts_and_stop_restores_the_edited_scene() {
    let (registry, mut session, id, dir) = scripted_scene("restore", &spinner_wasm());
    let edited = session.scene().to_doc();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!(session.is_playing());
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 10})).unwrap();
    assert!((rotation_y(&session, &id) - 90.0).abs() < 1e-3, "one second at 90°/s");
    assert!(session.console().iter().any(|l| l.text.contains("spinning")), "the script's log reached the console");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(!session.is_playing());
    assert_eq!(session.scene().to_doc(), edited);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn pause_stops_ticks_but_step_still_advances() {
    let (registry, mut session, id, dir) = scripted_scene("pause", &spinner_wasm());
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.pause", &Value::Null).unwrap();
    session.tick(1.0);
    assert_eq!(rotation_y(&session, &id), 0.0);
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    assert!(rotation_y(&session, &id) > 0.0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn files_and_history_are_locked_during_play_and_edits_are_not_recorded() {
    let (registry, mut session, id, dir) = scripted_scene("lock", &spinner_wasm());
    let steps = session.history().len();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    for cmd in ["scene.save", "scene.new", "edit.undo"] {
        assert!(matches!(registry.execute(&mut session, cmd, &Value::Null), Err(CommandError::Disabled { .. })), "{cmd} ran during play");
    }
    assert!(registry.execute(&mut session, "play.start", &Value::Null).is_err(), "play cannot start twice");
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "tags"})).unwrap();
    assert_eq!(session.history().len(), steps, "play-mode edits are not undo steps");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    assert!(session.scene().component(id, "tags").is_err(), "play-mode edits are thrown away");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_missing_or_broken_script_is_reported_and_play_still_runs() {
    let (registry, mut session, _, dir) = scripted_scene("broken", b"not wasm");
    let result = registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(result["running"], 0);
    assert!(session.console().iter().any(|l| l.level == crate::Level::Error && l.text.contains("spin.wasm")));
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert!(registry.execute(&mut session, "play.step", &json!({"steps": 0})).is_err());
    assert!(registry.execute(&mut session, "play.step", &json!({"seconds": -1})).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn confined_sessions_refuse_files_outside_the_roots() {
    let base = std::env::temp_dir().join(format!("bayleaf-engine-confine-{}", std::process::id()));
    let (inside, outside) = (base.join("inside"), base.join("outside"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    create(&registry, &mut session, json!({"name": "A"}));
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap()));

    let refused = registry.execute(&mut session, "scene.saveAs", &json!({"path": outside.join("x.bscene")})).unwrap_err();
    assert!(refused.to_string().contains("outside the allowed folders"), "{refused}");
    assert!(!outside.join("x.bscene").exists());
    assert!(registry.execute(&mut session, "scene.saveAs", &json!({"path": "../outside/y.bscene"})).is_err(), ".. cannot climb out");
    assert!(registry.execute(&mut session, "scene.render", &json!({"path": outside.join("x.png")})).is_err());

    // Relative paths land in the first write root.
    registry.execute(&mut session, "scene.saveAs", &json!({"path": "kept.bscene"})).unwrap();
    assert!(inside.join("kept.bscene").exists());
    registry.execute(&mut session, "scene.open", &json!({"path": "kept.bscene"})).unwrap();

    // A script module outside the roots keeps play mode from starting.
    let id = bayleaf_core::StableId::parse_hex(&create(&registry, &mut session, json!({}))).unwrap();
    registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": "../outside/evil.wasm"})).unwrap();
    assert!(registry.execute(&mut session, "play.start", &Value::Null).is_err());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn scripts_are_added_edited_and_removed_one_by_one() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({}));
    let first = registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": "scripts/spinner.wasm"})).unwrap();
    let second = registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": r"scripts\mover.wasm"})).unwrap();
    assert_eq!((first["index"].as_u64(), second["index"].as_u64()), (Some(0), Some(1)));
    registry.execute(&mut session, "scene.script.setProperty", &json!({"id": id, "index": 1, "name": "speed", "value": 7})).unwrap();
    let sid = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let scripts = session.scene().component(sid, "scripts").unwrap();
    assert_eq!(scripts[1]["module"], "scripts/mover.wasm", "paths are stored with forward slashes");
    assert_eq!(scripts[1]["properties"]["speed"], 7.0);
    registry.execute(&mut session, "scene.script.setProperty", &json!({"id": id, "index": 1, "name": "speed", "value": null})).unwrap();
    assert!(session.scene().component(sid, "scripts").unwrap()[1].get("properties").is_none(), "null returns to the default");
    assert!(registry.execute(&mut session, "scene.script.remove", &json!({"id": id, "index": 5})).is_err());
    registry.execute(&mut session, "scene.script.remove", &json!({"id": id, "index": 0})).unwrap();
    registry.execute(&mut session, "scene.script.remove", &json!({"id": id, "index": 0})).unwrap();
    assert!(session.scene().component(sid, "scripts").is_err(), "the last removal removes the list");
    // One undo step per change.
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().component(sid, "scripts").unwrap().as_array().map(Vec::len), Some(1));
}

#[test]
fn reset_puts_a_component_or_one_script_back_to_its_defaults_in_one_undo_step() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let mesh = json!({"model": "shapes/Sphere.glb", "color": [0.1, 0.2, 0.3, 1], "metallic": 1, "roughness": 0.1});
    let id = create(&registry, &mut session, json!({"components": {"mesh": mesh}}));
    let sid = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let mut fresh = bayleaf_scene::Scene::new();
    let other = fresh.create_object(None, "Fresh").unwrap();
    fresh.add_component(other, "mesh").unwrap();
    let changed = session.scene().to_doc();

    let result = registry.execute(&mut session, "scene.component.reset", &json!({"id": id, "component": "mesh"})).unwrap();
    assert_eq!(result["from"], "defaults");
    assert_eq!(session.scene().component(sid, "mesh").unwrap(), fresh.component(other, "mesh").unwrap(), "every field is the default");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), changed, "one undo step brings the values back");

    // One script's properties go back to their defaults; the others keep theirs.
    for module in ["a.wasm", "b.wasm"] {
        registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": module})).unwrap();
    }
    for index in [0, 1] {
        registry.execute(&mut session, "scene.script.setProperty", &json!({"id": id, "index": index, "name": "speed", "value": 7})).unwrap();
    }
    registry.execute(&mut session, "scene.component.reset", &json!({"id": id, "component": "scripts", "script": 1})).unwrap();
    let scripts = session.scene().component(sid, "scripts").unwrap();
    assert!(scripts[1].get("properties").is_none(), "the reset script is back to its declared defaults");
    assert_eq!(scripts[0]["properties"]["speed"], 7.0, "the other script keeps its own");
    assert_eq!(scripts.as_array().map(Vec::len), Some(2), "no script is removed");

    let before = session.scene().to_doc();
    for bad in [
        json!({"id": id, "component": "scripts", "script": 2}),
        json!({"id": id, "component": "mesh", "script": 0}),
        json!({"id": id, "component": "pointLight"}),
        json!({"id": id, "component": "prefab"}),
    ] {
        assert!(registry.execute(&mut session, "scene.component.reset", &bad).is_err(), "{bad} is refused");
    }
    assert_eq!(session.scene().to_doc(), before);
}

#[test]
fn get_reads_one_component_as_set_takes_it_and_says_why_it_cannot() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let light = json!({"color": [1, 0.5, 0.25], "intensity": 3, "range": 12});
    let id = create(&registry, &mut session, json!({"name": "Lamp", "components": {"pointLight": light}}));
    let got = registry.execute(&mut session, "scene.component.get", &json!({"id": id, "component": "pointLight"})).unwrap();
    let inspected = registry.execute(&mut session, "scene.object.inspect", &json!({"id": id})).unwrap();
    assert_eq!(got["value"], inspected["components"]["pointLight"], "the same fields inspect shows");
    // What it gives, set back, changes nothing.
    let before = session.scene().to_doc();
    registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "pointLight", "value": got["value"]})).unwrap();
    assert_eq!(session.scene().to_doc(), before);

    let said = |session: &mut Session, params: Value| registry.execute(session, "scene.component.get", &params).unwrap_err().to_string();
    assert!(said(&mut session, json!({"id": id, "component": "mesh"})).contains("has no \"mesh\" component"));
    assert!(said(&mut session, json!({"id": id, "component": "noSuchThing"})).contains("unknown component"));
    assert!(said(&mut session, json!({"id": "0".repeat(32), "component": "pointLight"})).contains("object"));
    assert!(registry.execute(&mut session, "scene.component.get", &json!({"id": id})).is_err(), "the component is named");
}

fn node(registry: &CommandRegistry, session: &mut Session, kind: &str) -> u64 {
    registry.execute(session, "graph.node.add", &json!({"kind": kind, "position": [0, 0]})).unwrap()["node"].as_u64().unwrap()
}

fn pins(from: u64, from_pin: &str, to: u64, to_pin: &str) -> Value {
    json!({"from": {"node": from, "pin": from_pin}, "to": {"node": to, "pin": to_pin}})
}

#[test]
fn graph_edits_share_the_undo_history_and_saving_clears_dirty() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    assert!(registry.execute(&mut session, "graph.node.add", &json!({"kind": "number"})).is_err(), "no graph open");
    registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
    create(&registry, &mut session, json!({"name": "Scene edit"}));
    let color = node(&registry, &mut session, "color");
    let output = session.graph().unwrap().graph.nodes[0].id;
    registry.execute(&mut session, "graph.link.add", &pins(color, "color", u64::from(output), "baseColor")).unwrap();
    assert!(session.graph().unwrap().dirty);
    assert_eq!(session.history(), ["scene.object.create", "graph.node.add", "graph.link.add"]);

    // A refused link names the clash and changes nothing.
    let refused = registry.execute(&mut session, "graph.link.add", &pins(color, "color", u64::from(output), "roughness")).unwrap_err();
    assert!(refused.to_string().contains("Number"), "{refused}");
    assert_eq!(session.history().len(), 3);

    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.graph().unwrap().graph.links.is_empty());
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
    assert_eq!(session.graph().unwrap().graph.links.len(), 1);

    let dir = std::env::temp_dir().join(format!("bayleaf-graph-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(registry.execute(&mut session, "graph.save", &Value::Null).is_err(), "a new graph needs a path");
    assert!(registry.execute(&mut session, "graph.save", &json!({"path": dir.join("red.bscript")})).is_err(), "materials end in .bmaterial");
    registry.execute(&mut session, "graph.save", &json!({"path": dir.join("red.bmaterial")})).unwrap();
    assert!(!session.graph().unwrap().dirty);
    let saved = session.graph().unwrap().graph.clone();

    // Opening a graph that is open brings it forward, with its undo steps.
    registry.execute(&mut session, "graph.open", &json!({"path": dir.join("red.bmaterial")})).unwrap();
    assert_eq!(session.graph().unwrap().graph, saved);
    assert_eq!(session.graphs().len(), 1, "not opened twice");
    assert_eq!(session.history().len(), 3);
    assert!(registry.execute(&mut session, "graph.get", &Value::Null).unwrap()["problems"].as_array().unwrap().is_empty());
    // Closing a graph takes its undo steps with it, and keeps the scene's.
    registry.execute(&mut session, "graph.close", &Value::Null).unwrap();
    assert_eq!(session.history(), ["scene.object.create"]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hostile_graph_params_change_nothing() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let start = session.graph().unwrap().graph.nodes[0].id;
    let hostile = [
        json!({"kind": "../../etc", "position": [0, 0]}),
        json!({"kind": "number", "position": [1e39, 0]}),
        json!({"node": 99999, "position": [0, 0]}),
        json!({"node": -1}),
        json!({"node": start, "name": "missing", "value": 1}),
        json!({"node": start, "pin": "then"}),
        json!({"from": {"node": start, "pin": "then"}, "to": {"node": start, "pin": "run"}}),
        json!({"from": {"node": start, "pin": "nope"}, "to": {"node": 7, "pin": "run"}}),
        json!({"domain": "unknown"}),
        json!({"path": "../../escape.bscript"}),
        json!({"path": "C:/Windows/win.ini", "position": [0, 0]}),
        json!({"path": "x".repeat(10_000), "position": [f64::MAX, f64::NAN], "choice": usize::MAX}),
        json!({"path": "", "object": "0".repeat(32)}),
        json!({"object": "0".repeat(32), "position": [0, 0], "choice": 0}),
        json!({"object": "not-hex"}),
    ];
    let ids: Vec<_> = registry
        .list(&session)
        .into_iter()
        .map(|c| c.id)
        .filter(|id| id.starts_with("graph.") && !matches!(*id, "graph.new" | "graph.close" | "graph.open" | "graph.save"))
        .collect();
    for id in &ids {
        for bad in &hostile {
            let before = session.graph().cloned();
            if registry.execute(&mut session, id, bad).is_err() {
                assert_eq!(session.graph().cloned(), before, "{id} changed the graph on failure with {bad}");
            }
        }
    }
}

#[test]
fn a_visual_script_from_the_graph_editor_runs_in_play_mode() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let update = session.graph().unwrap().graph.nodes.iter().find(|n| n.kind == "update").unwrap().id;
    let rotate = node(&registry, &mut session, "rotateBy");
    registry.execute(&mut session, "graph.node.set", &json!({"node": rotate, "name": "degrees", "value": [0, 45, 0]})).unwrap();
    registry.execute(&mut session, "graph.link.add", &pins(u64::from(update), "then", rotate, "run")).unwrap();

    let dir = std::env::temp_dir().join(format!("bayleaf-graph-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "graph.save", &json!({"path": dir.join("turn.bscript")})).unwrap();
    let id = create(&registry, &mut session, json!({"name": "Turner", "components": {"scripts": [{"module": "turn.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("turn.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 2})).unwrap();
    assert!((rotation_y(&session, &id) - 90.0).abs() < 1e-3, "45° per step");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn duplicate_copy_and_paste_make_new_objects_as_one_undo_step_each() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let crate_id = create(&registry, &mut session, json!({"name": "Crate"}));
    let other = create(&registry, &mut session, json!({"name": "Other"}));
    create(&registry, &mut session, json!({"name": "Lid", "parent": crate_id}));

    let copy = registry.execute(&mut session, "scene.object.duplicate", &json!({"id": crate_id})).unwrap()["id"].as_str().unwrap().to_owned();
    let names: Vec<_> = session.scene().children(None).iter().map(|id| session.scene().name(*id).unwrap().to_owned()).collect();
    assert_eq!(names, ["Crate", "Crate 2", "Other"], "the copy follows the original and gets the next free number");
    let copy_id = bayleaf_core::StableId::parse_hex(&copy).unwrap();
    assert_eq!(session.scene().children(Some(copy_id)).len(), 1, "children come along");
    registry.execute(&mut session, "scene.object.duplicate", &json!({"id": copy})).unwrap();
    assert!(session.scene().children(None).iter().any(|id| session.scene().name(*id) == Some("Crate 3")));

    let clipboard = registry.execute(&mut session, "scene.object.copy", &json!({"ids": [crate_id]})).unwrap();
    let text = serde_json::to_string(&clipboard).unwrap();
    let pasted =
        registry.execute(&mut session, "scene.object.paste", &json!({"objects": serde_json::from_str::<Value>(&text).unwrap(), "parent": other})).unwrap();
    assert_eq!(pasted["ids"].as_array().map(Vec::len), Some(1));
    let other_id = bayleaf_core::StableId::parse_hex(&other).unwrap();
    assert_eq!(session.scene().children(Some(other_id)).len(), 1, "pasted under the given parent");

    let before = session.history().len();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().children(Some(other_id)).is_empty());
    assert_eq!(session.history().len(), before - 1);
    assert!(registry.execute(&mut session, "scene.object.paste", &json!({"objects": {"format": "something else"}})).is_err());
}

#[test]
fn each_new_project_s_objects_get_their_own_ids_and_are_found_by_name() {
    let registry = CommandRegistry::with_builtins();
    let base = std::env::temp_dir().join(format!("bayleaf-fresh-ids-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let ids_of = |name: &str, sample: bool| {
        let mut session = Session::default();
        registry.execute(&mut session, "project.new", &json!({"path": base.join(name), "sample": sample})).unwrap();
        let ids: Vec<String> = session.scene().world_matrices().into_iter().map(|(id, _)| id.to_hex()).collect();
        (session, ids)
    };
    let (mut session, first) = ids_of("one", false);
    let (_, second) = ids_of("two", false);
    assert!(first.len() > 2 && !first.iter().any(|id| second.contains(id)), "two projects share no id: {first:?} {second:?}");
    let short: std::collections::HashSet<&str> = first.iter().map(|id| &id[..8]).collect();
    assert_eq!(short.len(), first.len(), "the Inspector's short IDs differ: {first:?}");
    let (_, sample_one) = ids_of("three", true);
    let (_, sample_two) = ids_of("four", true);
    assert!(!sample_one.iter().any(|id| sample_two.contains(id)), "nor do two samples");

    let cube = registry.execute(&mut session, "scene.object.find", &json!({"name": "Cube"})).unwrap();
    assert_eq!(session.scene().name(bayleaf_core::StableId::parse_hex(cube["id"].as_str().unwrap()).unwrap()), Some("Cube"));
    let child = create(&registry, &mut session, json!({"name": "Cube", "parent": cube["id"]}));
    let both = registry.execute(&mut session, "scene.object.find", &json!({"name": "Cube"})).unwrap();
    assert_eq!(both["ids"], json!([cube["id"], child]), "every one, in hierarchy order");
    let under = registry.execute(&mut session, "scene.object.find", &json!({"name": "Cube", "parent": cube["id"]})).unwrap();
    assert_eq!(under["id"], json!(child), "only under the parent given");
    assert!(registry.execute(&mut session, "scene.object.find", &json!({"name": "Nobody"})).unwrap_err().to_string().contains("Nobody"));
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_new_project_has_a_working_starting_scene_and_paths_start_at_its_folder() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-new-project-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("My Game");
    let made = registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    assert_eq!(made["name"], "My Game");
    for file in ["My_Game.bproject", "scenes/main.bscene", "materials/ground.bmaterial", "scripts/spin.bscript", "assets/README.md", ".gitignore", "README.md"]
    {
        assert!(dir.join(file).is_file(), "{file} is missing");
    }
    // The scene sits in scenes/, but its paths start at the project folder.
    assert_eq!(session.project_dir(), Some(dir.as_path()));
    assert_eq!(session.script_dir(), dir);
    assert!(
        registry.execute(&mut session, "graph.open", &json!({"path": dir.join("materials/ground.bmaterial")})).unwrap()["problems"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        registry.execute(&mut session, "graph.open", &json!({"path": dir.join("scripts/spin.bscript")})).unwrap()["problems"].as_array().unwrap().is_empty()
    );

    let cube = session.scene().children(None).iter().copied().find(|id| session.scene().name(*id) == Some("Cube")).unwrap().to_hex();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
    assert!((rotation_y(&session, &cube) - 45.0).abs() < 1e-3, "the starter script turns the cube");
    assert!(!session.console().iter().any(|l| l.level == crate::Level::Error), "{:?}", session.console());
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    assert!(registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap_err().to_string().contains("not empty"));
    // A new scene stays in the project: its paths still start at the project folder.
    registry.execute(&mut session, "scene.new", &Value::Null).unwrap();
    assert_eq!(session.project_dir(), Some(dir.as_path()));
    let rock = registry.execute(&mut session, "scene.object.create", &json!({"name": "Rock"})).unwrap()["id"].as_str().unwrap().to_owned();
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": rock, "path": "prefabs/rock.bprefab"})).unwrap();
    assert!(dir.join("prefabs/rock.bprefab").is_file(), "the prefab goes into the project");
    registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
    assert_eq!(registry.execute(&mut session, "project.info", &Value::Null).unwrap()["mainScene"], "scenes/main.bscene");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn documents_open_and_save_by_paths_from_the_project_folder_inside_the_roots() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-project-paths-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let (dir, outside) = (base.join("game"), base.join("outside"));
    std::fs::create_dir_all(&outside).unwrap();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // The automation's first write root is not the project, so a path from the project differs.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&base), std::slice::from_ref(&base)).unwrap()));
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);

    run(&mut session, "scene.saveAs", json!({"path": "scenes/other.bscene"})).unwrap();
    assert!(dir.join("scenes/other.bscene").is_file(), "saved into the project");
    run(&mut session, "scene.open", json!({"path": "scenes/main.bscene"})).unwrap();
    assert_eq!(session.scene_path(), Some(dir.join("scenes/main.bscene").as_path()));
    run(&mut session, "graph.open", json!({"path": "materials/ground.bmaterial"})).unwrap();
    run(&mut session, "graph.save", json!({"path": "materials/copy.bmaterial"})).unwrap();
    assert!(dir.join("materials/copy.bmaterial").is_file());
    run(&mut session, "timeline.new", json!({"cutscene": true})).unwrap();
    run(&mut session, "timeline.save", json!({"path": "cutscenes/intro.btimeline"})).unwrap();
    run(&mut session, "timeline.open", json!({"path": "cutscenes/intro.btimeline"})).unwrap();
    assert!(dir.join("cutscenes/intro.btimeline").is_file());

    // Still inside the roots: a relative path climbing out of them is refused.
    std::fs::write(base.parent().unwrap().join("escape.bscene"), "{}").ok();
    let refused = run(&mut session, "scene.open", json!({"path": "../../escape.bscene"})).unwrap_err();
    assert!(refused.to_string().contains("outside the allowed folders"), "{refused}");
    assert!(run(&mut session, "scene.saveAs", json!({"path": "../../escape.bscene"})).is_err());
    assert_eq!(session.scene_path(), Some(dir.join("scenes/main.bscene").as_path()), "the scene open stays");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn prefabs_are_placed_applied_to_every_copy_and_reverted() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-prefab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    let crate_id = create(
        &registry,
        &mut session,
        json!({"name": "Crate", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [0.5, 0.3, 0.1, 1], "metallic": 0, "roughness": 0.5}}}),
    );
    create(&registry, &mut session, json!({"name": "Lid", "parent": crate_id}));
    let made = registry.execute(&mut session, "scene.prefab.create", &json!({"id": crate_id, "path": "prefabs/crate.bprefab"})).unwrap();
    assert_eq!(made["source"], "prefabs/crate.bprefab");
    assert!(dir.join("prefabs/crate.bprefab").is_file());

    let second = registry.execute(&mut session, "scene.prefab.place", &json!({"path": "prefabs/crate.bprefab"})).unwrap()["id"].as_str().unwrap().to_owned();
    let second_id = bayleaf_core::StableId::parse_hex(&second).unwrap();
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": second, "component": "transform", "value": {"position": [5, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}),
        )
        .unwrap();
    assert_eq!(session.scene().children(Some(second_id)).len(), 1, "the copy has the lid");

    // Edit the first copy and apply: the second copy follows but stays where it is.
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": crate_id, "component": "mesh", "value": {"model": "shapes/Sphere.glb", "color": [0.5, 0.3, 0.1, 1], "metallic": 0, "roughness": 0.5}}),
        )
        .unwrap();
    create(&registry, &mut session, json!({"name": "Handle", "parent": crate_id}));
    let steps = session.history().len();
    assert_eq!(registry.execute(&mut session, "scene.prefab.apply", &json!({"id": crate_id})).unwrap()["updated"], 1);
    assert_eq!(session.history().len(), steps + 1, "one undo step");
    assert_eq!(session.scene().component(second_id, "mesh").unwrap()["model"], "shapes/Sphere.glb");
    assert_eq!(session.scene().children(Some(second_id)).len(), 2);
    assert_eq!(session.scene().component(second_id, "transform").unwrap()["position"][0], 5.0, "a copy keeps its own transform");
    assert!(session.scene().component(second_id, "prefab").is_ok(), "and its link");

    // Revert throws away the copy's own changes.
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": second, "component": "mesh", "value": {"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}}),
        )
        .unwrap();
    registry.execute(&mut session, "scene.prefab.revert", &json!({"id": second})).unwrap();
    assert_eq!(session.scene().component(second_id, "mesh").unwrap()["model"], "shapes/Sphere.glb");
    let plain = create(&registry, &mut session, json!({}));
    assert!(registry.execute(&mut session, "scene.prefab.apply", &json!({"id": plain})).is_err(), "not a placed prefab");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn scripts_spawn_prefabs_and_destroy_objects_in_play_mode_and_stop_undoes_it() {
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "mouse_down" (func $mouse (param i32) (result i32)))
            (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
            (import "bayleaf" "spawn" (func $spawn (param i32 i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "destroy" (func $destroy (param i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "ball.bprefab")
            (data (i32.const 120) "Junk")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (call $mouse (i32.const 0))
                (then
                  (drop (call $spawn (i32.const 100) (i32.const 12) (f32.const 0) (f32.const 5) (f32.const 0)))
                  (drop (call $destroy (call $find (i32.const 120) (i32.const 4))))))))"#,
    )
    .unwrap();
    let (registry, mut session, _, dir) = scripted_scene("spawn", &module);
    create(&registry, &mut session, json!({"name": "Junk"}));
    let ball = create(&registry, &mut session, json!({"name": "Ball"}));
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": ball, "path": "ball.bprefab"})).unwrap();
    registry.execute(&mut session, "scene.object.delete", &json!({"id": ball})).unwrap();
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    let edited = session.scene().to_doc();
    let named = |session: &Session, name: &str| session.scene().world_matrices().into_iter().filter(|(id, _)| session.scene().name(*id) == Some(name)).count();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(named(&session, "Ball"), 0, "nothing without the click");
    registry.execute(&mut session, "play.input", &json!({"keys": [], "pointer": [0.1, 0.2], "buttons": 1})).unwrap();
    assert!(registry.execute(&mut session, "play.input", &json!({"keys": [], "pad": {"buttons": ["Jump"]}})).is_err(), "unknown gamepad buttons are refused");
    registry
        .execute(
            &mut session,
            "play.input",
            &json!({"keys": [], "pointer": [0.1, 0.2], "buttons": 1, "pad": {"axes": [2, 0, 0, 0, 0, 0], "buttons": ["South"]}}),
        )
        .unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(named(&session, "Ball"), 1, "the click spawned a ball");
    assert_eq!(named(&session, "Junk"), 0, "and destroyed the junk");
    let spawned = session.scene().world_matrices().into_iter().find(|(id, _)| session.scene().name(*id) == Some("Ball")).unwrap().0;
    assert_eq!(session.scene().component(spawned, "transform").unwrap()["position"][1], 5.0);
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), edited, "stop restores the scene");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_wheel_turned_reaches_scripts_in_the_next_step_only() {
    // Adds what the wheel turned each step to the game value "wheel".
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "wheel" (func $wheel (result f32)))
            (import "bayleaf" "state_get" (func $get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "wheel")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (drop (call $get (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 5) (i32.const 200)))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 5)
                (f64.add (f64.load (i32.const 200)) (f64.promote_f32 (call $wheel)))))))"#,
    )
    .unwrap();
    let (registry, mut session, _, dir) = scripted_scene("wheel", &module);
    let turned = |session: &Session| session.game_state().and_then(|s| s.game.get("wheel").copied()).unwrap_or(0.0);
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(turned(&session), 0.0);
    registry.execute(&mut session, "play.input", &json!({"keys": [], "pointer": [0, 0], "wheel": 2})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(turned(&session), 2.0, "the step after the turn reads it");
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(turned(&session), 2.0, "the next step reads none: the turn is used up");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn scripts_read_the_gravity_physics_uses_and_none_without_physics() {
    // Keeps the Y of the gravity it reads in the game value "down".
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "gravity" (func $gravity (param i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "down")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (drop (call $gravity (i32.const 200)))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 4) (f64.promote_f32 (f32.load (i32.const 204)))))))"#,
    )
    .unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-gravity-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    std::fs::write(dir.join("down.wasm"), module).unwrap();
    create(&registry, &mut session, json!({"name": "Reader", "components": {"scripts": [{"module": "down.wasm"}]}}));
    let read = |registry: &CommandRegistry, session: &mut Session, enabled: bool| {
        let set = json!({"settings": {"physics": {"enabled": enabled, "gravity": [0, -3.7, 0]}}});
        registry.execute(session, "project.settings.set", &set).unwrap();
        registry.execute(session, "play.start", &Value::Null).unwrap();
        registry.execute(session, "play.step", &Value::Null).unwrap();
        let down = session.game_state().and_then(|s| s.game.get("down").copied()).unwrap_or(f64::NAN);
        registry.execute(session, "play.stop", &Value::Null).unwrap();
        down
    };
    let with_physics = read(&registry, &mut session, true);
    if cfg!(feature = "physics") {
        assert!((with_physics + 3.7).abs() < 1e-5, "the project's gravity: {with_physics}");
    } else {
        assert_eq!(with_physics, 0.0, "no physics in this build, no gravity");
    }
    assert_eq!(read(&registry, &mut session, false), 0.0, "physics turned off, no gravity");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_new_rust_script_builds_to_a_module_that_runs() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-rust-script-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("s.bscene")})).unwrap();
    let made = registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": "Turn Table"})).unwrap();
    assert!(dir.join("scripts/turn_table/src/lib.rs").is_file());
    assert!(registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": "turn table"})).is_err(), "the name is taken");

    // A shared build folder keeps later runs fast.
    let target = std::env::temp_dir().join("bayleaf-script-build-cache");
    match crate::code_scripts::build_script(&dir.join("scripts/turn_table"), &target) {
        Ok(built) => {
            assert_eq!(built.module, std::path::PathBuf::from(made["module"].as_str().unwrap()));
            let id = create(&registry, &mut session, json!({"name": "Table", "components": {"scripts": [{"module": "scripts/turn_table.wasm"}]}}));
            registry.execute(&mut session, "play.start", &Value::Null).unwrap();
            registry.execute(&mut session, "play.step", &json!({"seconds": 0.125})).unwrap();
            assert!((rotation_y(&session, &id) - 45.0).abs() < 1e-3, "the template turns one turn per second");
            registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
        }
        Err(error) if error.contains("rustup target add") || error.contains("needs Rust") => eprintln!("skipped: {error}"),
        Err(error) => panic!("{error}"),
    }
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    assert!(registry.execute(&mut session, "script.build", &json!({"path": "scripts/turn_table"})).unwrap_err().to_string().contains("agents may not"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn file_info_describes_project_files_and_stays_inside_the_roots() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-file-info-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let info = |session: &mut Session, path: &str| registry.execute(session, "asset.info", &json!({ "path": path })).unwrap();
    let row = |info: &Value, label: &str| info["rows"].as_array().unwrap().iter().find(|r| r[0] == label).map(|r| r[1].as_str().unwrap().to_owned());

    let scene = info(&mut session, "scenes/main.bscene");
    assert_eq!(scene["kind"], "Scene");
    assert_eq!(row(&scene, "Objects").as_deref(), Some("4"));
    let script = info(&mut session, "scripts/spin.bscript");
    assert_eq!(script["kind"], "Visual Script");
    assert!(script["problems"].as_array().unwrap().is_empty(), "{script}");
    assert!(row(&script, "Properties").unwrap().contains("speed"), "the declared property is listed");

    // A long text file is cut, and never inside a character.
    let long = "ż".repeat(crate::asset_info::TEXT_PREVIEW_BYTES);
    std::fs::write(dir.join("notes.txt"), &long).unwrap();
    let text = info(&mut session, "notes.txt")["text"].as_str().unwrap().to_owned();
    assert!(text.len() < long.len() && text.ends_with('…'));

    let broken = info(&mut session, "missing.png");
    assert!(!broken["problems"].as_array().unwrap().is_empty());

    let inside = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap()));
    assert!(registry.execute(&mut session, "asset.info", &json!({"path": dir.join("README.md")})).is_err(), "outside the read roots");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn copied_nodes_paste_with_new_ids_and_their_links_and_one_of_a_kind_nodes_stay_single() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
    let output = u64::from(session.graph().unwrap().graph.nodes[0].id);
    let color = node(&registry, &mut session, "color");
    let blend = node(&registry, &mut session, "blend");
    registry.execute(&mut session, "graph.node.set", &json!({"node": color, "name": "color", "value": [0.1, 0.2, 0.3]})).unwrap();
    registry.execute(&mut session, "graph.link.add", &pins(color, "color", blend, "a")).unwrap();
    registry.execute(&mut session, "graph.link.add", &pins(blend, "result", output, "baseColor")).unwrap();

    let text = registry.execute(&mut session, "graph.node.copy", &json!({"nodes": [color, blend, output]})).unwrap()["text"].as_str().unwrap().to_owned();
    let pasted = registry.execute(&mut session, "graph.node.paste", &json!({"text": text})).unwrap();
    assert_eq!(pasted["skipped"], json!(["Material Output"]), "the output node may appear once");
    let new: Vec<u32> = pasted["nodes"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
    let graph = &session.graph().unwrap().graph;
    assert_eq!(graph.nodes.len(), 5);
    assert!(new.iter().all(|id| ![color, blend, output].contains(&u64::from(*id))), "copies get new ids");
    assert!(graph.links.iter().any(|l| l.from.node == new[0] && l.to.node == new[1]), "the link between the copies is copied");
    assert_eq!(graph.links.iter().filter(|l| l.to.node == output as u32).count(), 1, "links to nodes left out are not");
    assert_eq!(graph.value(new[0], "color"), graph.value(color as u32, "color"), "values come along");

    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.graph().unwrap().graph.nodes.len(), 3, "a paste is one undo step");
    let duplicated = registry.execute(&mut session, "graph.node.duplicate", &json!({"nodes": [blend]})).unwrap();
    assert_eq!(duplicated["nodes"].as_array().unwrap().len(), 1);
    assert!(registry.execute(&mut session, "graph.node.duplicate", &json!({"nodes": [output]})).is_err(), "nothing to duplicate");

    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let refused = registry.execute(&mut session, "graph.node.paste", &json!({"text": text})).unwrap_err();
    assert!(refused.to_string().contains("material nodes"), "{refused}");
}

#[test]
fn a_render_without_a_path_comes_back_as_base64_png() {
    assert_eq!([b"M".as_slice(), b"Ma", b"Man"].map(crate::scene_cmds::base64), ["TQ==", "TWE=", "TWFu"]);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    create(&registry, &mut session, json!({}));
    assert!(registry.execute(&mut session, "scene.render", &json!({"width": 4096, "height": 8})).is_err(), "inline renders stay small");
    match registry.execute(&mut session, "scene.render", &json!({"width": 8, "height": 8})) {
        // The PNG signature, in base64.
        Ok(result) => assert!(result["png"].as_str().unwrap().starts_with("iVBORw0KGgo"), "{result}"),
        Err(e) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => eprintln!("no GPU, skipped: {e}"),
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn prefab_copies_keep_their_own_changes_nest_and_update_when_the_scene_opens() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-prefab-overrides-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let mesh = |color: [f32; 3]| json!({"model": "shapes/Sphere.glb", "color": [color[0], color[1], color[2], 1], "metallic": 0, "roughness": 0.5});
    let color = |session: &Session, id: bayleaf_core::StableId| session.scene().component(id, "mesh").unwrap()["color"][0].as_f64().unwrap();
    let bulb_of = |session: &Session, lamp: &str| session.scene().children(Some(bayleaf_core::StableId::parse_hex(lamp).unwrap()))[0];

    // A lamp prefab with a bulb, placed twice.
    let first = create(&registry, &mut session, json!({"name": "Lamp"}));
    create(&registry, &mut session, json!({"name": "Bulb", "parent": first, "components": {"mesh": mesh([0.9, 0.0, 0.0])}}));
    run(&mut session, "scene.prefab.create", json!({"id": first, "path": "lamp.bprefab"}));
    let second = run(&mut session, "scene.prefab.place", json!({"path": "lamp.bprefab"}))["id"].as_str().unwrap().to_owned();

    // The second copy's bulb is its own colour: an override.
    let bulb = bulb_of(&session, &second);
    run(&mut session, "scene.component.set", json!({"id": bulb, "component": "mesh", "value": mesh([0.1, 0.0, 0.9])}));
    assert_eq!(session.scene().component(bayleaf_core::StableId::parse_hex(&second).unwrap(), "prefab").unwrap()["overrides"], json!(["1/mesh"]));

    // The first copy gains a light and is applied: the second gets the light and keeps its colour.
    let first_bulb = bulb_of(&session, &first);
    run(&mut session, "scene.component.add", json!({"id": first_bulb, "component": "pointLight"}));
    run(&mut session, "scene.prefab.apply", json!({"id": first}));
    let bulb = bulb_of(&session, &second);
    assert!(session.scene().component(bulb, "pointLight").is_ok(), "the change from the file arrived");
    assert!((color(&session, bulb) - 0.1).abs() < 1e-6, "the copy's own colour stayed");

    // A room prefab holding a lamp copy; the lamp inside follows the lamp file.
    let room = create(&registry, &mut session, json!({"name": "Room"}));
    run(&mut session, "scene.prefab.place", json!({"path": "lamp.bprefab", "parent": room}));
    run(&mut session, "scene.prefab.create", json!({"id": room, "path": "room.bprefab"}));
    let placed_room = run(&mut session, "scene.prefab.place", json!({"path": "room.bprefab"}))["id"].as_str().unwrap().to_owned();
    assert!(registry.execute(&mut session, "scene.prefab.place", &json!({"path": "lamp.bprefab", "parent": first})).is_ok());
    let nested_self = session.scene().children(Some(bayleaf_core::StableId::parse_hex(&first).unwrap())).last().copied().unwrap();
    assert!(registry.execute(&mut session, "scene.prefab.apply", &json!({"id": first})).is_err(), "a prefab may not hold itself");
    run(&mut session, "scene.object.delete", json!({"id": nested_self}));

    // The lamp file changes outside this scene; opening the scene brings it in, overrides kept.
    run(&mut session, "scene.save", json!({}));
    let file = dir.join("lamp.bprefab");
    // Read as the engine reads it: objects parents first (the file lists them by id).
    let mut prefab = bayleaf_scene::doc::read_text(&std::fs::read_to_string(&file).unwrap()).unwrap().value;
    prefab["objects"][1]["components"]["mesh"]["color"][0] = json!(0.5);
    std::fs::write(&file, prefab.to_string()).unwrap();
    run(&mut session, "scene.open", json!({"path": dir.join("room.bscene")}));
    assert!(!session.is_dirty(), "updating copies on open does not mark the scene changed");
    assert!((color(&session, bulb_of(&session, &first)) - 0.5).abs() < 1e-6, "a plain copy follows the file");
    assert!((color(&session, bulb_of(&session, &second)) - 0.1).abs() < 1e-6, "a copy's own colour stays");
    let lamp_in_room = session.scene().children(Some(bayleaf_core::StableId::parse_hex(&placed_room).unwrap()))[0];
    let bulb_in_room = session.scene().children(Some(lamp_in_room))[0];
    assert!((color(&session, bulb_in_room) - 0.5).abs() < 1e-6, "the lamp inside the placed room follows the lamp file");

    // Revert drops the copy's own changes.
    run(&mut session, "scene.prefab.revert", json!({"id": second}));
    assert!((color(&session, bulb_of(&session, &second)) - 0.5).abs() < 1e-6);
    assert!(session.scene().component(bayleaf_core::StableId::parse_hex(&second).unwrap(), "prefab").unwrap().get("overrides").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn objects_in_prefab_copies_keep_their_ids_when_the_scene_opens_again() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-prefab-ids-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    // A room holding a lamp copy with a bulb, placed in the scene: copies nest.
    let lamp = create(&registry, &mut session, json!({"name": "Lamp"}));
    create(&registry, &mut session, json!({"name": "Bulb", "parent": lamp}));
    create(&registry, &mut session, json!({"name": "Shade", "parent": lamp}));
    run(&mut session, "scene.prefab.create", json!({"id": lamp, "path": "lamp.bprefab"}));
    let room = create(&registry, &mut session, json!({"name": "Room"}));
    run(&mut session, "scene.prefab.place", json!({"path": "lamp.bprefab", "parent": room}));
    run(&mut session, "scene.prefab.create", json!({"id": room, "path": "room.bprefab"}));
    run(&mut session, "scene.prefab.place", json!({"path": "room.bprefab"}));
    run(&mut session, "scene.save", json!({}));
    let ids = |session: &Session| session.scene().to_doc().objects.iter().map(|o| o.id).collect::<Vec<_>>();
    let saved = ids(&session);
    run(&mut session, "scene.open", json!({"path": dir.join("room.bscene")}));
    assert_eq!(ids(&session), saved, "every object keeps the id the file gave it");
    run(&mut session, "scene.open", json!({"path": dir.join("room.bscene")}));
    assert_eq!(ids(&session), saved, "and again");

    // The lamp file gains an object before the shade: the shade keeps its id by its path.
    let shade = |session: &Session| {
        session.scene().to_doc().objects.iter().filter(|o| o.components.get("name") == Some(&json!("Shade"))).map(|o| o.id).collect::<Vec<_>>()
    };
    let shades = shade(&session);
    let file = dir.join("lamp.bprefab");
    let mut prefab = bayleaf_scene::doc::read_text(&std::fs::read_to_string(&file).unwrap()).unwrap().value;
    let mut stand = prefab["objects"][1].clone();
    stand["id"] = json!("00000000000000000000000000000abc");
    stand["components"]["name"] = json!("Stand");
    prefab["objects"].as_array_mut().unwrap().insert(1, stand);
    std::fs::write(&file, prefab.to_string()).unwrap();
    run(&mut session, "scene.open", json!({"path": dir.join("room.bscene")}));
    assert_eq!(shade(&session), shades, "an object moved along in its prefab keeps its id");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn reset_on_a_prefab_copy_returns_to_the_prefab_and_drops_the_override() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-prefab-reset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let mesh = |red: f32| json!({"model": "shapes/Sphere.glb", "color": [red, 0, 0, 1], "metallic": 0, "roughness": 0.5});
    let lamp = create(&registry, &mut session, json!({"name": "Lamp"}));
    create(&registry, &mut session, json!({"name": "Bulb", "parent": lamp, "components": {"mesh": mesh(0.9)}}));
    run(&mut session, "scene.prefab.create", json!({"id": lamp, "path": "lamp.bprefab"}));
    let copy = run(&mut session, "scene.prefab.place", json!({"path": "lamp.bprefab"}))["id"].as_str().unwrap().to_owned();
    let copy_id = bayleaf_core::StableId::parse_hex(&copy).unwrap();
    let bulb = session.scene().children(Some(copy_id))[0];
    let overrides = |session: &Session| session.scene().component(copy_id, "prefab").unwrap().get("overrides").cloned().unwrap_or(json!([]));

    // The copy's bulb gets its own colour and a light the prefab does not have.
    run(&mut session, "scene.component.set", json!({"id": bulb, "component": "mesh", "value": mesh(0.1)}));
    run(&mut session, "scene.component.add", json!({"id": bulb, "component": "pointLight"}));
    assert_eq!(overrides(&session), json!(["1/mesh", "1/pointLight"]));

    assert_eq!(crate::prefab_cmds::reset_source(&session, bulb, "mesh", None).as_deref(), Some("lamp.bprefab"));
    let result = run(&mut session, "scene.component.reset", json!({"id": bulb, "component": "mesh"}));
    assert_eq!((result["from"].as_str(), result["source"].as_str()), (Some("prefab"), Some("lamp.bprefab")), "it says it used the prefab");
    assert!((session.scene().component(bulb, "mesh").unwrap()["color"][0].as_f64().unwrap() - 0.9).abs() < 1e-6, "the prefab's colour, not the default");
    assert_eq!(overrides(&session), json!(["1/pointLight"]), "the copy follows the file's colour again");

    // What the prefab does not have, and the copy's own transform, go to the defaults.
    assert_eq!(crate::prefab_cmds::reset_source(&session, bulb, "pointLight", None), None);
    assert_eq!(run(&mut session, "scene.component.reset", json!({"id": bulb, "component": "pointLight"}))["from"], "defaults");
    run(
        &mut session,
        "scene.component.set",
        json!({"id": copy, "component": "transform", "value": {"position": [5, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}),
    );
    assert_eq!(crate::prefab_cmds::reset_source(&session, copy_id, "transform", None), None);
    assert_eq!(run(&mut session, "scene.component.reset", json!({"id": copy, "component": "transform"}))["from"], "defaults");
    assert_eq!(session.scene().component(copy_id, "transform").unwrap()["position"][0], 0.0);
    std::fs::remove_dir_all(&dir).ok();
}

/// A box with a script falls onto a floor in play mode: physics moves it, the script hears of the
/// landing, and stopping play puts the box back.
#[cfg(feature = "physics")]
#[test]
fn physics_drops_a_box_on_the_floor_and_its_script_hears_the_collision() {
    use bayleaf_graph::{Graph, Link, PinRef};
    use bayleaf_script::visual::CATALOG;
    let dir = std::env::temp_dir().join(format!("bayleaf-physics-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut graph = Graph::empty(&CATALOG);
    let landed = graph.add_node(&CATALOG, "message", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, landed, "message", json!("collision")).unwrap();
    let log = graph.add_node(&CATALOG, "log", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, log, "message", json!("landed")).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(landed, "then"), to: PinRef::new(log, "run") }).unwrap();
    std::fs::write(dir.join("land.bscript"), graph.to_json()).unwrap();

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("drop.bscene")})).unwrap();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]}}}),
    );
    let body = json!({"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Box", "components": {"rigidBody": body, "collider": collider, "transform": {"position": [0, 3, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": "land.bscript"})).unwrap();
    let box_id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let height = |s: &Session| s.scene().get::<bayleaf_scene::components::Transform>(box_id).unwrap().position[1];

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 60})).unwrap();
    assert!((height(&session) - 0.5).abs() < 0.05, "the box rests on the floor: {}", height(&session));
    let status = registry.execute(&mut session, "play.status", &Value::Null).unwrap();
    assert!(status["console"].to_string().contains("landed"), "the script heard the collision: {status}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(height(&session), 3.0, "stopping play puts it back");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn project_settings_are_kept_in_the_project_file_and_checked() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let outside = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(outside["project"], false);
    assert_eq!(outside["settings"]["physics"]["enabled"], true, "defaults outside a project");
    assert_eq!(outside["settings"]["editor"]["hideExtensions"], true, "file extensions are hidden unless the project says otherwise");
    assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": {"physics": {"enabled": false, "gravity": [0, 0, 0]}}})).is_err());

    let dir = std::env::temp_dir().join(format!("bayleaf-settings-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let set = json!({"settings": {"physics": {"enabled": false, "gravity": [0, -3.7, 0]}, "editor": {"hideExtensions": false}}});
    registry.execute(&mut session, "project.settings.set", &set).unwrap();
    let bad = json!({"settings": {"physics": {"enabled": true, "gravity": [0, -1e9, 0]}}});
    assert!(registry.execute(&mut session, "project.settings.set", &bad).is_err(), "gravity has a limit");
    for graphics in [
        json!({"shadowResolution": 3000}),
        json!({"shadowCascades": 0}),
        json!({"shadowLights": 9}),
        json!({"shadowDistance": -1}),
        json!({"multisampling": 3}),
    ] {
        assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": {"graphics": graphics}})).is_err(), "{graphics} is refused");
    }
    for fuel in [bayleaf_script::MIN_FUEL_PER_CALL - 1, bayleaf_script::MAX_FUEL_PER_CALL + 1] {
        let game = json!({"settings": {"game": {"scriptFuel": fuel}}});
        assert!(registry.execute(&mut session, "project.settings.set", &game).is_err(), "a script limit of {fuel} is refused");
    }
    let game = json!({"settings": {"game": {"scriptFuel": 50_000_000}}});
    registry.execute(&mut session, "project.settings.set", &game).unwrap();
    assert_eq!(crate::project_cmds::settings_of(&session).game.script_fuel, 50_000_000, "a script limit within the range is kept");
    let graphics = json!({"settings": {"physics": {"enabled": false, "gravity": [0, -3.7, 0]}, "editor": {"hideExtensions": false}, "graphics": {"shadowResolution": 4096, "shadowLights": 3}}});
    registry.execute(&mut session, "project.settings.set", &graphics).unwrap();

    // A fresh session that opens the project reads them back from the file.
    let mut other = Session::default();
    registry.execute(&mut other, "project.open", &json!({"path": dir})).unwrap();
    let read = registry.execute(&mut other, "project.settings", &Value::Null).unwrap();
    assert_eq!(read["settings"]["physics"]["enabled"], false);
    assert!((read["settings"]["physics"]["gravity"][1].as_f64().unwrap() + 3.7).abs() < 1e-5);
    assert_eq!(read["settings"]["editor"]["hideExtensions"], false);
    let shadows = crate::project_cmds::settings_of(&other).graphics.shadows();
    assert_eq!((shadows.resolution, shadows.lights), (4096, 3), "the views draw shadows as the project says");

    // Before version 13 multisampling was on or off: on meant 4 samples a pixel, off one.
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    written["version"] = json!(12);
    for (switch, samples) in [(true, bayleaf_render::DEFAULT_SAMPLES), (false, 1)] {
        written["settings"]["graphics"]["multisampling"] = json!(switch);
        std::fs::write(&file, written.to_string()).unwrap();
        let mut old = Session::default();
        registry.execute(&mut old, "project.open", &json!({"path": dir})).unwrap();
        assert_eq!(crate::project_cmds::settings_of(&old).graphics.samples(), samples, "multisampling {switch} in an older file");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Turned off in the project settings, physics leaves bodies where they are; turned on with
/// gravity pointing up, it lifts them.
#[cfg(feature = "physics")]
#[test]
fn play_mode_follows_the_physics_settings() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-settings-play-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let body = json!({"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Box", "components": {"rigidBody": body, "collider": collider, "transform": {"position": [0, 20, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    let box_id = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let height_after = |session: &mut Session, physics: serde_json::Value| {
        registry.execute(session, "project.settings.set", &json!({"settings": {"physics": physics}})).unwrap();
        registry.execute(session, "play.start", &Value::Null).unwrap();
        registry.execute(session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
        let y = session.scene().get::<bayleaf_scene::components::Transform>(box_id).unwrap().position[1];
        registry.execute(session, "play.stop", &Value::Null).unwrap();
        y
    };
    assert_eq!(height_after(&mut session, json!({"enabled": false, "gravity": [0, -9.81, 0]})), 20.0, "physics off: it stays");
    assert!(height_after(&mut session, json!({"enabled": true, "gravity": [0, 9.81, 0]})) > 20.5, "gravity up: it rises");
    std::fs::remove_dir_all(&dir).ok();
}

/// A 2D project has 2D physics without the 3D module: bodies fall onto the ground in play, rays
/// find 2D colliders at any depth, and the nodes both modules share stay in the menu.
#[cfg(feature = "physics2d")]
#[test]
fn a_2d_project_plays_2d_physics_without_the_3d_module() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-physics2d-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    assert!(crate::modules::is_on(&session, "physics2d") && !crate::modules::is_on(&session, "physics"));
    assert!(crate::modules::node_off(&session, "addImpulse").is_none(), "a node both modules add stays while one is on");
    assert!(crate::modules::node_off(&session, "walk").is_none(), "walking stays: a Character 2D walks too");
    assert!(crate::modules::component_off(&session, "characterBody").is_some(), "but the 3D Character leaves");

    let crate_box = create(&registry, &mut session, json!({"name": "Crate"}));
    let add = |session: &mut Session, component: &str| registry.execute(session, "scene.component.add", &json!({"id": crate_box, "component": component}));
    assert!(add(&mut session, "rigidBody").is_err(), "3D bodies wait for the 3D module");
    add(&mut session, "rigidBody2d").unwrap();
    add(&mut session, "collider2d").unwrap();
    let id = bayleaf_core::StableId::parse_hex(&crate_box).unwrap();
    session.scene.set(id, bayleaf_scene::components::Transform { position: [3.0, 5.0, 4.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();

    // The starting scene's ground is 1 tall, with its top at y = -2.5.
    let ray = registry.execute(&mut session, "physics.raycast", &json!({"origin": [-3, 0, 9], "direction": [0, -1, 0]})).unwrap();
    assert_eq!(ray["name"], "Ground", "{ray}");
    assert!((ray["distance"].as_f64().unwrap() - 2.5).abs() < 1e-3, "{ray}");
    let cast = |session: &mut Session, params: Value| registry.execute(session, "physics.castShape", &params);
    let boxed = cast(&mut session, json!({"shape": "box", "size": [1, 1, 1], "origin": [-3, 0, 9], "direction": [0, -1, 0]})).unwrap();
    assert_eq!(boxed["name"], "Ground", "{boxed}");
    let short = ray["distance"].as_f64().unwrap() - boxed["distance"].as_f64().unwrap();
    assert!((short - 0.5).abs() < 1e-3, "a box stops when its bottom, half its height below the ray, touches: {boxed}");
    for bad in [json!({"shape": "cone", "radius": 1}), json!({"shape": "ball"}), json!({"shape": "ball", "radius": 1, "size": [1, 1, 1]})] {
        let mut params = bad.clone();
        params["origin"] = json!([0, 0, 0]);
        params["direction"] = json!([0, -1, 0]);
        assert!(matches!(cast(&mut session, params), Err(CommandError::BadParams(_))), "{bad} is refused");
    }
    // Every hit at once, nearest first, and what an area holds.
    let all = registry.execute(&mut session, "physics.raycast", &json!({"origin": [3, 10, 0], "direction": [0, -1, 0], "all": true})).unwrap();
    let names: Vec<&str> = all["hits"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert_eq!(names, ["Crate", "Ground"], "{all}");
    let swept = cast(&mut session, json!({"shape": "ball", "radius": 0.2, "origin": [3, 10, 0], "direction": [0, -1, 0], "all": true})).unwrap();
    assert_eq!(swept["hits"].as_array().map(Vec::len), Some(2), "{swept}");
    let overlap = |session: &mut Session, params: Value| registry.execute(session, "physics.overlap", &params);
    let held = overlap(&mut session, json!({"shape": "ball", "radius": 1, "origin": [3, 5, -20]})).unwrap();
    assert_eq!(held["objects"], json!([{"object": crate_box, "name": "Crate"}]), "{held}");
    let empty = overlap(&mut session, json!({"shape": "box", "size": [1, 1, 1], "origin": [30, 5, 0]})).unwrap();
    assert_eq!(empty["objects"], json!([]));
    for bad in [
        json!({"shape": "box", "origin": [0, 0, 0]}),
        json!({"shape": "ball", "radius": 1, "origin": [0, f64::MAX, 0], "rotation": [0, 0, 0], "direction": [1, 0, 0]}),
    ] {
        assert!(matches!(overlap(&mut session, bad.clone()), Err(CommandError::BadParams(_))), "{bad} is refused");
    }

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 60})).unwrap();
    let place = session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position;
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!((place[1] + 2.0).abs() < 0.05 && place[2] == 4.0, "the crate rests on the ground at its own depth: {place:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Layers: objects go on a layer by name or number, layers the project keeps apart pass through
/// each other in play, and an agent's rays look only on the layers they are given.
#[cfg(feature = "physics2d")]
#[test]
fn objects_on_layers_kept_apart_pass_through_and_rays_look_on_their_layers() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-layers-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    let mut settings = registry.execute(&mut session, "project.settings", &Value::Null).unwrap()["settings"].clone();
    for bad in
        [json!({"names": {"1": "Heroes"}}), json!({"names": {"3": "Ghosts", "4": "ghosts"}}), json!({"names": {"3": " Ghosts"}}), json!({"apart": [[0, 32]]})]
    {
        settings["layers"] = bad.clone();
        assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).is_err(), "{bad} is refused");
    }
    settings["layers"] = json!({"names": {"3": "Ghosts"}, "apart": [[0, 3]]});
    registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).unwrap();

    let ghost = create(&registry, &mut session, json!({"name": "Ghost"}));
    for component in ["rigidBody2d", "collider2d"] {
        registry.execute(&mut session, "scene.component.add", &json!({"id": ghost, "component": component})).unwrap();
    }
    let id = bayleaf_core::StableId::parse_hex(&ghost).unwrap();
    session.scene.set(id, bayleaf_scene::components::Transform { position: [3.0, 5.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let set_layer = |session: &mut Session, layer: Value| registry.execute(session, "scene.object.setLayer", &json!({"ids": [ghost], "layer": layer}));
    for bad in [json!("Nowhere"), json!(32), json!(-1)] {
        let before = session.scene().to_doc();
        assert!(matches!(set_layer(&mut session, bad.clone()), Err(CommandError::BadParams(_))), "{bad} is refused");
        assert_eq!(session.scene().to_doc(), before);
    }
    assert_eq!(set_layer(&mut session, json!("ghosts")).unwrap()["layer"], 3, "names are found whatever their letter case");
    assert_eq!(bayleaf_scene::components::Layer::of(session.scene(), id), 3);

    // From above, the ray meets the ghost first unless it looks only on Default.
    let ray = |session: &mut Session, layers: Option<Value>| {
        let mut params = json!({"origin": [3, 10, 0], "direction": [0, -1, 0]});
        if let Some(layers) = layers {
            params["layers"] = layers;
        }
        registry.execute(session, "physics.raycast", &params)
    };
    assert_eq!(ray(&mut session, None).unwrap()["name"], "Ghost");
    assert_eq!(ray(&mut session, Some(json!(["Default"]))).unwrap()["name"], "Ground");
    assert_eq!(ray(&mut session, Some(json!([3]))).unwrap()["name"], "Ghost");
    assert!(matches!(ray(&mut session, Some(json!(["Nowhere"]))), Err(CommandError::BadParams(_))));
    let held = registry.execute(&mut session, "physics.overlap", &json!({"shape": "ball", "radius": 1, "origin": [3, 5, 0], "layers": ["Default"]})).unwrap();
    assert_eq!(held["objects"], json!([]), "the area looks past the ghost: {held}");

    // In play the ghost falls through the ground, which is on Default.
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 60})).unwrap();
    let place = session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position;
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(place[1] < -4.0, "the ghost passes through the ground: {place:?}");

    // Back on Default it needs no layer component.
    set_layer(&mut session, json!(0)).unwrap();
    assert!(session.scene().component(id, "layer").is_err());
    std::fs::remove_dir_all(&dir).ok();
}

/// A character with a visual script walks across the floor in play mode, and an agent's
/// physics.raycast finds the floor and the character.
#[cfg(feature = "physics")]
#[test]
fn a_scripted_character_walks_and_rays_find_it() {
    use bayleaf_graph::{Graph, Link, PinRef};
    use bayleaf_script::visual::CATALOG;
    let dir = std::env::temp_dir().join(format!("bayleaf-character-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut graph = Graph::empty(&CATALOG);
    let update = graph.add_node(&CATALOG, "update", [0.0, 0.0]).unwrap();
    let walk = graph.add_node(&CATALOG, "walk", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, walk, "velocity", json!([2.0, 0.0, 0.0])).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(update, "then"), to: PinRef::new(walk, "run") }).unwrap();
    std::fs::write(dir.join("walk.bscript"), graph.to_json()).unwrap();

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("walk.bscene")})).unwrap();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [40, 1, 40]}}}),
    );
    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody": character, "transform": {"position": [0, 1, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    registry.execute(&mut session, "scene.script.add", &json!({"id": id, "module": "walk.bscript"})).unwrap();

    let down = registry.execute(&mut session, "physics.raycast", &json!({"origin": [5, 10, 0], "direction": [0, -1, 0]})).unwrap();
    assert_eq!(down["name"], "Floor", "outside play mode the ray uses the scene as it is: {down}");
    assert!((down["distance"].as_f64().unwrap() - 10.0).abs() < 1e-3);

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 40})).unwrap();
    let hero = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let p = session.scene().get::<bayleaf_scene::components::Transform>(hero).unwrap().position;
    assert!(p[0] > 2.5 && p[0] < 4.5, "2 m/s for about 2 s: x = {}", p[0]);
    assert!((p[1] - 0.9).abs() < 0.15, "on its feet on the floor: y = {}", p[1]);
    let at_hero = registry.execute(&mut session, "physics.raycast", &json!({"origin": [p[0], 10.0, p[2]], "direction": [0, -1, 0]})).unwrap();
    assert_eq!(at_hero["name"], "Hero", "in play mode the ray meets the character where it walked to");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn a_script_throws_a_character_and_reads_what_it_carries() {
    // On its first update the script throws its character up and pushes it twice along X; every
    // update it keeps what the character carries in the game values "x" and "y".
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "character_velocity" (func $carried (param i32 i32) (result i32)))
            (import "bayleaf" "character_set_velocity" (func $throw (param i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "character_push" (func $push (param i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "xy")
            (global $thrown (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (i32.eqz (global.get $thrown))
                (then
                  (global.set $thrown (i32.const 1))
                  (drop (call $throw (call $self) (f32.const 0) (f32.const 6) (f32.const 0)))
                  (drop (call $push (call $self) (f32.const 1) (f32.const 0) (f32.const 0)))
                  (drop (call $push (call $self) (f32.const 1) (f32.const 0) (f32.const 0)))))
              (drop (call $carried (call $self) (i32.const 200)))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 1) (f64.promote_f32 (f32.load (i32.const 200)))))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 101) (i32.const 1) (f64.promote_f32 (f32.load (i32.const 204)))))))"#,
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-throw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("throw.wasm"), module).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("throw.bscene")})).unwrap();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [40, 1, 40]}}}),
    );
    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody": character, "transform": {"position": [0, 0.95, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}, "scripts": [{"module": "throw.wasm"}]}}),
    );
    let hero = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let height = |session: &Session| session.scene().get::<bayleaf_scene::components::Transform>(hero).unwrap().position[1];
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let standing = height(&session);
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 6})).unwrap();
    let carried = |session: &Session, name: &str| session.game_state().and_then(|s| s.game.get(name).copied()).unwrap_or(f64::NAN);
    assert!(height(&session) > standing + 0.5, "thrown up without a jump: {} from {standing}", height(&session));
    let (x, y) = (carried(&session, "x"), carried(&session, "y"));
    assert!((x - 2.0).abs() < 1e-4, "two pushes add up: x = {x}");
    assert!(y > 0.0 && y < 6.0, "gravity takes from the throw as it rises: y = {y}");
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 40})).unwrap();
    assert!(carried(&session, "y").abs() < 1e-4, "landed, it carries no fall: {}", carried(&session, "y"));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// A Mesh Collider takes its shape from a model file: rays reach into the model's dent, outside play
/// and while playing, and a collider whose model is missing is a box that the console names.
#[cfg(feature = "physics")]
#[test]
fn a_mesh_collider_takes_its_shape_from_a_model_file() {
    let dir = std::env::temp_dir().join(format!("bayleaf-model-collider-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    // A unit cube with the top face's middle pulled down to the cube's middle: a dent from above.
    let obj = "v -0.5 -0.5 -0.5
v 0.5 -0.5 -0.5
v 0.5 -0.5 0.5
v -0.5 -0.5 0.5
v -0.5 0.5 -0.5
v 0.5 0.5 -0.5
v 0.5 0.5 0.5
v -0.5 0.5 0.5
v 0 0 0
        f 1 2 3
f 1 3 4
f 1 5 6
f 1 6 2
f 2 6 7
f 2 7 3
f 3 7 8
f 3 8 4
f 4 8 5
f 4 5 1
f 5 9 6
f 6 9 7
f 7 9 8
f 8 9 5
";
    std::fs::write(dir.join("dent.obj"), obj).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("dent.bscene")})).unwrap();
    let collider = |shape: &str, model: &str| json!({"shape": shape, "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false, "model": model});
    let rock = create(&registry, &mut session, json!({"name": "Rock", "components": {"collider": collider("mesh", "dent.obj")}}));
    let down = |session: &mut Session| registry.execute(session, "physics.raycast", &json!({"origin": [0, 5, 0], "direction": [0, -1, 0]})).unwrap();
    let dent = down(&mut session);
    assert_eq!(dent["name"], "Rock");
    assert!((dent["distance"].as_f64().unwrap() - 5.0).abs() < 1e-3, "the ray reaches the dent's bottom at the middle: {dent}");

    registry.execute(&mut session, "scene.component.set", &json!({"id": rock, "component": "collider", "value": collider("convex", "dent.obj")})).unwrap();
    let over = down(&mut session);
    assert!((over["distance"].as_f64().unwrap() - 4.5).abs() < 1e-3, "the convex shape covers the dent: {over}");

    registry.execute(&mut session, "scene.component.set", &json!({"id": rock, "component": "collider", "value": collider("mesh", "gone.obj")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!(session.console().iter().any(|l| l.text.contains("gone.obj")), "the console names the missing model: {:?}", session.console());
    let boxed = down(&mut session);
    assert!((boxed["distance"].as_f64().unwrap() - 4.5).abs() < 1e-3, "without its model the collider is a box of its size: {boxed}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Player Control: W walks the hero the way the camera looks, Space jumps, and the camera follows.
#[cfg(all(feature = "physics", feature = "gameplay"))]
#[test]
fn player_control_walks_where_the_camera_looks_and_the_camera_follows() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-player-control-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // The starter scene has a camera looking down -Z from +Z, and ground with no collider; add a floor.
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [200, 1, 200]}}}),
    );
    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let control = json!({"speed": 4, "jumpSpeed": 6, "turnToMove": true, "camera": "follow", "cameraDistance": 6, "cameraHeight": 3});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody": character, "playerControl": control, "transform": {"position": [0, 1, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    let hero = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let position = |s: &Session| s.scene().get::<bayleaf_scene::components::Transform>(hero).unwrap().position;

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 10})).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["W"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
    let walked = position(&session);
    assert!(walked[2] < -3.0 && walked[0].abs() < 0.5, "W walks toward -Z, where the camera looks: {walked:?}");

    let camera = session
        .scene()
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .find(|id| session.scene().get::<bayleaf_scene::components::Camera>(*id).is_some())
        .unwrap();
    let eye = session.scene().get::<bayleaf_scene::components::Transform>(camera).unwrap().position;
    let flat = ((eye[0] - walked[0]).powi(2) + (eye[2] - walked[2]).powi(2)).sqrt();
    assert!((flat - 6.0).abs() < 0.3, "the camera trails 6 m behind: {flat}");

    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 3})).unwrap();
    assert!(position(&session)[1] > walked[1] + 0.3, "Space jumps");
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 30})).unwrap();

    // D walks to the right, and the camera keeps its heading instead of swinging round the hero.
    let eye_at = |s: &Session| s.scene().get::<bayleaf_scene::components::Transform>(camera).unwrap().position;
    let behind = |s: &Session| {
        let (eye, at) = (eye_at(s), position(s));
        let (x, z) = (eye[0] - at[0], eye[2] - at[2]);
        let length = x.hypot(z);
        [x / length, z / length]
    };
    let before = (position(&session), behind(&session));
    registry.execute(&mut session, "play.input", &json!({"keys": ["D"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 30})).unwrap();
    let (after, back) = (position(&session), behind(&session));
    assert!(after[0] > before.0[0] + 4.0 && (after[2] - before.0[2]).abs() < 0.5, "D walks along +X: {after:?} from {:?}", before.0);
    assert!(back[0] * before.1[0] + back[1] * before.1[1] > 0.999, "the camera is still behind the same way: {back:?} {:?}", before.1);

    // Moving the pointer to the right over the game view turns the camera round the hero.
    registry.execute(&mut session, "play.input", &json!({"keys": [], "pointer": [0, 0]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 1})).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": [], "pointer": [0.5, 0]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 1})).unwrap();
    let turned = behind(&session);
    assert!(turned[0] * back[0] + turned[1] * back[1] < 0.95, "the heading turned: {turned:?} from {back:?}");
    assert!(turned[0] < back[0] - 0.1, "to the right, so the camera swings toward -X behind the hero: {turned:?} from {back:?}");
    // And W walks the new way the camera looks.
    let from = position(&session);
    registry.execute(&mut session, "play.input", &json!({"keys": ["W"], "pointer": [0.5, 0]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
    let to = position(&session);
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let walked_way = [dx / dx.hypot(dz), dz / dx.hypot(dz)];
    assert!(walked_way[0] * -turned[0] + walked_way[1] * -turned[1] > 0.95, "away from the camera: {walked_way:?}, camera behind {turned:?}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    // Player Control on an object with no Character says so when play starts.
    create(
        &registry,
        &mut session,
        json!({"name": "Ghost", "components": {"playerControl": {"speed": 4, "jumpSpeed": 6, "turnToMove": true, "camera": "none", "cameraDistance": 6, "cameraHeight": 3}}}),
    );
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let said: Vec<&str> = session.console().iter().map(|l| l.text.as_str()).filter(|t| t.contains("Player Control")).collect();
    assert!(said.len() == 1 && said[0].contains("Ghost") && said[0].contains("no Character"), "{said:?}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Player Control in a 2D project: D walks a Character 2D along X, Space jumps it up Y, and the
/// camera slides along at its own depth.
#[cfg(all(feature = "physics2d", feature = "gameplay"))]
#[test]
fn player_control_walks_a_character_2d_and_the_camera_slides_along() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-player-control-2d-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    // The starting scene's ground has its top at y = -2.5, and its Player box stands at x = 0, to the hero's right.
    let control = json!({"speed": 4, "jumpSpeed": 6, "turnToMove": true, "camera": "follow", "cameraDistance": 6, "cameraHeight": 3});
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody2d": {"height": 1, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2}, "playerControl": control, "transform": {"position": [-5, -1.9, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    let hero = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let camera = session
        .scene()
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .find(|id| session.scene().get::<bayleaf_scene::components::Camera>(*id).is_some())
        .unwrap();
    let at = |s: &Session, id| s.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position;
    let depth = at(&session, camera)[2];

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!(session.console().iter().all(|l| !l.text.contains("Player Control")), "nothing lacking: {:?}", session.console());
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 10})).unwrap();
    let start = at(&session, hero);
    registry.execute(&mut session, "play.input", &json!({"keys": ["D"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
    let walked = at(&session, hero);
    assert!(
        walked[0] > start[0] + 2.0 && (walked[1] - start[1]).abs() < 0.2 && walked[2] == start[2],
        "D walks along +X on the ground: {walked:?} from {start:?}"
    );
    let eye = at(&session, camera);
    assert!((eye[0] - walked[0]).abs() < 1e-6 && eye[2] == depth, "the camera is over the hero at its own depth: {eye:?}");
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 3})).unwrap();
    assert!(at(&session, hero)[1] > walked[1] + 0.3, "Space jumps up Y");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// The Frame Readout is switched by a command, which says what it shows; with no view drawing
/// (headless) it says there are no frames instead of making numbers up.
#[test]
fn the_frame_readout_shows_and_hides_by_command_and_says_when_no_view_draws() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let hidden = registry.execute(&mut session, "profile.readout", &json!({})).unwrap();
    assert_eq!(hidden, json!({ "shown": false }));
    let shown = registry.execute(&mut session, "profile.readout", &json!({ "show": true })).unwrap();
    assert!(shown["shown"] == true && shown["frames"] == 0 && shown["fps"].is_null(), "{shown}");
    session.profile_shown(1.0, crate::profiler::DrawnStats { draw_calls: 3, ..Default::default() });
    session.profile_shown(1.02, crate::profiler::DrawnStats { draw_calls: 3, ..Default::default() });
    let said = registry.execute(&mut session, "profile.readout", &json!({})).unwrap();
    assert!(said["frames"] == 2 && said["fps"].as_f64().unwrap() > 0.0 && said["drawCalls"] == 3, "{said}");
    let hidden = registry.execute(&mut session, "profile.readout", &json!({ "show": false })).unwrap();
    assert_eq!(hidden, json!({ "shown": false }));
}

/// Game Rules: the player prefab starts at the Player Start, a fall sends it back there, and the
/// time limit ends the game once, which every script hears. The state starts empty.
#[cfg(all(feature = "physics", feature = "gameplay"))]
#[test]
fn game_rules_place_restart_and_end_the_game_and_the_state_starts_empty() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-game-rules-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // A referee that notes the win in the game's state.
    let referee = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "gameWon")
            (data (i32.const 120) "cheered")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 7))
                (then (drop (call $set (i32.const 0) (i32.const 0) (i32.const 120) (i32.const 7) (f64.const 1)))))))"#,
    )
    .unwrap();
    let base = session.script_dir();
    std::fs::write(base.join("referee.wasm"), referee).unwrap();
    create(&registry, &mut session, json!({"name": "Referee", "components": {"scripts": [{"module": "referee.wasm"}]}}));
    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let hero = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody": character, "playerControl": {"speed": 4, "jumpSpeed": 6, "turnToMove": true, "camera": "none", "cameraDistance": 6, "cameraHeight": 3}}}),
    );
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": hero, "path": "hero.bprefab"})).unwrap();
    registry.execute(&mut session, "scene.object.delete", &json!({"id": hero})).unwrap();
    // The start is in the air with nothing below: the player falls and starts over.
    let start = json!({"position": [40, 2, 0], "rotation": [0, 90, 0], "scale": [1, 1, 1]});
    create(&registry, &mut session, json!({"name": "Start", "components": {"playerStart": {}, "transform": start}}));
    let rules = json!({"playerPrefab": "hero.bprefab", "respawn": true, "respawnHeight": -5, "timeLimit": 3, "timeUp": "win"});
    create(&registry, &mut session, json!({"name": "Rules", "components": {"gameRules": rules}}));
    let edited = session.scene().to_doc();
    let players = |s: &Session| {
        s.scene().world_matrices().into_iter().filter(|(id, _)| s.scene().get::<bayleaf_scene::components::PlayerControl>(*id).is_some()).collect::<Vec<_>>()
    };

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let placed = players(&session);
    assert_eq!(placed.len(), 1, "the rules placed one player");
    let (player, world) = placed[0];
    assert!((world.w_axis.x - 40.0).abs() < 1e-6, "at the Player Start: {:?}", world.w_axis);
    let state = registry.execute(&mut session, "game.state", &Value::Null).unwrap();
    assert!(state["game"].as_object().unwrap().is_empty() && state["players"].as_array().unwrap().is_empty() && state["outcome"].is_null(), "{state}");
    assert!(
        registry.execute(&mut session, "game.state.set", &json!({"name": "lives", "value": 3, "player": bayleaf_core::StableId::random().unwrap()})).is_err(),
        "only players have a player state"
    );
    let state = registry.execute(&mut session, "game.state.set", &json!({"name": "lives", "value": 3, "player": player})).unwrap();
    assert_eq!(state["players"][0]["values"]["lives"], 3.0);

    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 40})).unwrap();
    assert!(session.console().iter().any(|l| l.text.contains("starts over")), "the fall was noticed: {:?}", session.console());
    let y = session.scene().world_matrix(player).unwrap().w_axis.y;
    assert!(y > -5.0, "and the player is back above the line: {y}");
    assert!(registry.execute(&mut session, "game.state", &Value::Null).unwrap()["outcome"].is_null(), "the game still runs");

    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 30})).unwrap();
    let state = registry.execute(&mut session, "game.state", &Value::Null).unwrap();
    assert_eq!(state["outcome"], "won", "time ran out, which wins here: {state}");
    assert_eq!(state["game"]["cheered"], 1.0, "scripts heard gameWon");
    assert_eq!(session.console().iter().filter(|l| l.text == "Game won.").count(), 1, "announced once");
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), edited, "stop takes the placed player away");
    assert!(registry.execute(&mut session, "game.state", &Value::Null).unwrap()["game"].as_object().unwrap().is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

/// Saved values last from one play to the next in the project, a broken file is never written
/// over, and agents may change them only inside their write folders.
#[test]
fn saved_values_last_between_plays_and_stay_inside_the_confinement() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-saved-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // Counts the plays in a saved value.
    let counter = wat::parse_str(
        r#"(module
            (import "bayleaf" "state_get" (func $get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "plays")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_start")
              (drop (call $get (i32.const 2) (i32.const 0) (i32.const 100) (i32.const 5) (i32.const 200)))
              (drop (call $set (i32.const 2) (i32.const 0) (i32.const 100) (i32.const 5) (f64.add (f64.load (i32.const 200)) (f64.const 1))))))"#,
    )
    .unwrap();
    std::fs::write(session.script_dir().join("counter.wasm"), counter).unwrap();
    create(&registry, &mut session, json!({"name": "Counter", "components": {"scripts": [{"module": "counter.wasm"}]}}));
    let plays = |registry: &CommandRegistry, session: &mut Session| registry.execute(session, "game.state", &Value::Null).unwrap()["saved"]["plays"].clone();

    assert!(plays(&registry, &mut session).is_null(), "nothing saved yet");
    for _ in 0..2 {
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    }
    assert_eq!(plays(&registry, &mut session), 2.0, "each play counted on from the last");

    // A file that does not read is reported and left as it is.
    let file = dir.join(crate::saved::SAVED_FILE);
    std::fs::write(&file, "not json").unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(session.console().iter().any(|l| l.level == crate::Level::Error && l.text.contains("could not be read")));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json", "not written over");
    assert_eq!(registry.execute(&mut session, "game.saved.clear", &Value::Null).unwrap()["removed"], true);
    assert!(!file.exists());

    // An agent that may write only the scenes folder may not keep or clear saved values.
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(!file.exists(), "nothing written outside the write folders");
    assert!(session.console().iter().any(|l| l.text.contains("could not be written")));
    assert!(registry.execute(&mut session, "game.saved.clear", &Value::Null).is_err(), "clearing is refused too");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asset_create_makes_each_kind_that_opens_and_never_writes_over_a_file() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-create-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let create = |session: &mut Session, kind: &str, folder: &str, name: &str| {
        registry.execute(session, "asset.create", &json!({"kind": kind, "folder": folder, "name": name}))
    };

    let folder = create(&mut session, "folder", "assets", "Levels").unwrap();
    assert!(std::path::Path::new(folder["path"].as_str().unwrap()).is_dir());
    let scene = create(&mut session, "scene", "assets/Levels", "Level 1").unwrap();
    let scene = std::path::PathBuf::from(scene["path"].as_str().unwrap());
    assert!(bayleaf_scene::Scene::load(&scene).unwrap().object_count() > 0, "a new scene has a camera and a light to start from");
    for (kind, name) in [("material", "Rock"), ("visualScript", "Door")] {
        let made = create(&mut session, kind, "assets/Levels", name).unwrap();
        registry.execute(&mut session, "graph.open", &json!({"path": made["path"]})).unwrap();
    }
    assert!(create(&mut session, "scene", "assets/Levels", "Level 1.bscene").is_err(), "an existing file is never written over");
    assert!(create(&mut session, "folder", "assets", "a/b").is_err(), "a name is one file, not a path");
    assert!(create(&mut session, "folder", "missing", "X").is_err(), "the folder must exist");

    // Agents create only inside their write folders.
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(create(&mut session, "material", "assets", "Outside").is_err());
    assert!(!dir.join("assets/Outside.bmaterial").exists());
    assert!(create(&mut session, "scene", "scenes", "Inside").is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn rust_scripts_in_a_project_share_one_workspace_and_build() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-script-workspace-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    for name in ["Turn Table", "Door Opener"] {
        let made = registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": name})).unwrap();
        assert!(made["workspace"].is_string(), "a project's script joins its workspace");
    }
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let workspace: toml_edit::DocumentMut = manifest.parse().unwrap();
    let members: Vec<&str> = workspace["workspace"]["members"].as_array().unwrap().iter().filter_map(|m| m.as_str()).collect();
    assert_eq!(members, ["scripts/turn_table", "scripts/door_opener"]);
    let script: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("scripts/door_opener/Cargo.toml")).unwrap().parse().unwrap();
    assert!(script.get("workspace").is_none() && script.get("profile").is_none(), "settings live in the workspace, once");

    // A Cargo.toml that is no workspace is left alone, and the script is not made.
    let other = std::env::temp_dir().join(format!("bayleaf-script-no-workspace-{}", std::process::id()));
    std::fs::remove_dir_all(&other).ok();
    let mut elsewhere = Session::default();
    registry.execute(&mut elsewhere, "project.new", &json!({"path": other})).unwrap();
    std::fs::write(other.join("Cargo.toml"), "[package]\nname = \"game\"\n").unwrap();
    assert!(registry.execute(&mut elsewhere, "script.new", &json!({"folder": "scripts", "name": "Mover"})).is_err());
    assert!(!other.join("scripts/mover").exists(), "nothing is left behind");
    assert_eq!(std::fs::read_to_string(other.join("Cargo.toml")).unwrap(), "[package]\nname = \"game\"\n");
    std::fs::remove_dir_all(&other).ok();

    // A member builds on its own, with the workspace's settings.
    let target = std::env::temp_dir().join("bayleaf-script-build-cache");
    match crate::code_scripts::build_script(&dir.join("scripts/turn_table"), &target) {
        Ok(built) => assert!(built.module.is_file()),
        Err(error) if error.contains("rustup target add") || error.contains("needs Rust") => eprintln!("skipped: {error}"),
        Err(error) => panic!("{error}"),
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asset_delete_removes_files_and_scripts_from_the_workspace_but_never_the_project() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-delete-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    for name in ["Keep Me", "Drop Me"] {
        registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": name})).unwrap();
    }
    let delete = |session: &mut Session, path: &str| registry.execute(session, "asset.delete", &json!({"path": path, "permanent": true}));

    delete(&mut session, "materials/ground.bmaterial").unwrap();
    assert!(!dir.join("materials/ground.bmaterial").exists());
    delete(&mut session, "scripts/drop_me").unwrap();
    assert!(!dir.join("scripts/drop_me").exists());
    let workspace: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap().parse().unwrap();
    let members: Vec<&str> = workspace["workspace"]["members"].as_array().unwrap().iter().filter_map(|m| m.as_str()).collect();
    assert_eq!(members, ["scripts/keep_me"], "a deleted script leaves the workspace, the others stay");

    assert!(delete(&mut session, ".").is_err(), "never the project folder");
    assert!(delete(&mut session, "missing.txt").is_err());
    // Agents delete only inside their write folders.
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(delete(&mut session, "scripts/spin.bscript").is_err());
    assert!(dir.join("scripts/spin.bscript").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// A module that writes the value of `action` into the game value `key` every step.
fn action_reader(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut data = String::new();
    let mut body = String::new();
    for (index, (action, key)) in pairs.iter().enumerate() {
        let (a, k) = (100 + index * 64, 132 + index * 64);
        data.push_str(&format!("(data (i32.const {a}) \"{action}\") (data (i32.const {k}) \"{key}\")\n"));
        body.push_str(&format!(
            "(drop (call $set (i32.const 0) (i32.const 0) (i32.const {k}) (i32.const {}) (f64.promote_f32 (call $action (i32.const {a}) (i32.const {})))))\n",
            key.len(),
            action.len()
        ));
    }
    wat::parse_str(format!(
        r#"(module
            (import "bayleaf" "action" (func $action (param i32 i32) (result f32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            {data}
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32) {body}))"#
    ))
    .unwrap()
}

#[test]
fn a_game_locks_the_pointer_and_looks_around_by_the_mouse_until_it_is_freed() {
    // The script asks for the lock once, then keeps what it reads: the movement binding "turn",
    // the mouse delta binding "look", whether the pointer is locked, and the mouse's Y motion.
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "action" (func $action (param i32 i32) (result f32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (import "bayleaf" "pointer_lock" (func $lock (param i32) (result i32)))
            (import "bayleaf" "pointer_locked" (func $locked (result i32)))
            (import "bayleaf" "pointer_motion" (func $motion (param i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "Turn") (data (i32.const 110) "turn")
            (data (i32.const 120) "Look") (data (i32.const 130) "look")
            (data (i32.const 140) "locked") (data (i32.const 150) "my")
            (global $asked (mut i32) (i32.const 0))
            (func $keep (param $at i32) (param $len i32) (param $v f64)
              (drop (call $set (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (local.get $v))))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (i32.eqz (global.get $asked)) (then (global.set $asked (i32.const 1)) (drop (call $lock (i32.const 1)))))
              (call $keep (i32.const 110) (i32.const 4) (f64.promote_f32 (call $action (i32.const 100) (i32.const 4))))
              (call $keep (i32.const 130) (i32.const 4) (f64.promote_f32 (call $action (i32.const 120) (i32.const 4))))
              (call $keep (i32.const 140) (i32.const 6) (f64.convert_i32_u (call $locked)))
              (drop (call $motion (i32.const 200)))
              (call $keep (i32.const 150) (i32.const 2) (f64.promote_f32 (f32.load (i32.const 204))))))"#,
    )
    .unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-pointer-lock-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let look = json!({"start": "", "maps": [{"name": "Look", "actions": [
        {"name": "Turn", "kind": "value", "bindings": ["mouse:MoveX+"]},
        {"name": "Look", "kind": "value", "bindings": ["mouse:DeltaX"]}
    ]}]});
    registry.execute(&mut session, "input.asset.set", &json!({"path": "input/look.binput", "asset": look})).unwrap();
    std::fs::write(dir.join("look.wasm"), module).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Looker", "components": {"scripts": [{"module": "look.wasm"}], "inputMap": {"asset": "input/look.binput", "start": ""}}}),
    );
    let game = |session: &Session, key: &str| session.game_state().and_then(|s| s.game.get(key).copied()).unwrap_or(f64::NAN);
    let asked = |registry: &CommandRegistry, session: &mut Session| registry.execute(session, "play.status", &Value::Null).unwrap()["pointerLock"] == true;

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert!(asked(&registry, &mut session), "the game asked to lock the pointer");
    assert_eq!(game(&session, "locked"), 0.0, "not held until a view holds it");

    // Held, the pointer stays put: the mouse's own motion turns and looks.
    registry.execute(&mut session, "play.input", &json!({"keys": [], "locked": true, "motion": [30, -10]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "locked"), 1.0);
    assert_eq!((game(&session, "look"), game(&session, "my")), (30.0, -10.0), "the mouse's own motion, signed and unclamped");
    assert!(game(&session, "turn") > 0.0, "the movement bindings follow the mouse while the pointer is held");
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "look"), 0.0, "each step takes what moved since the one before");

    // Esc frees it: the game reads it free from the next step and must ask again.
    session.release_pointer_lock();
    assert!(!asked(&registry, &mut session));
    registry.execute(&mut session, "play.input", &json!({"keys": [], "motion": [30, 0]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "locked"), 0.0);
    assert_eq!(game(&session, "turn"), 0.0, "free and outside the view, the pointer turns nothing");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn input_maps_answer_per_object_count_triggers_once_and_switch() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-input-maps-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let car = json!({"start": "", "maps": [{"name": "Car", "actions": [{"name": "Horn", "kind": "trigger", "bindings": ["key:H"]}]}]});
    registry.execute(&mut session, "input.asset.set", &json!({"path": "input/car.binput", "asset": car})).unwrap();
    std::fs::write(dir.join("walker.wasm"), action_reader(&[("Jump", "walkerJump")])).unwrap();
    std::fs::write(dir.join("driver.wasm"), action_reader(&[("Horn", "driverHorn"), ("Jump", "driverJump")])).unwrap();
    create(&registry, &mut session, json!({"name": "Walker", "components": {"scripts": [{"module": "walker.wasm"}]}}));
    let driver = create(
        &registry,
        &mut session,
        json!({"name": "Driver", "components": {"scripts": [{"module": "driver.wasm"}], "inputMap": {"asset": "input/car.binput", "start": ""}}}),
    );
    let game =
        |registry: &CommandRegistry, session: &mut Session, key: &str| registry.execute(session, "game.state", &Value::Null).unwrap()["game"][key].as_f64();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space", "H"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&registry, &mut session, "walkerJump"), Some(1.0), "the project's map: Player/Jump");
    assert_eq!(game(&registry, &mut session, "driverHorn"), Some(1.0), "an object's own map comes first");
    assert_eq!(game(&registry, &mut session, "driverJump"), Some(0.0), "and its own map has no Jump");
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&registry, &mut session, "walkerJump"), Some(0.0), "a trigger counts in one step only");

    let state = registry.execute(&mut session, "input.map.set", &json!({"map": "Menu"})).unwrap();
    assert_eq!(state["project"]["active"], "Menu");
    assert_eq!(state["objects"][0]["object"], driver.as_str());
    assert!(registry.execute(&mut session, "input.map.set", &json!({"map": "Nowhere"})).is_err());
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&registry, &mut session, "walkerJump"), Some(0.0), "Player's actions are off while Menu is active");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    // Assets are checked, and agents write them only inside their folders.
    let bad = json!({"start": "", "maps": [{"name": "Player", "actions": [{"name": "Jump/High", "kind": "held", "bindings": []}]}]});
    assert!(registry.execute(&mut session, "input.asset.set", &json!({"path": "input/bad.binput", "asset": bad})).is_err(), "an action name is one name");
    // A version 1 file, with its actions named map/action in one list, still reads, sorted into maps.
    let flat = json!({"format": "bayleaf.input", "version": 1, "start": "", "actions": [{"name": "Boat/Row", "kind": "value", "bindings": ["key:R"]}]});
    std::fs::write(dir.join("input/old.binput"), flat.to_string()).unwrap();
    let old = registry.execute(&mut session, "input.asset", &json!({"path": "input/old.binput"})).unwrap();
    assert_eq!((&old["asset"]["maps"][0]["name"], &old["asset"]["maps"][0]["actions"][0]["name"]), (&json!("Boat"), &json!("Row")));
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(registry.execute(&mut session, "input.asset.set", &json!({"path": "input/car.binput", "asset": car})).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_project_holds_the_basic_shapes_as_models_and_an_older_one_gains_them_where_it_may_write() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-shape-files-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("game");
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    // Whatever the start, the four shapes, each read back as the engine's own.
    for name in bayleaf_render::assets::shapes::NAMES {
        let read = bayleaf_render::assets::load_model(&dir.join("shapes").join(format!("{name}.glb"))).unwrap();
        assert_eq!(read.indices, bayleaf_render::assets::shapes::mesh(name).unwrap().indices, "{name}");
    }
    // A project from before them: opening it writes the ones it lacks, and its file says so.
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let as_version_19 = || {
        let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        project["version"] = json!(19);
        std::fs::write(&file, project.to_string()).unwrap();
        std::fs::remove_dir_all(dir.join("shapes")).unwrap();
    };
    let version = || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap()["version"].clone();
    as_version_19();
    // Where it may not write, it opens all the same and says the engine's own shapes draw.
    let mut confined = Session::default();
    let elsewhere = base.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    confined.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&base), std::slice::from_ref(&elsewhere)).unwrap()));
    registry.execute(&mut confined, "project.open", &json!({"path": dir})).unwrap();
    assert!(!dir.join("shapes").exists() && version() == json!(19), "nothing is written outside the write roots");
    assert!(confined.console().iter().any(|l| l.text.contains("could not be added") && l.text.contains("engine's own shapes")), "{:?}", confined.console());
    // Where it may, the shapes are written and the file is at the current version.
    let mut session = Session::default();
    registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
    assert!(bayleaf_render::assets::shapes::NAMES.iter().all(|n| dir.join("shapes").join(format!("{n}.glb")).is_file()));
    assert_eq!(version(), json!(crate::project_cmds::PROJECT_VERSION));
    assert!(session.console().iter().any(|l| l.text.contains("Sphere.glb")), "{:?}", session.console());
    // A shape deleted from a current project stays deleted.
    std::fs::remove_file(dir.join("shapes/Quad.glb")).unwrap();
    registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
    assert!(!dir.join("shapes/Quad.glb").exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_collider_shaped_by_a_basic_shape_s_missing_file_takes_the_engine_s_own_shape() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let ball = create(
        &registry,
        &mut session,
        json!({"name": "Ball", "components": {"mesh": {"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5},
            "collider": {"shape": "convex", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false}}}),
    );
    let (models, problems) = crate::play::collider_models(&session);
    let shape = models.get("convex:shapes/Sphere.glb").expect("the engine's own sphere, not a box");
    assert!(shape.ray([0.0, 0.0, -5.0], [0.0, 0.0, 1.0]).is_some_and(|t| (t - 4.5).abs() < 0.01), "a sphere of diameter 1");
    assert!(problems.iter().any(|p| p.to_string().contains("engine's own shape")), "{problems:?} for {ball}");
}

#[test]
fn an_older_prefab_s_mesh_names_its_shape_s_file_as_its_model() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-old-prefab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    let old = json!({"format": "bayleaf.prefab", "version": 53, "objects": [{"id": "00000000000000000000000000000001", "components": {
        "name": "Ball", "mesh": {"shape": "sphere", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}}}]});
    std::fs::write(dir.join("ball.bprefab"), old.to_string()).unwrap();
    let placed = registry.execute(&mut session, "scene.prefab.place", &json!({"path": "ball.bprefab"})).unwrap()["id"].as_str().unwrap().to_owned();
    let placed = bayleaf_core::StableId::parse_hex(&placed).unwrap();
    assert_eq!(session.scene().component(placed, "mesh").unwrap()["model"], "shapes/Sphere.glb");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn opening_an_old_project_moves_its_inline_actions_into_an_input_map() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-input-migrate-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // A project file as format 2 wrote it.
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let old = json!({
        "format": "bayleaf.project", "version": 2, "name": "Old", "mainScene": "scenes/main.bscene",
        "settings": {"input": {"actions": [{"name": "Jump", "bindings": ["key:Space"]}]}}
    });
    std::fs::write(&file, old.to_string()).unwrap();
    let mut session = Session::default();
    registry.execute(&mut session, "project.open", &json!({"path": dir})).unwrap();
    let settings = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(settings["settings"]["input"]["map"], "input/actions.binput");
    let moved = registry.execute(&mut session, "input.asset", &json!({"path": "input/actions.binput"})).unwrap();
    assert_eq!(moved["asset"]["maps"][0]["name"], "Default", "the actions go into the map Default");
    assert_eq!(moved["asset"]["maps"][0]["actions"][0]["name"], "Jump", "keeping their names");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["version"], crate::project_cmds::PROJECT_VERSION, "written at the current project version");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asset_rename_keeps_extensions_moves_script_crates_and_follows_open_files() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-rename-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let rename = |session: &mut Session, path: &str, name: &str| registry.execute(session, "asset.rename", &json!({"path": path, "name": name}));

    registry.execute(&mut session, "graph.open", &json!({"path": dir.join("materials/ground.bmaterial")})).unwrap();
    let renamed = rename(&mut session, "materials/ground.bmaterial", "Grass").unwrap();
    assert!(renamed["path"].as_str().unwrap().ends_with("Grass.bmaterial"), "the extension stays: {renamed}");
    assert!(dir.join("materials/Grass.bmaterial").is_file() && !dir.join("materials/ground.bmaterial").exists());
    let open = registry.execute(&mut session, "graph.get", &Value::Null).unwrap();
    assert!(open["path"].as_str().unwrap().ends_with("Grass.bmaterial"), "the open graph follows its file");

    registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": "Mover"})).unwrap();
    std::fs::write(dir.join("scripts/mover.wasm"), b"\0asm").unwrap();
    rename(&mut session, "scripts/mover", "Door Opener").unwrap();
    assert!(dir.join("scripts/door_opener/src/lib.rs").is_file() && dir.join("scripts/door_opener.wasm").is_file(), "the folder and its module move");
    let crate_manifest: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("scripts/door_opener/Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(crate_manifest["package"]["name"].as_str(), Some("door_opener"));
    let workspace: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(workspace["workspace"]["members"].as_array().unwrap().iter().filter_map(|m| m.as_str()).collect::<Vec<_>>(), ["scripts/door_opener"]);

    assert!(rename(&mut session, "scripts/spin.bscript", "door_opener.wasm").is_ok(), "a different extension is kept as part of the name");
    assert!(rename(&mut session, "materials/Grass.bmaterial", "a/b").is_err());
    std::fs::write(dir.join("materials/Rock.bmaterial"), "{}").unwrap();
    assert!(rename(&mut session, "materials/Grass.bmaterial", "Rock").is_err(), "never over another file");
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(rename(&mut session, "materials/Grass.bmaterial", "Moss").is_err(), "agents rename only inside their folders");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asset_move_takes_many_in_one_call_with_what_follows_them_or_none_at_all() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-move-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    registry.execute(&mut session, "asset.create", &json!({"kind": "folder", "folder": "", "name": "art"})).unwrap();
    registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": "Mover"})).unwrap();
    std::fs::write(dir.join("scripts/mover.wasm"), b"\0asm").unwrap();
    std::fs::write(dir.join("logo.png"), b"").unwrap();
    std::fs::write(bayleaf_render::assets::import::settings_path(&dir.join("logo.png")), "{}").unwrap();
    registry.execute(&mut session, "graph.open", &json!({"path": dir.join("materials/ground.bmaterial")})).unwrap();
    let move_ = |session: &mut Session, paths: Value, folder: &str| registry.execute(session, "asset.move", &json!({"paths": paths, "folder": folder}));
    let files = |dir: &Path| -> Vec<bool> {
        ["materials/ground.bmaterial", "logo.png", "scripts/mover", "art/ground.bmaterial", "art/logo.png", "art/mover"]
            .iter()
            .map(|f| dir.join(f).exists())
            .collect()
    };

    // One already there refuses them all, before any moves.
    std::fs::write(dir.join("art/logo.png"), b"other").unwrap();
    assert!(move_(&mut session, json!(["materials/ground.bmaterial", "logo.png"]), "art").is_err());
    assert!(dir.join("materials/ground.bmaterial").is_file(), "nothing moved when one could not");
    std::fs::remove_file(dir.join("art/logo.png")).unwrap();
    assert!(move_(&mut session, json!(["art"]), "art").is_err(), "a folder does not go into itself");
    assert!(move_(&mut session, json!(["materials/ground.bmaterial"]), "materials").is_err(), "nor where it already is");
    assert!(move_(&mut session, json!(["."]), "art").is_err(), "never the project folder");
    assert!(move_(&mut session, json!([]), "art").is_err());

    let moved = move_(&mut session, json!(["materials/ground.bmaterial", "logo.png", "scripts/mover"]), "art").unwrap();
    assert_eq!(moved["paths"].as_array().map(Vec::len), Some(3), "where each went: {moved}");
    assert_eq!(files(&dir), [false, false, false, true, true, true], "all three moved in one call");
    assert!(dir.join("art/mover.wasm").is_file(), "a Rust script's module goes along");
    assert!(bayleaf_render::assets::import::settings_path(&dir.join("art/logo.png")).is_file(), "and an image's import settings");
    let workspace: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(workspace["workspace"]["members"].as_array().unwrap().iter().filter_map(|m| m.as_str()).collect::<Vec<_>>(), ["art/mover"]);
    let open = registry.execute(&mut session, "graph.get", &Value::Null).unwrap();
    assert!(open["path"].as_str().unwrap().replace('\\', "/").ends_with("art/ground.bmaterial"), "the open graph follows its file");

    // A folder holding a script moves its workspace entry too.
    registry.execute(&mut session, "asset.create", &json!({"kind": "folder", "folder": "", "name": "old"})).unwrap();
    move_(&mut session, json!(["art"]), "old").unwrap();
    let workspace: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(workspace["workspace"]["members"].as_array().unwrap().iter().filter_map(|m| m.as_str()).collect::<Vec<_>>(), ["old/art/mover"]);

    // Agents move only inside their write folders, from and to.
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(move_(&mut session, json!(["scripts/spin.bscript"]), "scenes").is_err(), "from outside the write roots");
    assert!(move_(&mut session, json!([scenes.join("main.bscene")]), "old").is_err(), "to outside the write roots");
    assert!(dir.join("scripts/spin.bscript").is_file() && scenes.join("main.bscene").is_file());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asset_delete_and_duplicate_take_many_paths_and_check_them_all_first() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-many-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    registry.execute(&mut session, "asset.create", &json!({"kind": "folder", "folder": "", "name": "art"})).unwrap();
    for name in ["a.png", "b.png", "Crate 2.png"] {
        std::fs::write(dir.join("art").join(name), name).unwrap();
    }
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);

    let copies = run(&mut session, "asset.duplicate", json!({"paths": ["art/a.png", "art/Crate 2.png", "art"]})).unwrap();
    let names: Vec<String> =
        copies["paths"].as_array().unwrap().iter().map(|p| Path::new(p.as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["art 2"], "files inside a folder copied too go with its copy: {copies}");
    assert!(dir.join("art 2/a.png").is_file() && dir.join("art 2/Crate 2.png").is_file(), "the folder is copied with what it holds");
    let copies = run(&mut session, "asset.duplicate", json!({"paths": ["art/a.png", "art/Crate 2.png"]})).unwrap();
    assert_eq!(copies["paths"].as_array().map(Vec::len), Some(2));
    assert_eq!(std::fs::read(dir.join("art/a 2.png")).unwrap(), b"a.png", "a copy beside it, the extension kept");
    assert!(dir.join("art/Crate 3.png").is_file(), "a name ending in a number counts on");
    assert!(run(&mut session, "asset.duplicate", json!({"paths": ["art/a.png", "missing.png"]})).is_err());
    assert!(!dir.join("art/a 3.png").exists(), "nothing is copied when one cannot be");
    registry.execute(&mut session, "script.new", &json!({"folder": "scripts", "name": "Mover"})).unwrap();
    assert!(run(&mut session, "asset.duplicate", json!({"paths": ["scripts/mover"]})).is_err(), "a Rust script's crate is not copied");

    let delete = |session: &mut Session, paths: Value| registry.execute(session, "asset.delete", &json!({"paths": paths, "permanent": true}));
    assert!(delete(&mut session, json!(["art/a.png", "missing.png"])).is_err());
    assert!(dir.join("art/a.png").is_file(), "nothing is deleted when one cannot be");
    assert!(delete(&mut session, json!(["art/a.png", "."])).is_err(), "never the project folder");
    assert!(registry.execute(&mut session, "asset.delete", &json!({"path": "art/a.png", "paths": ["art/b.png"]})).is_err(), "path or paths, not both");
    let deleted = delete(&mut session, json!(["art/a.png", "art/b.png", "art 2", "art 2/a.png"])).unwrap();
    assert_eq!(deleted["paths"].as_array().map(Vec::len), Some(3), "a path inside another listed goes with it: {deleted}");
    assert!(!dir.join("art/a.png").exists() && !dir.join("art/b.png").exists() && !dir.join("art 2").exists());

    // Agents copy and delete only inside their write folders.
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    assert!(delete(&mut session, json!([scenes.join("main.bscene"), "art/a 2.png"])).is_err());
    assert!(run(&mut session, "asset.duplicate", json!({"paths": ["art/a 2.png"]})).is_err());
    assert!(scenes.join("main.bscene").is_file() && dir.join("art/a 2.png").is_file() && !dir.join("art/a 3.png").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn visual_script_variables_are_declared_renamed_with_their_nodes_undone_and_saved() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    registry.execute(&mut session, "graph.variable.add", &json!({"name": "lives", "type": "number", "start": 3})).unwrap();
    let node = registry.execute(&mut session, "graph.node.add", &json!({"kind": "setVariable", "position": [0, 0]})).unwrap()["node"].clone();
    registry.execute(&mut session, "graph.node.set", &json!({"node": node, "name": "name", "value": "lives"})).unwrap();
    assert!(registry.execute(&mut session, "graph.variable.add", &json!({"name": "lives", "type": "vector"})).is_err(), "names are unique");
    assert!(registry.execute(&mut session, "graph.variable.add", &json!({"name": "on", "type": "trueFalse", "start": 2})).is_err(), "the start fits the type");

    registry.execute(&mut session, "graph.variable.set", &json!({"name": "lives", "rename": "hearts", "start": 5})).unwrap();
    let graph = registry.execute(&mut session, "graph.get", &Value::Null).unwrap()["graph"].clone();
    assert_eq!(graph["variables"][0], json!({"name": "hearts", "type": "number", "start": 5}));
    let set_node = graph["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "setVariable").unwrap();
    assert_eq!(set_node["values"]["name"], "hearts", "its nodes follow the new name");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(registry.execute(&mut session, "graph.get", &Value::Null).unwrap()["graph"]["variables"][0]["name"], "lives", "undo brings the old name back");

    let path = std::env::temp_dir().join(format!("bayleaf-variables-{}.bscript", std::process::id()));
    registry.execute(&mut session, "graph.save", &json!({"path": path})).unwrap();
    registry.execute(&mut session, "graph.open", &json!({"path": path})).unwrap();
    assert_eq!(registry.execute(&mut session, "graph.get", &Value::Null).unwrap()["graph"]["variables"][0]["start"], 3, "variables are saved with the graph");
    registry.execute(&mut session, "graph.variable.remove", &json!({"name": "lives"})).unwrap();
    std::fs::remove_file(&path).ok();

    registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
    assert!(registry.execute(&mut session, "graph.variable.add", &json!({"name": "x", "type": "number"})).is_err(), "materials have no variables");
}

#[test]
fn a_visual_scripts_menu_path_is_a_checked_field_that_undoes() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let set = registry.execute(&mut session, "graph.menu.set", &json!({"path": " Light / Flicker "})).unwrap();
    assert_eq!(set["path"], "Light/Flicker", "parts are trimmed");
    let menu = |session: &mut Session| registry.execute(session, "graph.get", &Value::Null).unwrap()["graph"]["menu"].clone();
    assert_eq!(menu(&mut session), "Light/Flicker");
    assert!(registry.execute(&mut session, "graph.menu.set", &json!({"path": "Light//Flicker"})).is_err(), "an empty part is refused");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(menu(&mut session), Value::Null, "undo takes the path away again");
    registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
    assert!(registry.execute(&mut session, "graph.menu.set", &json!({"path": "Light/Flicker"})).is_err(), "materials have no menu path");
}

#[test]
fn set_component_changes_a_field_in_play_and_stop_restores_it() {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut graph = Graph::new(catalog);
    let update = graph.nodes.iter().find(|n| n.kind == "update").unwrap().id;
    let set = graph.add_node(catalog, "setComponent", [0.0, 0.0]).unwrap();
    let number = graph.add_node(catalog, "number", [0.0, 0.0]).unwrap();
    graph.set_value(catalog, number, "value", json!(7.0)).unwrap();
    graph.connect(catalog, Link { from: PinRef::new(update, "then"), to: PinRef::new(set, "run") }).unwrap();
    graph.connect(catalog, Link { from: PinRef::new(number, "value"), to: PinRef::new(set, "intensity") }).unwrap();
    let bytes = bayleaf_script::visual::compile(&graph).unwrap();
    let (registry, mut session, id, dir) = scripted_scene("fields", &bytes);
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "pointLight"})).unwrap();
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let intensity = |session: &Session| session.scene().component(object, "pointLight").unwrap()["intensity"].as_f64().unwrap();
    let before = intensity(&session);
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 2})).unwrap();
    assert!((intensity(&session) - 7.0).abs() < 1e-6, "the script set the light's intensity");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(intensity(&session), before, "stopping play puts the light back");
    std::fs::remove_dir_all(&dir).ok();
}

/// A visual script with an On Start chain of `actions`, each `(kind, settings)`, saved as `file`.
pub(crate) fn script_file(file: &std::path::Path, actions: &[(&str, Value)]) {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut graph = Graph::empty(catalog);
    let mut previous = (graph.add_node(catalog, "start", [0.0, 0.0]).unwrap(), "then");
    for (kind, settings) in actions {
        let node = graph.add_node(catalog, kind, [0.0, 0.0]).unwrap();
        for (name, value) in settings.as_object().cloned().unwrap_or_default() {
            graph.set_value(catalog, node, &name, value).unwrap();
        }
        graph.connect(catalog, Link { from: PinRef::new(previous.0, previous.1), to: PinRef::new(node, "run") }).unwrap();
        previous = (node, "then");
    }
    std::fs::write(file, graph.to_json()).unwrap();
}

#[test]
fn scenes_load_in_play_added_or_in_place_and_added_ones_unload() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-scene-load-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    // The room scene: one object whose script says it started.
    script_file(&dir.join("room.bscript"), &[("log", json!({ "message": "room started" }))]);
    create(&registry, &mut session, json!({"name": "Room", "components": {"scripts": [{"module": "room.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    // The hub scene: its script adds the room when play starts.
    registry.execute(&mut session, "scene.new", &Value::Null).unwrap();
    script_file(&dir.join("hub.bscript"), &[("loadScene", json!({ "scene": "room.bscene", "additive": true }))]);
    create(&registry, &mut session, json!({"name": "Hub", "components": {"scripts": [{"module": "hub.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("hub.bscene")})).unwrap();
    let edited = session.scene().to_doc();
    let names = |session: &Session| -> Vec<String> {
        session.scene().world_matrices().iter().filter_map(|(id, _)| session.scene().name(*id).map(str::to_owned)).collect()
    };
    let room_starts = |session: &Session| session.console().iter().filter(|l| l.text.contains("room started")).count();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1})).unwrap();
    assert_eq!(names(&session), ["Hub", "Room"], "the hub's Load Scene added the room");
    assert_eq!(room_starts(&session), 1, "the added room's script started");
    let listed = registry.execute(&mut session, "play.scene.list", &Value::Null).unwrap();
    assert_eq!(listed["added"][0]["path"], "room.bscene");

    let removed = registry.execute(&mut session, "play.scene.unload", &json!({"path": "room.bscene"})).unwrap();
    assert_eq!(removed["removed"], 1);
    assert_eq!(names(&session), ["Hub"], "unloading removes what was added");
    assert!(registry.execute(&mut session, "play.scene.unload", &json!({"path": "room.bscene"})).is_err(), "nothing left to unload");

    // In place of the playing scene: the room alone, its script starts, the game's values stay.
    registry.execute(&mut session, "game.state.set", &json!({"name": "coins", "value": 3})).unwrap();
    registry.execute(&mut session, "play.scene.load", &json!({"path": "room.bscene"})).unwrap();
    assert_eq!(names(&session), ["Room"]);
    assert_eq!(room_starts(&session), 2);
    assert_eq!(registry.execute(&mut session, "game.state", &Value::Null).unwrap()["game"]["coins"], 3.0, "the game's values carry over");
    assert!(registry.execute(&mut session, "play.scene.load", &json!({"path": "room.bmaterial"})).is_err(), "only scene files load");

    // An agent cannot load a scene from outside its folders.
    let outside = std::env::temp_dir().join(format!("bayleaf-scene-load-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(dir.join("room.bscene"), outside.join("room.bscene")).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let escape = format!("../{}/room.bscene", outside.file_name().unwrap().to_string_lossy());
    assert!(registry.execute(&mut session, "play.scene.load", &json!({"path": escape, "additive": true})).is_err(), "outside the readable folders");
    session.set_confinement(None);

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), edited, "stopping brings back the scene as edited");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&outside).ok();
}

#[test]
fn agents_read_the_console_newest_last_and_can_ask_for_errors_only() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    for n in 0..5 {
        session.log_line(crate::Level::Info, format!("note {n}"));
    }
    session.log_line(crate::Level::Error, "it broke".to_owned());
    let read = registry.execute(&mut session, "console.read", &json!({"last": 2})).unwrap();
    assert_eq!(read["lines"], json!([{"level": "info", "text": "note 4"}, {"level": "error", "text": "it broke"}]));
    let errors = registry.execute(&mut session, "console.read", &json!({"errors": true})).unwrap();
    assert_eq!(errors["total"], 1);
    assert_eq!(errors["lines"][0]["text"], "it broke");
}

#[test]
fn agents_list_a_projects_files_as_the_project_panel_does_inside_their_folders() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-asset-list-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    std::fs::create_dir_all(dir.join("target")).unwrap();
    std::fs::write(dir.join(".hidden"), "x").unwrap();
    let top = registry.execute(&mut session, "asset.list", &Value::Null).unwrap();
    let paths: Vec<&str> = top["entries"].as_array().unwrap().iter().filter_map(|e| e["path"].as_str()).collect();
    assert!(paths.contains(&"materials") && !paths.iter().any(|p| p.contains("target") || p.contains(".hidden")), "{paths:?}");
    let all = registry.execute(&mut session, "asset.list", &json!({"recursive": true})).unwrap();
    assert!(all["entries"].as_array().unwrap().iter().any(|e| e["kind"] == "Material" && e["path"].as_str().unwrap().starts_with("materials/")), "{all}");
    session.set_confinement(Some(
        crate::confine::Confinement::new(std::slice::from_ref(&dir.join("materials")), std::slice::from_ref(&dir.join("materials"))).unwrap(),
    ));
    assert!(registry.execute(&mut session, "asset.list", &json!({"path": "scenes"})).is_err(), "outside the readable folders");
    assert!(registry.execute(&mut session, "asset.list", &json!({"path": "materials"})).is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

/// A mono 16-bit WAV file of `seconds` at 8 kHz.
#[cfg(feature = "audio")]
pub(crate) fn beep(seconds: f64) -> Vec<u8> {
    let frames = (8_000.0 * seconds) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + frames * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    for value in [1u16, 1] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [8_000u32, 16_000] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [2u16, 16] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(frames * 2).to_le_bytes());
    for _ in 0..frames {
        bytes.extend_from_slice(&8_000i16.to_le_bytes());
    }
    bytes
}

#[cfg(feature = "audio")]
#[test]
fn sounds_play_from_audio_sources_scripts_and_agents_silently_in_tests() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-sound-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hum.wav"), beep(1.0)).unwrap();
    std::fs::write(dir.join("click.wav"), beep(0.25)).unwrap();
    script_file(&dir.join("clicker.bscript"), &[("playSoundAt", json!({ "sound": "click.wav" }))]);
    let speaker = create(
        &registry,
        &mut session,
        json!({"name": "Speaker", "components": {"audioSource": {"clip": "hum.wav", "volume": 1, "looping": true, "playOnStart": true, "spatial": true, "range": 30}}}),
    );
    create(&registry, &mut session, json!({"name": "Clicker", "components": {"scripts": [{"module": "clicker.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("noise.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
    let playing = registry.execute(&mut session, "audio.playing", &Value::Null).unwrap();
    assert_eq!(playing["heard"], false, "tests play sound silently");
    let sources: Vec<&str> = playing["sounds"].as_array().unwrap().iter().filter_map(|s| s["source"].as_str()).collect();
    assert!(sources.contains(&"hum.wav") && sources.contains(&"click.wav"), "the Audio Source and the script's sound: {sources:?}");

    // The click is a quarter second long; the hum loops.
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    let playing = registry.execute(&mut session, "audio.playing", &Value::Null).unwrap();
    assert_eq!(playing["sounds"].as_array().unwrap().len(), 1, "only the looping hum is left: {playing}");
    assert_eq!(registry.execute(&mut session, "audio.stop", &json!({"id": speaker})).unwrap()["stopped"], 1);
    assert!(registry.execute(&mut session, "audio.playing", &Value::Null).unwrap()["sounds"].as_array().unwrap().is_empty());
    registry.execute(&mut session, "audio.play", &json!({"id": speaker})).unwrap();
    assert_eq!(registry.execute(&mut session, "audio.playing", &Value::Null).unwrap()["sounds"][0]["object"], speaker.as_str());
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(not(feature = "audio"))]
#[test]
fn a_build_without_sound_says_so() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let error = registry.execute(&mut session, "audio.playing", &Value::Null).unwrap_err().to_string();
    assert!(error.contains("no sound"), "{error}");
}

/// The object named `name` in the session's scene, if any.
#[cfg(feature = "streaming")]
fn named(session: &Session, name: &str) -> Option<bayleaf_core::StableId> {
    session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name))
}

#[cfg(feature = "streaming")]
#[test]
fn a_split_world_streams_its_cells_in_and_out_around_the_camera() {
    use bayleaf_scene::components::Transform;
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-stream-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let place = |x: f64, z: f64| json!({"position": [x, 0.0, z], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]});
    let camera = create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {"transform": place(0.0, 0.0), "camera": serde_json::to_value(bayleaf_scene::components::Camera::default()).unwrap()}}),
    );
    create(&registry, &mut session, json!({"name": "Tree", "components": {"transform": place(30.0, 0.0)}}));
    create(&registry, &mut session, json!({"name": "Rock", "components": {"transform": place(210.0, 5.0)}}));
    create(
        &registry,
        &mut session,
        json!({"name": "Lost", "components": {"streamedArea": {"scene": "cells/missing.bscene", "loadDistance": 10, "keepMargin": 1}}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("world.bscene")})).unwrap();

    assert!(registry.execute(&mut session, "stream.split", &json!({"cellSize": 100, "folder": "../outside"})).is_err());
    let split = registry.execute(&mut session, "stream.split", &json!({"cellSize": 100, "folder": "cells"})).unwrap();
    assert_eq!(split["moved"], 2, "the camera and the area stay: {split}");
    assert_eq!(split["areas"].as_array().unwrap().len(), 2, "one area per cell with objects");
    assert!(named(&session, "Tree").is_none() && named(&session, "Camera").is_some());
    assert!(dir.join("cells/cell_0_0.bscene").is_file() && dir.join("cells/cell_2_0.bscene").is_file());
    assert!(registry.execute(&mut session, "stream.split", &json!({"cellSize": 100, "folder": "cells"})).is_err(), "nothing left to split");

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "stream.wait", &json!({})).unwrap();
    let areas = registry.execute(&mut session, "stream.areas", &Value::Null).unwrap();
    let state = |areas: &Value, scene: &str| areas["areas"].as_array().unwrap().iter().find(|a| a["scene"] == scene).map(|a| a["state"].clone()).unwrap();
    assert_eq!(state(&areas, "cells/cell_0_0.bscene"), "here", "the near cell came: {areas}");
    assert_eq!(state(&areas, "cells/cell_2_0.bscene"), "away", "the far one did not");
    assert_eq!(state(&areas, "cells/missing.bscene"), "failed");
    assert!(session.console.iter().any(|l| l.text.contains("missing.bscene could not be added")), "the failure is in the console");
    let tree = named(&session, "Tree").expect("the tree came back with its cell");
    let at = session.scene().world_matrix(tree).unwrap().w_axis.truncate();
    assert!(at.distance(bayleaf_core::math::DVec3::new(30.0, 0.0, 0.0)) < 1e-9, "where it was before the split: {at}");

    let camera = bayleaf_core::StableId::parse_hex(&camera).unwrap();
    session.scene.set(camera, Transform { position: [250.0, 0.0, 50.0], ..Transform::default() }).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02})).unwrap();
    registry.execute(&mut session, "stream.wait", &json!({})).unwrap();
    let areas = registry.execute(&mut session, "stream.areas", &Value::Null).unwrap();
    assert_eq!(state(&areas, "cells/cell_0_0.bscene"), "away", "the cell left behind went: {areas}");
    assert_eq!(state(&areas, "cells/cell_2_0.bscene"), "here");
    assert!(named(&session, "Tree").is_none() && named(&session, "Rock").is_some());

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(named(&session, "Rock").is_none(), "stop brings back the scene without streamed objects");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(named(&session, "Tree").is_some() && named(&session, "Streamed World").is_none(), "the split undoes");
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(not(feature = "streaming"))]
#[test]
fn a_build_without_streaming_says_so() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    create(&registry, &mut session, json!({"name": "Area", "components": {"streamedArea": {"scene": "a.bscene", "loadDistance": 10, "keepMargin": 1}}}));
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!(registry.execute(&mut session, "stream.areas", &Value::Null).is_err());
    assert!(session.console.iter().any(|l| l.text.contains("no world streaming")));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
}

#[test]
fn a_project_exports_as_a_game_folder_that_runs_without_the_editor() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Space Race");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    // A Rust script's crate (its built module beside it), saved values, and a note the game does not use.
    std::fs::create_dir_all(project.join("scripts/mover/src")).unwrap();
    std::fs::write(project.join("scripts/mover/Cargo.toml"), "[package]").unwrap();
    std::fs::write(project.join("scripts/mover/src/lib.rs"), "// source").unwrap();
    std::fs::write(project.join("scripts/mover.wasm"), b"\0asm\x01\0\0\0").unwrap();
    std::fs::create_dir_all(project.join("saves")).unwrap();
    std::fs::write(project.join("saves/progress.json"), "{}").unwrap();
    std::fs::write(project.join("notes.txt"), "todo").unwrap();
    let player = base.join("player-program");
    let program_bytes = [b"the player".as_slice(), &crate::export::FORMATS].concat();
    std::fs::write(&player, &program_bytes).unwrap();
    let out = base.join("out");

    let missing = registry.execute(&mut session, "project.export", &json!({"folder": out, "player": base.join("nothing")}));
    assert!(matches!(&missing, Err(CommandError::Said(m)) if m.to_string().contains("player program")), "a missing player says so: {missing:?}");
    assert!(registry.execute(&mut session, "project.export", &json!({"folder": project, "player": player})).is_err(), "not into the project itself");

    let result = registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).unwrap();
    let game = out.join("Space Race");
    let program = game.join(format!("Space Race{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(std::fs::read(&program).unwrap(), program_bytes, "the player under the game's name");
    // The game's files are in one pack beside the program, not readable one by one.
    assert!(!game.join(crate::export::GAME_FOLDER).exists(), "no folder of the game's files");
    let packed = crate::pack::unpack(&std::fs::read(game.join(crate::pack::PACK_FILE)).unwrap()).unwrap();
    let file = |name: &str| packed.iter().find(|(p, _)| p == name).map(|(_, b)| b.clone());
    assert!(file("scripts/spin.bscript").unwrap().starts_with(bayleaf_script::WASM_MAGIC), "visual scripts are compiled");
    assert!(file("scripts/mover.wasm").is_some(), "built modules go along");
    assert!(file("scenes/daylight.blight").is_some(), "the lighting asset the scene names goes along");
    for left in ["scripts/mover/src/lib.rs", "scripts/mover/Cargo.toml", "saves/progress.json", "notes.txt"] {
        assert!(file(left).is_none(), "{left} stays behind");
    }
    let skipped: Vec<&str> = result["skipped"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(skipped.contains(&"notes.txt") && skipped.contains(&"saves"), "and is listed: {skipped:?}");
    assert!(registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).is_err(), "not over an earlier export");

    // The player finds the game beside it, and it plays from the compiled scripts.
    let found = crate::export::packaged_game(&program, None).expect("the game beside the program");
    let mut game_session = Session::default();
    registry.execute(&mut game_session, "project.open", &json!({"path": found})).unwrap();
    let started = registry.execute(&mut game_session, "play.start", &Value::Null).unwrap();
    assert!(started["running"].as_u64().unwrap() > 0, "its scripts run: {started}");
    assert!(game_session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", game_session.console());
    registry.execute(&mut game_session, "play.stop", &Value::Null).unwrap();
    assert_eq!(started["runtime"], "interpreted", "exported interpreted, it plays interpreted");

    // Exported compiled to machine code, the game says so, and the player runs it that way (or
    // says why it interprets them).
    let fast = base.join("fast");
    registry.execute(&mut session, "project.export", &json!({"folder": fast, "player": player, "mode": "compiled"})).unwrap();
    let found = crate::export::packaged_game(&fast.join("Space Race").join(format!("Space Race{}", std::env::consts::EXE_SUFFIX)), None).unwrap();
    let mut game_session = Session::default();
    registry.execute(&mut game_session, "project.open", &json!({"path": found})).unwrap();
    let mode = crate::export::chosen_mode(&game_session, crate::export::Platform::current());
    assert_eq!(mode, crate::export::ScriptMode::Compiled, "the exported project keeps the mode");
    let started = registry.execute(&mut game_session, "play.start", &json!({"scripts": mode.runtime()})).unwrap();
    assert!(started["running"].as_u64().unwrap() > 0, "its scripts run: {started}");
    if cfg!(feature = "compiled-scripts") {
        assert_eq!(started["runtime"], "compiled");
    } else {
        assert_eq!(started["runtime"], "interpreted");
        assert!(game_session.console().iter().any(|l| l.text.contains("Scripts are interpreted")), "it says why: {:?}", game_session.console());
    }
    registry.execute(&mut game_session, "play.stop", &Value::Null).unwrap();

    // Agents export only into their write roots.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&base), std::slice::from_ref(&project)).unwrap()));
    assert!(registry.execute(&mut session, "project.export", &json!({"folder": base.join("elsewhere"), "player": player})).is_err());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn the_export_check_says_what_stops_an_export_for_each_platform_and_script_mode() {
    use crate::export::{Platform, ScriptMode};
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-check-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Checked");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let player = base.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    // A built Rust script with its source beside the visual one the starter project has.
    std::fs::create_dir_all(project.join("scripts/mover/src")).unwrap();
    std::fs::write(project.join("scripts/mover/Cargo.toml"), "[package]").unwrap();
    std::fs::write(project.join("scripts/mover/src/lib.rs"), "// source").unwrap();
    std::fs::write(project.join("scripts/mover.wasm"), b"\0asm\x01\0\0\0").unwrap();
    let check = |session: &mut Session, platform: Platform, mode: ScriptMode| {
        registry.execute(session, "project.export.check", &json!({"platform": platform, "mode": mode, "player": player})).unwrap()
    };
    let errors = |report: &Value| -> Vec<String> {
        report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == "error").map(|f| f["message"].as_str().unwrap().to_owned()).collect()
    };

    let here = check(&mut session, Platform::current(), ScriptMode::Interpreted);
    assert_eq!(here["ready"], true, "a fresh project exports for this system, interpreted: {here}");

    // A player built before the editor's formats changed would close as the game starts: refused,
    // whether it carries no formats mark or an older one; a newer one plays older files.
    let (project_version, scene_version) = crate::export::player_formats(&player).unwrap().expect("the stand-in player carries this build's mark");
    let checked = |session: &mut Session, bytes: Vec<u8>| {
        let stale = base.join("stale-player");
        std::fs::write(&stale, bytes).unwrap();
        registry.execute(session, "project.export.check", &json!({"platform": Platform::current(), "mode": ScriptMode::Interpreted, "player": stale})).unwrap()
    };
    let unmarked = checked(&mut session, b"an old player".to_vec());
    assert_eq!(unmarked["ready"], false);
    assert!(errors(&unmarked).iter().any(|e| e.contains("older than this editor")), "{unmarked}");
    let older = checked(&mut session, [b"MZ".as_slice(), &crate::export::formats_mark(project_version, scene_version - 1)].concat());
    assert!(errors(&older).iter().any(|e| e.contains("would close")), "{older}");
    let newer = checked(&mut session, [b"MZ".as_slice(), &crate::export::formats_mark(project_version + 1, scene_version + 1)].concat());
    assert_eq!(newer["ready"], true, "{newer}");
    let elsewhere = Platform::ALL.into_iter().find(|p| *p != Platform::current()).unwrap();
    // Another system takes a player built there; this "player" is not a program for it.
    assert!(errors(&check(&mut session, elsewhere, ScriptMode::Interpreted)).iter().any(|e| e.contains("not")), "other systems say what is missing");
    let compiled = check(&mut session, Platform::current(), ScriptMode::Compiled);
    assert_eq!(compiled["ready"], true, "scripts compiled to machine code export for this system: {compiled}");
    assert!(errors(&check(&mut session, Platform::Web, ScriptMode::Compiled)).iter().any(|e| e.contains("browsers")), "but not for the web");
    let native = check(&mut session, Platform::current(), ScriptMode::Native);
    let said = |report: &Value, severity: &str| -> Vec<String> {
        report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == severity).map(|f| f["message"].as_str().unwrap().to_owned()).collect()
    };
    assert!(said(&native, "warning").iter().any(|w| w.contains("no sandbox")), "native says plainly what it gives up: {native}");
    // It builds the player here, from the engine's source with cargo: ready when both are found.
    assert_eq!(native["ready"] == true, ScriptMode::Native.available_for(Platform::current()), "{native}");
    assert!(errors(&check(&mut session, Platform::Web, ScriptMode::Native)).iter().any(|e| e.contains("on this computer")), "only for this system");
    let runs = |path: &str| native["scripts"].as_array().unwrap().iter().find(|s| s["path"] == path).map(|s| s["runs"].clone()).unwrap();
    assert_eq!(runs("scripts/mover.wasm"), json!("native"), "a Rust script with its source would be native");
    assert_eq!(runs("scripts/spin.bscript"), json!("compiled"), "a visual script would stay compiled WebAssembly");

    // A broken visual script, an unbuilt Rust script and a file a scene names that is gone.
    std::fs::write(project.join("scripts/broken.bscript"), "{ not a graph").unwrap();
    std::fs::create_dir_all(project.join("scripts/unbuilt/src")).unwrap();
    std::fs::write(project.join("scripts/unbuilt/Cargo.toml"), "[package]").unwrap();
    let material = std::fs::read_dir(project.join("materials")).unwrap().flatten().next().unwrap().path();
    std::fs::remove_file(&material).unwrap();
    std::fs::remove_file(project.join("scenes/daylight.blight")).unwrap();
    let broken = check(&mut session, Platform::current(), ScriptMode::Interpreted);
    let found = errors(&broken);
    assert!(found.iter().any(|e| e.contains("broken.bscript")), "{found:?}");
    assert!(found.iter().any(|e| e.contains("unbuilt") && e.contains("not built")), "{found:?}");
    assert!(found.iter().any(|e| e.contains("not in the project")), "{found:?}");
    assert!(found.iter().any(|e| e.contains("daylight.blight") && e.contains("not in the project")), "a scene's lighting asset too: {found:?}");

    // The export refuses what the check refuses, and writes nothing.
    let out = base.join("out");
    let refused = registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player}));
    assert!(matches!(&refused, Err(CommandError::Said(m)) if m.to_string().contains("cannot be exported yet")), "{refused:?}");
    assert!(!out.exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn an_export_takes_the_chosen_scenes_and_starts_with_the_chosen_one() {
    use bayleaf_graph::Graph;
    use bayleaf_script::visual::CATALOG;
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-scenes-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Levels");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let main = std::fs::read(project.join("scenes/main.bscene")).unwrap();
    for scene in ["scenes/menu.bscene", "scenes/secret.bscene"] {
        std::fs::write(project.join(scene), &main).unwrap();
    }
    // A visual script that loads the scene the game will leave out.
    let mut graph = Graph::empty(&CATALOG);
    let start = graph.add_node(&CATALOG, "start", [0.0, 0.0]).unwrap();
    let load = graph.add_node(&CATALOG, "loadScene", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, load, "scene", json!("scenes/secret.bscene")).unwrap();
    graph.connect(&CATALOG, bayleaf_graph::Link { from: bayleaf_graph::PinRef::new(start, "then"), to: bayleaf_graph::PinRef::new(load, "run") }).unwrap();
    std::fs::write(project.join("scripts/load.bscript"), graph.to_json()).unwrap();

    let player = base.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    // By default every scene goes, and the game starts with the main scene.
    let check = registry.execute(&mut session, "project.export.check", &json!({"player": player})).unwrap();
    assert_eq!(check["startScene"], "scenes/main.bscene");
    assert!(check["scenes"].as_array().unwrap().iter().all(|s| s["included"] == true), "{}", check["scenes"]);

    // The menu starts the game, and only the menu and the main scene go.
    let mut settings = registry.execute(&mut session, "project.settings", &Value::Null).unwrap()["settings"].clone();
    settings["game"]["startScene"] = json!("scenes/menu.bscene");
    settings["game"]["scenes"] = json!(["scenes/main.bscene"]);
    registry.execute(&mut session, "project.settings.set", &json!({ "settings": settings })).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"player": player})).unwrap();
    assert_eq!(check["startScene"], "scenes/menu.bscene");
    let included = |path: &str| check["scenes"].as_array().unwrap().iter().find(|s| s["path"] == path).map(|s| (s["included"] == true, s["start"] == true));
    assert_eq!(included("scenes/menu.bscene"), Some((true, true)), "the start scene always goes");
    assert_eq!(included("scenes/main.bscene"), Some((true, false)));
    assert_eq!(included("scenes/secret.bscene"), Some((false, false)));
    let said = check["findings"].to_string();
    assert!(said.contains("scripts/load.bscript names scenes/secret.bscene"), "a file naming a scene left out is named: {said}");
    assert_eq!(check["ready"], true, "{said}");

    let out = base.join("out");
    let result = registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).unwrap();
    let skipped: Vec<&str> = result["skipped"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(skipped.contains(&"scenes/secret.bscene"), "the scene left out is listed: {skipped:?}");
    let program = out.join("Levels").join(format!("Levels{}", std::env::consts::EXE_SUFFIX));
    let found = crate::export::packaged_game(&program, None).unwrap();
    let packed = crate::pack::unpack(&std::fs::read(out.join("Levels").join(crate::pack::PACK_FILE)).unwrap()).unwrap();
    assert!(!packed.iter().any(|(p, _)| p == "scenes/secret.bscene"), "and stays behind");
    let mut game = Session::default();
    let opened = registry.execute(&mut game, "project.open", &json!({"path": found})).unwrap();
    assert!(opened["scene"].as_str().unwrap().replace('\\', "/").ends_with("scenes/menu.bscene"), "the game opens with the start scene: {opened}");

    // Paths outside the project are refused.
    settings["game"]["scenes"] = json!(["../elsewhere.bscene"]);
    assert!(registry.execute(&mut session, "project.settings.set", &json!({ "settings": settings })).is_err());
    settings["game"]["scenes"] = Value::Null;
    settings["game"]["startScene"] = json!("scenes/menu.txt");
    assert!(registry.execute(&mut session, "project.settings.set", &json!({ "settings": settings })).is_err());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn an_older_scene_s_environment_moves_into_a_lighting_asset_the_scene_then_names() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-lighting-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let old = json!({
        "format": "bayleaf.scene", "version": 16,
        "objects": [{ "id": "0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a11", "parent": null, "components": {
            "name": "Sky",
            "environment": { "skyColor": [0.1, 0.2, 0.3], "horizonColor": [0.4, 0.5, 0.6], "groundColor": [0.2, 0.2, 0.2], "ambient": 2.0, "showSky": true, "fogDistance": 50.0 }
        }}]
    });
    std::fs::write(dir.join("cave.bscene"), old.to_string()).unwrap();

    registry.execute(&mut session, "scene.open", &json!({"path": dir.join("cave.bscene")})).unwrap();
    let lighting = registry.execute(&mut session, "scene.settings", &Value::Null).unwrap()["lighting"].as_str().unwrap().to_owned();
    assert!(lighting.ends_with(".blight") && dir.join(&lighting).is_file(), "a lighting asset beside the scene: {lighting}");
    let moved = registry.execute(&mut session, "lighting.get", &json!({"path": dir.join(&lighting)})).unwrap();
    assert_eq!(moved["lighting"]["ambient"], 2.0, "it keeps the Environment's light");
    assert_eq!(moved["lighting"]["fogDistance"], 50.0);
    let sky = bayleaf_core::StableId::parse_hex("0b1f6e3a8c2d4e5f9a7b6c5d4e3f2a11").unwrap();
    assert!(session.scene().component(sky, "environment").is_err(), "the component is gone from the scene");
    assert!(session.is_dirty(), "the scene changed, so it can be saved at the new version");

    // Settings change as one undo step; a lighting file changes every scene that names it.
    registry.execute(&mut session, "scene.settings.set", &json!({"lighting": ""})).unwrap();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(registry.execute(&mut session, "scene.settings", &Value::Null).unwrap()["lighting"], lighting.as_str());
    let mut changed = moved["lighting"].clone();
    changed["ambient"] = json!(0.5);
    registry.execute(&mut session, "lighting.set", &json!({"path": dir.join(&lighting), "lighting": changed})).unwrap();
    assert_eq!(registry.execute(&mut session, "lighting.get", &json!({"path": dir.join(&lighting)})).unwrap()["lighting"]["ambient"], 0.5);
    assert!(registry.execute(&mut session, "lighting.set", &json!({"path": dir.join("cave.bscene"), "lighting": changed})).is_err(), "only .blight files");
    assert!(registry.execute(&mut session, "scene.settings.set", &json!({"lighting": "notes.txt"})).is_err());

    // Agents only write lighting inside their roots.
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), &[dir.join("elsewhere")]).unwrap()));
    assert!(registry.execute(&mut session, "lighting.set", &json!({"path": dir.join(&lighting), "lighting": changed})).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_native_export_writes_a_workspace_that_builds_the_player_with_the_rust_scripts() {
    use crate::export::{Platform, ScriptMode};
    assert!(
        ScriptMode::Native.available_for(Platform::current()),
        "native export needs the engine's source and cargo, which a test run from the source tree has"
    );
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-native-export-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Native Game");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    // A Rust script as a crate of its own: a WebAssembly library with its own workspace, profile and
    // a dependency by a relative path.
    std::fs::create_dir_all(project.join("scripts/mover/src")).unwrap();
    std::fs::write(
        project.join("scripts/mover/Cargo.toml"),
        "[package]\nname = \"mover\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nbayleaf-script-sdk = { path = \"../../sdk\" }\nhelper = { path = \"../../../helper\" }\n\n[workspace]\n\n[profile.release]\nopt-level = \"s\"\n",
    )
    .unwrap();
    std::fs::write(project.join("scripts/mover/src/lib.rs"), "// the mover").unwrap();
    // A library of its own beside the project, which the script uses.
    std::fs::create_dir_all(base.join("helper/src")).unwrap();
    std::fs::write(base.join("helper/Cargo.toml"), "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    std::fs::write(base.join("helper/src/lib.rs"), "").unwrap();
    std::fs::write(project.join("scripts/mover.wasm"), b"\0asm\x01\0\0\0").unwrap();
    let out = base.join("out");

    let result = registry.execute(&mut session, "project.export", &json!({"folder": out, "mode": "native", "wait": false})).unwrap();
    assert_eq!(result["native"], json!(["scripts/mover.wasm"]), "the Rust script is built in");
    let build: crate::native_export::NativeBuild = serde_json::from_value(result["build"].clone()).unwrap();
    assert!(build.folder.starts_with(&project) && !build.program.exists(), "built later, in the project's build folder: {build:?}");
    let read = |path: &str| std::fs::read_to_string(build.folder.join(path)).unwrap();

    let root = read("Cargo.toml");
    assert!(root.contains("[patch.crates-io]"), "the engine's patches, which Cargo takes only from the workspace built:\n{root}");
    assert!(root.contains("script-sdk") && root.contains("\"scripts/mover\""), "{root}");
    assert!(build.folder.join("Cargo.lock").is_file(), "the engine's dependency versions");
    let main = read("player/src/main.rs");
    assert!(main.contains("PathBuf::from(\"scripts/mover.wasm\")") && main.contains("script_0::bayleaf_native()"), "{main}");
    assert!(read("player/Cargo.toml").contains("package = \"mover\""));
    let copy = read("scripts/mover/Cargo.toml");
    assert!(!copy.contains("crate-type") && !copy.contains("[workspace]") && !copy.contains("[profile"), "a plain library of the workspace:\n{copy}");
    assert!(copy.contains("bayleaf-script-sdk = { workspace = true }"), "the engine's SDK:\n{copy}");
    let helper = project.join("scripts/mover").join("../../../helper").to_string_lossy().replace('\\', "/");
    assert!(copy.contains(&helper), "relative paths still lead where they did:\n{copy}");
    assert_eq!(read("scripts/mover/src/lib.rs"), "// the mover");

    assert_cargo_reads(&build.folder);

    // The game's files are built into the program: nothing is beside it but the program itself.
    assert!(main.contains("include_bytes!") && main.contains("run_game(natives, Some(GAME))"), "{main}");
    let pack = std::fs::read(build.folder.join(crate::pack::PACK_FILE)).unwrap();
    let packed = crate::pack::unpack(&pack).unwrap();
    assert!(packed.iter().all(|(p, _)| p != "scripts/mover.wasm"), "a script built in leaves its module out");
    let out_game = build.program.parent().unwrap();
    assert!(!out_game.join(crate::pack::PACK_FILE).exists() && !out_game.join(crate::export::GAME_FOLDER).exists());

    // The game is exported as native, so its player runs it that way.
    let found = crate::export::packaged_game(&build.program, Some(&pack)).unwrap();
    let mut game = Session::default();
    registry.execute(&mut game, "project.open", &json!({"path": found})).unwrap();
    assert_eq!(crate::export::chosen_mode(&game, Platform::current()), ScriptMode::Native);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn play_message_sends_while_playing_and_refuses_what_does_not_fit() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = registry.execute(&mut session, "scene.object.create", &json!({"name": "Target"})).unwrap()["id"].clone();
    assert!(registry.execute(&mut session, "play.message", &json!({"name": "jump", "id": id})).is_err(), "only while the game plays");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.message", &json!({"name": "jump", "id": id})).unwrap();
    registry.execute(&mut session, "play.message", &json!({"name": "everyone", "value": 2.5})).unwrap();
    let long = "x".repeat(bayleaf_script::MAX_MESSAGE_NAME + 1);
    for bad in [json!({"name": ""}), json!({"name": long}), json!({"name": "jump", "id": bayleaf_core::StableId::from_u128(42)})] {
        assert!(matches!(registry.execute(&mut session, "play.message", &bad), Err(CommandError::BadParams(_))), "{bad}");
    }
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
}

/// Cargo loads the generated workspace: every member is there and every manifest reads.
fn assert_cargo_reads(folder: &std::path::Path) {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1", "--manifest-path"])
        .arg(folder.join("Cargo.toml"))
        .output()
        .unwrap();
    assert!(output.status.success(), "cargo does not read the workspace:\n{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_native_export_of_a_game_without_rust_scripts_builds_a_workspace_cargo_reads() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-native-plain-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Plain");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"mode": "native"})).unwrap();
    let notes: Vec<&str> = check["findings"].as_array().unwrap().iter().filter_map(|f| f["message"].as_str()).collect();
    assert!(notes.iter().any(|n| n.contains("no Rust script")), "it says Native gains nothing here: {notes:?}");
    let result = registry.execute(&mut session, "project.export", &json!({"folder": base.join("out"), "mode": "native", "wait": false})).unwrap();
    assert_eq!(result["native"], json!([]));
    let build: crate::native_export::NativeBuild = serde_json::from_value(result["build"].clone()).unwrap();
    assert_cargo_reads(&build.folder);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_visual_script_property_takes_inspector_options_the_host_accepts() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    registry.execute(&mut session, "graph.property.add", &json!({"name": "speed", "type": "number"})).unwrap();
    let options = json!({"label": "Top speed", "range": [0, 10], "slider": true, "group": "Motion"});
    registry.execute(&mut session, "graph.property.set", &json!({"name": "speed", "inspector": options})).unwrap();
    let kept = session.graph().unwrap().graph.property("speed").unwrap().inspector.clone();
    assert_eq!((kept.label.as_str(), kept.slider), ("Top speed", true));
    // A slider with no range is refused, and the options stay as they were.
    let refused = registry.execute(&mut session, "graph.property.set", &json!({"name": "speed", "inspector": {"slider": true}}));
    assert!(matches!(refused, Err(CommandError::BadParams(m)) if m.contains("range")));
    assert_eq!(session.graph().unwrap().graph.property("speed").unwrap().inspector, kept);
}

#[test]
fn overridable_is_set_and_read_back_by_command_for_script_properties_and_data_fields() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.property.add", json!({"name": "health", "type": "number"})).unwrap();
    let refused = run(&mut session, "graph.property.set", json!({"name": "health", "inspector": {"overridable": true}}));
    assert!(matches!(refused, Err(CommandError::BadParams(m)) if m.contains("range")), "overridable needs a range");
    run(&mut session, "graph.property.set", json!({"name": "health", "inspector": {"range": [0, 100], "overridable": true}})).unwrap();
    let graph = run(&mut session, "graph.get", Value::Null).unwrap();
    let health = graph["graph"]["properties"].as_array().unwrap().iter().find(|p| p["name"] == "health").unwrap().clone();
    assert_eq!(health["inspector"]["overridable"], json!(true), "graph.get gives it back: {health}");

    // A data shape's field takes it too, and a data file keeps a value past the range as set.
    let dir = std::env::temp_dir().join(format!("bayleaf-overridable-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let (shape_path, data_path) = (dir.join("Enemy.bshape"), dir.join("Goblin.bdata"));
    let field = |extra: Value| {
        let mut field = json!({"name": "hp", "type": "number", "default": 10.0});
        field.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"path": shape_path, "shape": {"fields": [field]}})
    };
    assert!(run(&mut session, "data.shape.set", field(json!({"overridable": true}))).is_err(), "overridable needs a range");
    run(&mut session, "data.shape.set", field(json!({"range": [0, 20], "overridable": true}))).unwrap();
    let shape = run(&mut session, "data.shape.get", json!({"path": shape_path})).unwrap();
    assert_eq!(shape["shape"]["fields"][0]["overridable"], json!(true), "data.shape.get gives it back: {shape}");
    run(&mut session, "data.set", json!({"path": data_path, "data": {"shape": shape_path}})).unwrap();
    run(&mut session, "data.field.set", json!({"path": data_path, "name": "hp", "value": 50.0})).unwrap();
    let read = run(&mut session, "data.get", json!({"path": data_path})).unwrap();
    assert_eq!(read["fields"][0]["value"], json!(50.0), "a value past the range is kept, not clamped: {read}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_prefab_opens_on_its_own_and_its_copies_follow_when_it_is_saved() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-prefab-edit-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    let first = create(&registry, &mut session, json!({"name": "Crate"}));
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": first, "path": "crate.bprefab"})).unwrap();
    let second = registry.execute(&mut session, "scene.prefab.place", &json!({"path": "crate.bprefab"})).unwrap()["id"].as_str().unwrap().to_owned();
    let second = bayleaf_core::StableId::parse_hex(&second).unwrap();
    let moved = json!({"position": [5, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    registry.execute(&mut session, "scene.component.set", &json!({"id": second, "component": "transform", "value": moved})).unwrap();
    let outer_steps = session.undo.len();

    let opened = registry.execute(&mut session, "prefab.open", &json!({"path": "crate.bprefab"})).unwrap();
    assert_eq!((opened["source"].as_str(), opened["depth"].as_u64()), (Some("crate.bprefab"), Some(1)));
    assert_eq!(session.open_prefabs(), ["crate.bprefab"]);
    let roots = session.scene().children(None).to_vec();
    assert_eq!(roots.len(), 1, "only the prefab's objects");
    assert_eq!(session.scene().get::<bayleaf_scene::components::Transform>(roots[0]).unwrap().position, [0.0; 3], "around the origin");
    assert!(session.undo.is_empty(), "its own undo history");
    create(&registry, &mut session, json!({"name": "Lid", "parent": roots[0]}));
    for (command, params) in [("play.start", json!({})), ("scene.save", json!({})), ("scene.new", json!({}))] {
        assert!(registry.execute(&mut session, command, &params).is_err(), "{command} waits until the prefab is closed");
    }
    assert!(registry.execute(&mut session, "prefab.close", &json!({})).is_err(), "unsaved changes are not dropped unasked");
    registry.execute(&mut session, "prefab.save", &json!({})).unwrap();
    registry.execute(&mut session, "prefab.close", &json!({})).unwrap();

    assert!(session.open_prefabs().is_empty());
    assert_eq!(session.undo.len(), outer_steps, "the scene's undo history waited underneath");
    let first = bayleaf_core::StableId::parse_hex(&first).unwrap();
    for copy in [first, second] {
        let names: Vec<String> = session.scene().children(Some(copy)).iter().map(|c| session.scene().name(*c).unwrap_or_default().to_owned()).collect();
        assert_eq!(names, ["Lid"], "every copy follows the saved prefab");
    }
    assert_eq!(session.scene().get::<bayleaf_scene::components::Transform>(second).unwrap().position[0], 5.0, "a copy keeps its own transform");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_smooth_sprites_edge_shows_its_own_pixels_not_the_images_other_side() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-sprite-edge-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Edges");
    registry.execute(&mut session, "project.new", &json!({"path": project, "start": "2d"})).unwrap();
    // Red on the left, blue on the right: read smooth at its left edge, a repeating image would
    // take in the blue from its other side.
    bayleaf_render::Image { width: 2, height: 1, pixels: vec![255, 0, 0, 255, 0, 0, 255, 255] }.write_png(&project.join("halves.png")).unwrap();
    registry.execute(&mut session, "scene.new", &json!({})).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {
            "transform": {"position": [0, 0, 10], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "camera": {"projection": "orthographic", "fov": 60, "size": 2, "near": 0.1, "far": 100}}}),
    );
    create(&registry, &mut session, json!({"name": "Halves", "components": {"sprite": {"color": [1, 1, 1, 1], "size": [2, 2], "image": "halves.png"}}}));
    let png = base.join("edge.png");
    if registry.execute(&mut session, "scene.render", &json!({"path": png, "width": 64, "height": 64})).is_err() {
        return; // no GPU here
    }
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    let at = |x: usize, y: usize| {
        let i = (y * image.width as usize + x) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    // The sprite spans the middle half of the picture; its first column of pixels.
    let (middle, left_edge) = (at(32, 32), at(16, 32));
    assert!(middle[0] > 100 && middle[2] > 100, "the two halves meet smoothly in the middle: {middle:?}");
    assert!(left_edge[0] > 200 && left_edge[2] < 40, "the left edge is the image's own red: {left_edge:?}");
    std::fs::remove_dir_all(&base).ok();
}

/// A cel-shaded material made only through commands, as an agent would: the main light's angle
/// through a Value to Color with three hard bands, its stops set by `graph.node.set`.
#[test]
fn a_value_to_color_made_by_commands_bands_a_rendered_sphere_in_its_stops_colours() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-ramp-commands-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Toon");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
    let starter = u64::from(session.graph().unwrap().graph.nodes[0].id);
    registry.execute(&mut session, "graph.node.remove", &json!({"node": starter})).unwrap();
    let out = node(&registry, &mut session, "customLighting");
    let light = node(&registry, &mut session, "mainLight");
    let normal = node(&registry, &mut session, "normal");
    let dot = node(&registry, &mut session, "dot");
    let ramp = node(&registry, &mut session, "valueToColor");
    let stops = json!([
        {"position": 0.0, "color": [1, 0, 0, 1]},
        {"position": 0.4, "color": [0, 1, 0, 1]},
        {"position": 0.8, "color": [0, 0, 1, 1]},
    ]);
    registry.execute(&mut session, "graph.node.set", &json!({"node": ramp, "name": "stops", "value": stops})).unwrap();
    registry.execute(&mut session, "graph.node.set", &json!({"node": ramp, "name": "interpolation", "value": "Constant"})).unwrap();
    let too_many = vec![json!({"position": 0.5, "color": [1, 1, 1, 1]}); bayleaf_graph::MAX_STOPS + 1];
    assert!(registry.execute(&mut session, "graph.node.set", &json!({"node": ramp, "name": "stops", "value": too_many})).is_err());
    for (from, from_pin, to, to_pin) in
        [(normal, "normal", dot, "a"), (light, "direction", dot, "b"), (dot, "result", ramp, "value"), (ramp, "color", out, "color")]
    {
        registry.execute(&mut session, "graph.link.add", &pins(from, from_pin, to, to_pin)).unwrap();
    }
    let got = registry.execute(&mut session, "graph.get", &Value::Null).unwrap();
    assert!(got["problems"].as_array().unwrap().is_empty(), "{}", got["problems"]);
    registry.execute(&mut session, "graph.save", &json!({"path": project.join("toon.bmaterial")})).unwrap();

    registry.execute(&mut session, "scene.new", &json!({})).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {
            "transform": {"position": [0, 0, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "camera": {"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100}}}),
    );
    create(
        &registry,
        &mut session,
        json!({"name": "Sun", "components": {
            "transform": {"position": [0, 0, 0], "rotation": [0, -60, 0], "scale": [1, 1, 1]},
            "directionalLight": {"color": [1, 1, 1], "intensity": 2}}}),
    );
    create(
        &registry,
        &mut session,
        json!({"name": "Ball", "components": {"mesh": {"model": "shapes/Sphere.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "toon.bmaterial"}}}),
    );
    let png = base.join("toon.png");
    if registry.execute(&mut session, "scene.render", &json!({"path": png, "width": 96, "height": 96})).is_err() {
        return; // no GPU here
    }
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    let at = |x: usize| {
        let i = (48 * image.width as usize + x) * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    // Across the sphere's middle (its edge left out, where it blends with the background), each
    // pixel is one of the three colours, and all three show.
    let background = at(0);
    let on: Vec<usize> = (0..96).filter(|x| at(*x) != background).collect();
    let inside = (on[0] + 2)..=(on[on.len() - 1] - 2);
    let primary = |p: [u8; 3]| (0..3).find(|c| p[*c] > 150 && (0..3).filter(|o| o != c).all(|o| p[o] < 40));
    let bands: std::collections::BTreeSet<usize> = inside.clone().filter_map(|x| primary(at(x))).collect();
    assert!(inside.clone().all(|x| primary(at(x)).is_some()), "only the stops' colours: {:?}", inside.map(at).collect::<Vec<_>>());
    assert_eq!(bands.len(), 3, "three bands: {bands:?}");
    std::fs::remove_dir_all(&base).ok();
}

/// Lays a red band over the top half of every picture, as an interface would.
struct Banner;

impl crate::InterfacePainter for Banner {
    fn screen(&mut self, _: &mut Session, width: u32, height: u32, _: &[(String, bayleaf_render::Image)]) -> Option<Vec<u8>> {
        let mut layer = vec![0; (width * height * 4) as usize];
        for pixel in layer.as_chunks_mut::<4>().0.iter_mut().take((width * height / 2) as usize) {
            pixel.copy_from_slice(&[255, 0, 0, 255]);
        }
        Some(layer)
    }

    fn world(&mut self, _: &mut Session, _: &bayleaf_render::CameraView, _: &[(String, bayleaf_render::Image)]) -> Vec<bayleaf_render::DrawItem> {
        Vec::new()
    }
}

#[test]
fn scene_reflections_are_a_project_setting_and_a_picture_says_when_they_are_off() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-scene-reflections-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let read = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert!(crate::project_cmds::settings_of(&session).graphics.scene_reflections, "on in a new project");
    // Their pictures' size: one of the sizes on offer, kept in the file.
    assert!(read["settings"]["graphics"].get("sceneReflectionSize").is_none(), "the size it starts with is not written: {read}");
    for size in [0, 300, 2048] {
        let mut settings = read["settings"].clone();
        settings["graphics"]["sceneReflectionSize"] = json!(size);
        assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).is_err(), "{size} is refused");
    }
    let mut sharper = read["settings"].clone();
    sharper["graphics"]["sceneReflectionSize"] = json!(1024);
    registry.execute(&mut session, "project.settings.set", &json!({"settings": sharper})).unwrap();
    let mut reopened = Session::default();
    registry.execute(&mut reopened, "project.open", &json!({"path": dir})).unwrap();
    assert_eq!(crate::project_cmds::settings_of(&reopened).graphics.scene_reflection_size, 1024, "kept in the project file");
    create(
        &registry,
        &mut session,
        json!({"name": "Mirror", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0}}}),
    );
    let off = |warnings: &Value| warnings.as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Scene Reflections are off"));
    let picture = dir.join("picture.png");
    let Ok(on) = registry.execute(&mut session, "scene.render", &json!({"path": picture, "width": 32, "height": 32})) else {
        std::fs::remove_dir_all(&dir).ok();
        return; // no GPU here
    };
    assert!(!off(&on["warnings"]), "{on}");
    let mut settings = read["settings"].clone();
    settings["graphics"]["sceneReflections"] = json!(false);
    registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).unwrap();
    assert!(!crate::project_cmds::settings_of(&session).graphics.scene_reflections);
    let written = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(written["settings"]["graphics"]["sceneReflections"], false, "{written}");
    let turned_off = registry.execute(&mut session, "scene.render", &json!({"path": picture, "width": 32, "height": 32})).unwrap();
    assert!(off(&turned_off["warnings"]), "{turned_off}");
    // A fresh session that opens the project reads it back from the file.
    let mut other = Session::default();
    registry.execute(&mut other, "project.open", &json!({"path": dir})).unwrap();
    assert!(!crate::project_cmds::settings_of(&other).graphics.scene_reflections, "kept in the project file");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn object_reflections_are_a_project_setting_and_a_picture_names_the_shiny_objects_left_out() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-object-reflections-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let read = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert!(crate::project_cmds::settings_of(&session).graphics.object_reflections, "on in a new project");
    assert!(read["settings"]["graphics"].get("objectReflectionSize").is_none(), "the size it starts with is not written: {read}");
    for size in [0, 64, 1024] {
        let mut settings = read["settings"].clone();
        settings["graphics"]["objectReflectionSize"] = json!(size);
        assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).is_err(), "{size} is refused");
    }
    // A mirror cube beside a red cube, and a shiny floor too large to be pictured from its middle.
    let shape = |name: &str, color: [f32; 4], metallic: f32, roughness: f32, position: [f32; 3], scale: [f32; 3]| {
        json!({"name": name, "components": {
            "mesh": {"model": "shapes/Cube.glb", "color": color, "metallic": metallic, "roughness": roughness},
            "transform": {"position": position, "rotation": [0, 0, 0], "scale": scale},
        }})
    };
    create(&registry, &mut session, shape("Mirror", [1.0, 1.0, 1.0, 1.0], 1.0, 0.0, [0.0, 0.5, 0.0], [1.0, 1.0, 1.0]));
    create(&registry, &mut session, shape("Red", [1.0, 0.0, 0.0, 1.0], 0.0, 0.9, [2.0, 0.5, -1.2], [1.0, 1.0, 1.0]));
    create(&registry, &mut session, shape("Polished Floor", [0.5, 0.5, 0.5, 1.0], 0.0, 0.1, [0.0, -0.05, 0.0], [20.0, 0.1, 20.0]));
    let camera = create(
        &registry,
        &mut session,
        json!({"name": "Viewer", "components": {"camera": {"far": 500.0, "fov": 40.0, "near": 0.1, "pixelsPerUnit": 0.0, "projection": "perspective", "size": 5.0}, "transform": {"position": [3.0, 1.0, 3.0], "rotation": [-7.0, 40.0, 0.0], "scale": [1, 1, 1]}}}),
    );
    let picture = dir.join("picture.png");
    let render = |session: &mut Session| registry.execute(session, "scene.render", &json!({"path": picture, "width": 64, "height": 64, "camera": camera}));
    let Ok(on) = render(&mut session) else {
        std::fs::remove_dir_all(&dir).ok();
        return; // no GPU here
    };
    let named = |said: &Value, name: &str| said["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(name));
    assert!(named(&on, "Polished Floor") && named(&on, "too large"), "the floor keeps Scene Reflections, and it says why: {on}");
    assert!(!named(&on, "Mirror ("), "the mirror reflects pictures of its own: {on}");
    let with = std::fs::read(&picture).unwrap();
    let mut settings = read["settings"].clone();
    settings["graphics"]["objectReflections"] = json!(false);
    settings["graphics"]["objectReflectionSize"] = json!(128);
    registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).unwrap();
    let written = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(written["settings"]["graphics"]["objectReflections"], false, "{written}");
    let off = render(&mut session).unwrap();
    assert!(!named(&off, "Polished Floor"), "turned off, no object is said to be left out: {off}");
    assert!(std::fs::read(&picture).unwrap() != with, "the mirror shows another reflection without them");
    // A fresh session that opens the project reads them back from the file.
    let mut other = Session::default();
    registry.execute(&mut other, "project.open", &json!({"path": dir})).unwrap();
    let graphics = crate::project_cmds::settings_of(&other).graphics;
    assert!(!graphics.object_reflections && graphics.object_reflection_size == 128, "kept in the project file");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_rendered_picture_shows_the_particles_of_its_moment_and_the_interfaces() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-render-moment-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).unwrap();
    let emitter = create(&registry, &mut session, json!({"name": "Sparks"}));
    registry.execute(&mut session, "scene.component.add", &json!({"id": emitter, "component": "particleEmitter"})).unwrap();
    let render = |session: &mut Session, name: &str, extra: Value| {
        let mut params = json!({"path": base.join(name), "width": 64, "height": 64});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let result = registry.execute(session, "scene.render", &params).ok()?;
        Some((bayleaf_render::assets::load_image(&base.join(name)).unwrap(), result))
    };
    let Some((start, result)) = render(&mut session, "start.png", json!({})) else {
        return; // no GPU here
    };
    assert_eq!(result["time"], 0.0, "out of play mode a picture shows the start");
    let (later, result) = render(&mut session, "later.png", json!({"time": 1.5})).unwrap();
    assert_eq!(result["time"], 1.5);
    assert!(start.rgba != later.rgba, "a second and a half in, the emitter has sent out particles");

    // An interface is left out, and the picture says so, unless the program can paint it.
    let menu = json!({"layout": "menu.bui", "visible": true, "order": 0});
    create(&registry, &mut session, json!({"name": "Menu", "components": {"interface": menu}}));
    let (_, result) = render(&mut session, "plain.png", json!({})).unwrap();
    assert!(result["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("interfaces")), "{result}");
    session.set_interface_painter(Box::new(Banner));
    let (banner, result) = render(&mut session, "banner.png", json!({})).unwrap();
    assert!(!result["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("interfaces")), "{result}");
    let at = |x: usize, y: usize| &banner.rgba[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3];
    assert_eq!(at(10, 5), [255, 0, 0], "the interface is over the top half");
    assert_ne!(at(10, 60), [255, 0, 0], "and only there");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn scripts_and_agents_change_the_lighting_while_playing_and_stop_takes_it_back() {
    // Each step: the sky's colour doubled into the ambient light (once in range, once not).
    let relight = wat::parse_str(
        r#"(module
            (import "bayleaf" "lighting_get" (func $get (param i32 i32 i32) (result i32)))
            (import "bayleaf" "lighting_set" (func $set (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "ambientskyColor")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
                (drop (call $get (i32.const 7) (i32.const 8) (i32.const 64)))
                (f32.store (i32.const 64) (f32.mul (f32.load (i32.const 72)) (f32.const 2)))
                (drop (call $set (i32.const 0) (i32.const 7) (i32.const 64)))
                (f32.store (i32.const 64) (f32.const 9))
                (drop (call $set (i32.const 0) (i32.const 7) (i32.const 64)))))"#,
    )
    .unwrap();
    let (registry, mut session, _, dir) = scripted_scene("lighting", &relight);
    assert!(registry.execute(&mut session, "play.lighting", &json!({})).is_err(), "only while playing");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let before = registry.execute(&mut session, "play.lighting", &json!({})).unwrap()["lighting"].clone();
    assert!(session.play_lighting().is_none(), "reading changes nothing");
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 1})).unwrap();
    let after = registry.execute(&mut session, "play.lighting", &json!({})).unwrap()["lighting"].clone();
    let sky_blue = before["skyColor"][2].as_f64().unwrap();
    assert!((after["ambient"].as_f64().unwrap() - 2.0 * sky_blue).abs() < 1e-5, "the script set the ambient light: {after}");
    assert!(session.console().iter().any(|l| l.text.contains("could not set the lighting's ambient")), "out of range is refused and said");
    assert_eq!(session.play_lighting().unwrap().ambient as f64, after["ambient"].as_f64().unwrap(), "the views draw it");

    let set = registry.execute(&mut session, "play.lighting", &json!({"skyColor": [0, 0, 1], "sun": true})).unwrap();
    assert_eq!(set["lighting"]["skyColor"], json!([0.0, 0.0, 1.0]));
    assert_eq!(set["lighting"]["sun"], true);
    let refused = registry.execute(&mut session, "play.lighting", &json!({"sunIntensity": 500})).unwrap_err();
    assert!(refused.to_string().contains("sun.intensity"), "{refused}");
    assert_eq!(session.play_lighting().unwrap().sun.intensity, set["lighting"]["sunIntensity"].as_f64().unwrap() as f32, "a refused change changes nothing");

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(session.play_lighting().is_none(), "stop puts the scene's own lighting back");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn noise_has_no_seams_between_its_cells() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-noise-seams-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Seams");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    // Stripes bent by noise: the bend turns a small step in the noise into a plain edge.
    let material = json!({
        "format": "bayleaf.graph", "version": 12, "domain": "material", "comments": [], "properties": [],
        "nodes": [
            {"id": 1, "kind": "output", "position": [600, 0], "values": {"baseColor": [0, 0, 0]}},
            {"id": 2, "kind": "position", "position": [0, 0]},
            {"id": 3, "kind": "waves", "position": [200, 0], "values": {"scale": 0.08, "distortion": 2.0}},
            {"id": 4, "kind": "multiply", "position": [400, 0], "values": {"b": 0.6}},
            {"id": 5, "kind": "add", "position": [500, 0], "values": {"b": 0.2}}
        ],
        "links": [
            {"from": {"node": 2, "pin": "position"}, "to": {"node": 3, "pin": "position"}},
            {"from": {"node": 3, "pin": "value"}, "to": {"node": 4, "pin": "a"}},
            {"from": {"node": 4, "pin": "result"}, "to": {"node": 5, "pin": "a"}},
            {"from": {"node": 5, "pin": "result"}, "to": {"node": 1, "pin": "emissive"}}
        ]
    });
    std::fs::write(project.join("noise.bmaterial"), material.to_string()).unwrap();
    registry.execute(&mut session, "scene.new", &json!({})).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {
            "transform": {"position": [0, 0, 10], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "camera": {"projection": "orthographic", "fov": 60, "size": 30, "near": 0.1, "far": 100}}}),
    );
    create(
        &registry,
        &mut session,
        json!({"name": "Wall", "components": {
            "transform": {"position": [0, 0, 0], "rotation": [90, 0, 0], "scale": [200, 1, 200]},
            "mesh": {"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "material": "noise.bmaterial"}}}),
    );
    let png = base.join("noise.png");
    if registry.execute(&mut session, "scene.render", &json!({"path": png, "width": 512, "height": 512})).is_err() {
        return; // no GPU here
    }
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    let green = |x: usize, y: usize| i32::from(image.rgba[(y * image.width as usize + x) * 4 + 1]);
    // A seam is a step far steeper than the steps on either side of it; smooth stripes change
    // their steepness gradually.
    let (width, height) = (image.width as usize, image.height as usize);
    let mut seams = 0;
    for y in 0..height {
        for x in 2..width - 1 {
            let step = |x: usize| (green(x, y) - green(x - 1, y)).abs();
            if step(x) > 3 * step(x - 1).max(step(x + 1)) + 8 {
                seams += 1;
            }
        }
    }
    for x in 0..width {
        for y in 2..height - 1 {
            let step = |y: usize| (green(x, y) - green(x, y - 1)).abs();
            if step(y) > 3 * step(y - 1).max(step(y + 1)) + 8 {
                seams += 1;
            }
        }
    }
    let row: Vec<i32> = (0..width).map(|x| green(x, height / 2)).collect();
    let spread = row.iter().max().unwrap() - row.iter().min().unwrap();
    assert!(spread > 20, "the stripes show: {spread}");
    assert!(seams < 20, "{seams} steps stand out from the steps beside them, as at the edges of the noise's cells");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_meshs_shading_changes_how_light_falls_on_a_shape() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.new", &json!({})).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {
            "transform": {"position": [0, 0, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "camera": {"projection": "perspective", "fov": 40, "size": 1, "near": 0.1, "far": 100}}}),
    );
    create(
        &registry,
        &mut session,
        json!({"name": "Sun", "components": {"directionalLight": {"color": [1, 1, 1], "intensity": 3, "shadows": false},
        "transform": {"position": [0, 0, 0], "rotation": [-10, 70, 0], "scale": [1, 1, 1]}}}),
    );
    let shape = create(
        &registry,
        &mut session,
        json!({"name": "Shape", "components": {"mesh": {"model": "shapes/Sphere.glb", "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.6}}}),
    );
    let base = std::env::temp_dir().join(format!("bayleaf-shading-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let render = |session: &mut Session, shape_name: &str, shading: &str| {
        let mesh = json!({"model": format!("shapes/{shape_name}.glb"), "color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.6, "shading": shading});
        registry.execute(session, "scene.component.set", &json!({"id": shape, "component": "mesh", "value": mesh})).unwrap();
        let png = base.join(format!("{shape_name}-{shading}.png"));
        registry.execute(session, "scene.render", &json!({"path": png, "width": 96, "height": 96})).ok()?;
        Some(bayleaf_render::assets::load_image(&png).unwrap().rgba)
    };
    let Some(round) = render(&mut session, "Sphere", "asMade") else { return }; // no GPU here
    let faceted = render(&mut session, "Sphere", "flat").unwrap();
    let boxy = render(&mut session, "Cube", "asMade").unwrap();
    let rounded = render(&mut session, "Cube", "smooth").unwrap();
    let differing = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert!(differing(&round, &faceted) > 100, "a flat sphere shows its faces");
    assert!(differing(&boxy, &rounded) > 100, "a smooth cube's light passes round its edges");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_scenes_post_processing_asset_changes_its_render_as_far_as_the_project_allows() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-post-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Looks");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let made = registry.execute(&mut session, "asset.create", &json!({"kind": "postProcessing", "folder": project, "name": "grey"})).unwrap();
    let path = made["path"].as_str().unwrap().to_owned();
    let mut post = registry.execute(&mut session, "post.get", &json!({"path": path})).unwrap()["post"].clone();
    post["color"] = json!({"enabled": true, "contrast": 1.0, "saturation": 0.0});
    post["toneMapping"]["enabled"] = json!(false);
    registry.execute(&mut session, "post.set", &json!({"path": path, "post": post})).unwrap();
    let mut bad = post.clone();
    bad["vignette"]["strength"] = json!(3.0);
    assert!(registry.execute(&mut session, "post.set", &json!({"path": path, "post": bad})).is_err(), "out of range");
    create(
        &registry,
        &mut session,
        json!({"name": "Red", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [0.9, 0.1, 0.1, 1], "metallic": 0, "roughness": 0.5}}}),
    );

    let centre = |session: &mut Session, name: &str| -> Option<[u8; 4]> {
        let png = base.join(name);
        registry.execute(session, "scene.render", &json!({"path": png, "width": 32, "height": 32})).ok()?;
        let image = bayleaf_render::assets::load_image(&png).ok()?;
        let at = (16 * image.width as usize + 16) * 4;
        Some([image.rgba[at], image.rgba[at + 1], image.rgba[at + 2], 255])
    };
    let Some(plain) = centre(&mut session, "plain.png") else { return }; // no GPU here
    assert!(plain[0] > plain[1] + 40, "red as drawn: {plain:?}");
    registry.execute(&mut session, "scene.settings.set", &json!({"postProcessing": "grey.bpost"})).unwrap();
    let grey = centre(&mut session, "grey.png").unwrap();
    assert!(grey[0].abs_diff(grey[1]) < 8, "the scene's post-processing takes the colour out: {grey:?}");

    // A colour lookup image that swaps red and blue: 8 squares of 8 by 8.
    let steps = 8u32;
    let mut pixels = Vec::new();
    for g in 0..steps {
        for b in 0..steps {
            for r in 0..steps {
                let level = |v: u32| (v * 255 / (steps - 1)) as u8;
                pixels.extend_from_slice(&[level(b), level(g), level(r), 255]);
            }
        }
    }
    bayleaf_render::Image { width: steps * steps, height: steps, pixels }.write_png(&project.join("swap.png")).unwrap();
    let mut swapped = post.clone();
    swapped["color"] = json!({"enabled": true, "contrast": 1.0, "saturation": 1.0, "lookup": "swap.png", "lookupStrength": 1.0});
    let set = registry.execute(&mut session, "post.set", &json!({"path": path, "post": swapped})).unwrap();
    assert!(set["warnings"].as_array().unwrap().is_empty(), "{set}");
    let blue = centre(&mut session, "swapped.png").unwrap();
    assert!(blue[2] > blue[0] + 40, "the lookup turns the red cube blue: {blue:?}");
    // An image of another size is refused, and one not there yet is only a warning.
    bayleaf_render::Image { width: 10, height: 10, pixels: vec![255; 400] }.write_png(&project.join("square.png")).unwrap();
    let mut wrong = swapped.clone();
    wrong["color"]["lookup"] = json!("square.png");
    let refused = registry.execute(&mut session, "post.set", &json!({"path": path, "post": wrong})).unwrap_err();
    assert!(refused.to_string().contains("10 by 10"), "{refused}");
    wrong["color"]["lookup"] = json!("later.png");
    let later = registry.execute(&mut session, "post.set", &json!({"path": path, "post": wrong})).unwrap();
    assert!(!later["warnings"].as_array().unwrap().is_empty(), "{later}");
    // A neutral lookup changes nothing, and is not written over an image already there.
    let neutral = registry.execute(&mut session, "post.lookup.neutral", &json!({"path": "neutral.png", "steps": 8})).unwrap();
    let mut kept = post.clone();
    kept["color"] = json!({"enabled": true, "contrast": 1.0, "saturation": 1.0, "lookup": neutral["relative"], "lookupStrength": 1.0});
    registry.execute(&mut session, "post.set", &json!({"path": path, "post": kept})).unwrap();
    let same = centre(&mut session, "neutral-render.png").unwrap();
    assert!((0..3).all(|c| same[c].abs_diff(plain[c]) < 8), "a neutral lookup keeps the colour: {same:?} against {plain:?}");
    assert!(registry.execute(&mut session, "post.lookup.neutral", &json!({"path": "swap.png"})).is_err(), "not over an image");
    registry.execute(&mut session, "post.set", &json!({"path": path, "post": post})).unwrap();

    // A project that does not allow colour adjustment shows the colour again.
    let mut settings = registry.execute(&mut session, "project.settings", &Value::Null).unwrap()["settings"].clone();
    settings["graphics"]["effects"] = json!({"color": false});
    registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).unwrap();
    let allowed = centre(&mut session, "allowed.png").unwrap();
    assert!(allowed[0] > allowed[1] + 40, "colour adjustment is not allowed: {allowed:?}");

    // Agents read and write post-processing assets only inside their folders.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&project), std::slice::from_ref(&project)).unwrap()));
    assert!(registry.execute(&mut session, "post.get", &json!({"path": base.join("elsewhere.bpost")})).is_err());
    assert!(registry.execute(&mut session, "post.lookup.neutral", &json!({"path": base.join("elsewhere.png")})).is_err(), "a lookup outside is refused");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn particles_play_with_the_game_and_scripts_burst_them() {
    // A script that bursts 40 particles from its own object when it starts.
    let burster = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "particles_burst" (func $burst (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_start") (drop (call $burst (call $me) (i32.const 40)))))"#,
    )
    .unwrap();
    let (registry, mut session, id, dir) = scripted_scene("particles", &burster);
    let emitter = json!({"playing": false, "rate": 0, "lifetime": [5, 5]});
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    registry.execute(&mut session, "scene.component.add", &json!({"id": object, "component": "particleEmitter"})).unwrap();
    let mut value = session.scene().component(object, "particleEmitter").unwrap();
    for (key, v) in emitter.as_object().unwrap() {
        value[key] = v.clone();
    }
    registry.execute(&mut session, "scene.component.set", &json!({"id": object, "component": "particleEmitter", "value": value})).unwrap();
    let rising = create(
        &registry,
        &mut session,
        json!({"name": "Fountain", "components": {"particleEmitter": serde_json::to_value(bayleaf_scene::components::ParticleEmitter::default()).unwrap()}}),
    );

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0 / 60.0, "steps": 60})).unwrap();
    let particles = session.particles().unwrap();
    assert_eq!(particles.count(Some(object)), 40, "the script's burst, from an emitter that is not playing");
    let fountain = bayleaf_core::StableId::parse_hex(&rising).unwrap();
    assert!(particles.count(Some(fountain)) > 0, "a playing emitter emits with the game");
    let status = registry.execute(&mut session, "play.status", &Value::Null).unwrap();
    assert!(status["particles"].as_u64().unwrap() >= 40);
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(session.particles().is_none(), "stopping takes them away");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn commands_and_scripts_see_a_child_where_it_is_in_the_world_under_a_moved_and_turned_parent() {
    // Eye is 2 ahead of Rig (its -Z); Rig stands at x 10, turned a quarter round Y, so ahead is -X.
    // Eye's script puts Marker where Eye is in the world, one unit further along Eye's forward.
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
            (import "bayleaf" "world_transform_of" (func $world (param i32 i32) (result i32)))
            (import "bayleaf" "world_axes_of" (func $axes (param i32 i32) (result i32)))
            (import "bayleaf" "world_place_of" (func $place (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 200) "Marker")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param $dt f32)
              (drop (call $world (call $me) (i32.const 0)))
              (drop (call $axes (call $me) (i32.const 64)))
              ;; Position plus forward (bytes 88..100), then the rotation as it is.
              (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (f32.load (i32.const 88))))
              (f32.store (i32.const 4) (f32.add (f32.load (i32.const 4)) (f32.load (i32.const 92))))
              (f32.store (i32.const 8) (f32.add (f32.load (i32.const 8)) (f32.load (i32.const 96))))
              (drop (call $place (call $find (i32.const 200) (i32.const 6)) (i32.const 0)))))"#,
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-play-world-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("aim.wasm"), module).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let at = |position: [f64; 3], rotation: [f64; 3]| json!({"position": position, "rotation": rotation, "scale": [1, 1, 1]});
    let rig = create(&registry, &mut session, json!({"name": "Rig", "components": {"transform": at([10.0, 0.0, 0.0], [0.0, 90.0, 0.0])}}));
    let eye = create(
        &registry,
        &mut session,
        json!({"name": "Eye", "parent": rig, "components": {"transform": at([0.0, 1.5, -2.0], [0.0; 3]), "scripts": [{"module": "aim.wasm"}]}}),
    );
    let marker = create(&registry, &mut session, json!({"name": "Marker"}));
    let near = |found: &Value, expected: [f64; 3]| {
        let found: Vec<f64> = found.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-4)
    };
    let seen = registry.execute(&mut session, "scene.object.inspect", &json!({"id": eye})).unwrap();
    assert!(near(&seen["world"]["position"], [8.0, 1.5, 0.0]), "the parent's turn and place carry the child: {seen}");
    assert!(near(&seen["world"]["rotation"], [0.0, 90.0, 0.0]), "{seen}");
    assert!(near(&seen["world"]["forward"], [-1.0, 0.0, 0.0]), "{seen}");
    assert!(near(&seen["world"]["right"], [0.0, 0.0, -1.0]), "{seen}");

    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("world.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02, "steps": 1})).unwrap();
    let placed = registry.execute(&mut session, "scene.object.inspect", &json!({"id": marker})).unwrap();
    assert!(near(&placed["world"]["position"], [7.0, 1.5, 0.0]), "one ahead of Eye in the world: {placed}");
    assert!(near(&placed["world"]["rotation"], [0.0, 90.0, 0.0]), "turned as Eye is: {placed}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_profiler_records_each_step_by_part_while_asked() {
    let (registry, mut session, _, dir) = scripted_scene("profile", &spinner_wasm());
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02, "steps": 5})).unwrap();
    assert!(session.profiler().frames().is_empty(), "nothing is kept unless it records");

    registry.execute(&mut session, "profile.start", &json!({})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02, "steps": 10})).unwrap();
    let read = registry.execute(&mut session, "profile.frames", &json!({"last": 4})).unwrap();
    assert_eq!(read["frames"].as_array().unwrap().len(), 4, "the last frames asked for");
    let frame = &read["frames"][0];
    assert!(frame["step"].as_f64().unwrap() >= frame["scripts"].as_f64().unwrap(), "the step holds its parts: {frame}");
    let scripts: Vec<&str> = frame["byScript"].as_array().unwrap().iter().filter_map(|s| s[0].as_str()).collect();
    assert_eq!(scripts, ["Spin"], "each script by name");

    registry.execute(&mut session, "profile.stop", &json!({})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02, "steps": 5})).unwrap();
    assert_eq!(session.profiler().frames().len(), 10, "stopped, it keeps what it had and adds nothing");
    registry.execute(&mut session, "profile.clear", &json!({})).unwrap();
    assert!(session.profiler().frames().is_empty());
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// A one-triangle glTF model naming `tri.bin` and an image in `tex/`, both beside it.
fn write_gltf_with_files(dir: &std::path::Path) {
    let mut bin: Vec<u8> = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]].iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend([0u8, 0, 1, 0, 2, 0, 0, 0]);
    std::fs::write(dir.join("tri.bin"), &bin).unwrap();
    std::fs::create_dir_all(dir.join("tex")).unwrap();
    std::fs::write(dir.join("tex/logo.png"), include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": "tri.bin", "byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, -1], "max": [1, 0, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "images": [{"uri": "tex/logo.png"}]
    });
    std::fs::write(dir.join("tri.gltf"), gltf.to_string()).unwrap();
}

/// A short silent WAV file.
fn wav_bytes() -> Vec<u8> {
    let samples = 800u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + samples * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((samples * 2).to_le_bytes());
    b.extend(vec![0u8; samples as usize * 2]);
    b
}

/// Every file under `dir`, relative to it, sorted.
fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path.strip_prefix(dir).unwrap().to_path_buf());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn files_brought_in_are_checked_copied_with_their_settings_and_placed() {
    use bayleaf_core::StableId;
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-import-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let (project, outside) = (base.join("Game"), base.join("outside"));
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("logo.png"), include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
    std::fs::write(outside.join("broken.png"), b"not an image").unwrap();
    std::fs::write(outside.join("crate.obj"), b"v 0 0 0").unwrap();
    std::fs::write(outside.join("crate.fbx"), b"Kaydara FBX Binary").unwrap();
    std::fs::write(outside.join("crate.dae"), b"<COLLADA/>").unwrap();
    // A model with its material library and image beside it.
    std::fs::write(outside.join("box.obj"), "mtllib box.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Lit\nf 1 2 3\n").unwrap();
    std::fs::write(outside.join("box.mtl"), "newmtl Lit\nKd 1 1 1\nmap_Kd logo.png\n").unwrap();
    std::fs::write(outside.join("tone.wav"), wav_bytes()).unwrap();
    write_gltf_with_files(&outside);
    let before = files_under(&project.join("assets"));

    // One unreadable file stops the whole import, and nothing is left behind.
    let broken = registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("logo.png"), outside.join("broken.png")], "folder": "assets"}));
    assert!(broken.unwrap_err().to_string().contains("broken.png"));
    let obj = registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("crate.obj")], "folder": "assets"})).unwrap_err().to_string();
    assert!(obj.contains("crate.obj"), "an OBJ with nothing to draw is refused: {obj}");
    let fbx = registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("crate.fbx")], "folder": "assets"})).unwrap_err().to_string();
    assert!(fbx.contains("crate.fbx"), "a cut FBX file is refused: {fbx}");
    let dae = registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("crate.dae")], "folder": "assets"})).unwrap_err().to_string();
    assert!(dae.contains("glTF"), "a model not read says what to bring instead: {dae}");
    assert_eq!(files_under(&project.join("assets")), before);

    let files = [outside.join("logo.png"), outside.join("tri.gltf"), outside.join("tone.wav"), outside.join("box.obj")];
    let done = registry.execute(&mut session, "asset.import", &json!({"files": files, "folder": "assets"})).unwrap();
    let paths: Vec<&str> = done["imported"].as_array().unwrap().iter().map(|i| i["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["assets/logo.png", "assets/tri/tri.gltf", "assets/tone.wav", "assets/box/box.obj"]);
    for file in
        ["assets/logo.png.bimport", "assets/tri/tri.bin", "assets/tri/tex/logo.png", "assets/tri/tri.gltf.bimport", "assets/box/box.mtl", "assets/box/logo.png"]
    {
        assert!(project.join(file).is_file(), "{file} came in");
    }
    assert!(project.join("assets/tone.wav.bimport").is_file(), "sounds get settings too: streamed or loaded");
    // A WAV can be played from its file; a file that is not a sound cannot.
    registry.execute(&mut session, "asset.importSettings.set", &json!({"path": "assets/tone.wav", "settings": {"sound": {"stream": true}}})).unwrap();
    let got = registry.execute(&mut session, "asset.importSettings.get", &json!({"path": "assets/tone.wav"})).unwrap();
    assert_eq!(got["settings"]["sound"]["stream"], true);
    #[cfg(feature = "audio")]
    {
        std::fs::write(project.join("assets/fake.ogg"), b"OggS but not really").unwrap();
        let fake = registry.execute(&mut session, "asset.importSettings.set", &json!({"path": "assets/fake.ogg", "settings": {"sound": {"stream": true}}}));
        assert!(fake.unwrap_err().to_string().contains("loaded whole"));
    }
    assert_eq!(
        bayleaf_render::assets::import::SOUND_EXTENSIONS,
        bayleaf_scene::components::SOUND_EXTENSIONS,
        "import settings and the Audio Source take the same sounds"
    );
    let again = registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("logo.png")], "folder": "assets"})).unwrap();
    assert_ne!(again["imported"][0]["path"], "assets/logo.png", "a name already taken is not written over");
    let listed = registry.execute(&mut session, "asset.list", &json!({"path": "assets", "recursive": true})).unwrap();
    assert!(!listed.to_string().contains(".bimport"), "settings belong to their file: {listed}");

    // Settings: only the file's own kind, checked, saved beside it.
    let model = "assets/tri/tri.gltf";
    registry.execute(&mut session, "asset.importSettings.set", &json!({"path": model, "settings": {"model": {"scale": 2.0}}})).unwrap();
    let got = registry.execute(&mut session, "asset.importSettings.get", &json!({"path": model})).unwrap();
    assert_eq!((got["settings"]["model"]["scale"].as_f64(), got["saved"].as_bool()), (Some(2.0), Some(true)));
    assert!(registry.execute(&mut session, "asset.importSettings.set", &json!({"path": model, "settings": {"image": {"mipmaps": false}}})).is_err());
    assert!(registry.execute(&mut session, "asset.importSettings.set", &json!({"path": model, "settings": {"model": {"scale": -1.0}}})).is_err());
    // Block compression only for sides in multiples of 4; plain numbers for any image.
    bayleaf_render::Image { width: 6, height: 4, pixels: vec![200; 96] }.write_png(&project.join("assets/odd.png")).unwrap();
    bayleaf_render::Image { width: 8, height: 4, pixels: vec![200; 128] }.write_png(&project.join("assets/even.png")).unwrap();
    let odd = registry.execute(&mut session, "asset.importSettings.set", &json!({"path": "assets/odd.png", "settings": {"image": {"compression": "bc1"}}}));
    assert!(odd.unwrap_err().to_string().contains("multiples of 4"));
    registry
        .execute(
            &mut session,
            "asset.importSettings.set",
            &json!({"path": "assets/even.png", "settings": {"image": {"compression": "bc3", "colorSpace": "data"}}}),
        )
        .unwrap();
    let even = bayleaf_render::assets::load_image(&project.join("assets/even.png")).unwrap();
    assert!(even.data && even.blocks.is_some(), "the settings apply when the image is read");

    // Placing a model and a sound, and an image as an object's look; each one undo step.
    let placed = registry.execute(&mut session, "scene.file.place", &json!({"path": model, "position": [1.0, 0.0, 2.0]})).unwrap();
    let id = StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();
    assert_eq!(session.scene().component(id, "mesh").unwrap()["model"], model);
    assert_eq!(session.scene().component(id, "transform").unwrap()["position"], json!([1.0, 0.0, 2.0]));
    let sound = registry.execute(&mut session, "scene.file.place", &json!({"path": "assets/tone.wav"})).unwrap();
    let sound = StableId::parse_hex(sound["id"].as_str().unwrap()).unwrap();
    assert_eq!(session.scene().component(sound, "audioSource").unwrap()["clip"], "assets/tone.wav");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().component(sound, "audioSource").is_err(), "undone");
    let cube = session.scene().children(None).iter().copied().find(|id| session.scene().name(*id) == Some("Cube")).unwrap();
    let applied = registry.execute(&mut session, "scene.image.apply", &json!({"id": cube, "image": "assets/logo.png"})).unwrap();
    let material = applied["material"].as_str().unwrap().to_owned();
    assert_eq!(session.scene().component(cube, "mesh").unwrap()["material"], material.as_str());
    let opened = registry.execute(&mut session, "graph.open", &json!({"path": project.join(&material)})).unwrap();
    assert!(opened["problems"].as_array().unwrap().is_empty(), "{opened}");

    // Confined: a file outside the read roots is refused.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&project), std::slice::from_ref(&project)).unwrap()));
    assert!(registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("logo.png")], "folder": "assets"})).is_err());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn an_interface_tells_its_scripts_what_the_player_did_and_shows_what_they_set() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let made = registry.execute(&mut session, "asset.create", &json!({"kind": "interface", "folder": "", "name": "menu"})).unwrap();
    assert!(made["path"].as_str().unwrap().ends_with("menu.bui"));
    // A score bound to the game's state, added through the layout commands.
    let mut layout = registry.execute(&mut session, "ui.layout.get", &json!({"path": "menu.bui"})).unwrap()["layout"].clone();
    layout["root"]["children"].as_array_mut().unwrap().push(json!({"kind": "text", "name": "Score", "bind": "game:score"}));
    registry.execute(&mut session, "ui.layout.set", &json!({"path": "menu.bui", "layout": layout})).unwrap();
    let mut broken = layout.clone();
    broken["root"]["children"][0]["children"] = json!([{"kind": "text"}]);
    assert!(registry.execute(&mut session, "ui.layout.set", &json!({"path": "menu.bui", "layout": broken})).is_err(), "text holds no children");

    // A script that answers the Start button by changing the title.
    let menu = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "ui_set_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "pressed:Start")
            (data (i32.const 120) "Title")
            (data (i32.const 140) "Started")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32))
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 13))
                (then (drop (call $text (call $self) (i32.const 120) (i32.const 5) (i32.const 140) (i32.const 7)))))))"#,
    )
    .unwrap();
    std::fs::write(session.script_dir().join("menu.wasm"), menu).unwrap();
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Menu", "components": {"interface": {"layout": "menu.bui", "visible": true, "order": 0}, "scripts": [{"module": "menu.wasm"}]}}),
    );
    let text_of = |session: &mut Session, name: &str| {
        let state = registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == name).map(|e| e["text"].as_str().unwrap().to_owned()).unwrap()
    };

    assert!(registry.execute(&mut session, "play.ui.state", &json!({"id": id})).is_err(), "only while playing");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(text_of(&mut session, "Title"), "My Game");
    registry.execute(&mut session, "game.state.set", &json!({"name": "score", "value": 7})).unwrap();
    assert_eq!(text_of(&mut session, "Score"), "7", "bound to the game's state with no script");
    registry.execute(&mut session, "play.ui.press", &json!({"id": id, "element": "Start"})).unwrap();
    assert_eq!(text_of(&mut session, "Title"), "Started", "the script heard the press and changed the title");
    assert!(registry.execute(&mut session, "play.ui.press", &json!({"id": id, "element": "Title"})).is_err(), "text is not pressed");
    assert!(registry.execute(&mut session, "play.ui.press", &json!({"id": id, "element": "Nothing"})).is_err());

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(text_of(&mut session, "Title"), "My Game", "stopping put the interface back");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_inventory_grid_built_by_commands_is_focused_and_restyled_by_its_script() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-inventory-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    let path = "inventory.bui";
    run(&mut session, "asset.create", json!({"kind": "interface", "folder": "", "name": "inventory"})).unwrap();

    // Twelve slots in a grid of four columns, and a menu lying over the rest.
    let grid = run(&mut session, "ui.element.add", json!({"path": path, "kind": "panel"})).unwrap()["at"].clone();
    run(
        &mut session,
        "ui.element.set",
        json!({"path": path, "at": grid, "element": {"name": "Slots", "style": {"columns": "4", "gap": "4px", "lineGap": "4px"}}}),
    )
    .unwrap();
    for i in 0..12 {
        let slot = run(&mut session, "ui.element.add", json!({"path": path, "into": grid, "kind": "button"})).unwrap()["at"].clone();
        run(&mut session, "ui.element.set", json!({"path": path, "at": slot, "element": {"name": format!("Slot{i}"), "text": format!("{i}")}})).unwrap();
    }
    let menu = run(&mut session, "ui.element.add", json!({"path": path, "kind": "panel"})).unwrap()["at"].clone();
    run(
        &mut session,
        "ui.element.set",
        json!({"path": path, "at": menu, "element": {"name": "Menu", "style": {"position": "overlay", "anchor": "center", "layer": "1"}}}),
    )
    .unwrap();
    assert!(
        run(&mut session, "ui.element.set", json!({"path": path, "at": menu, "element": {"style": {"anchor": "middle"}}})).is_err(),
        "an anchor that does not read is refused"
    );
    let mut layout = run(&mut session, "ui.layout.get", json!({"path": path})).unwrap()["layout"].clone();
    assert_eq!(layout["version"], 8, "a grid and an overlay are written as layout version 8");
    assert_eq!(layout["root"]["children"][2]["children"].as_array().unwrap().len(), 12);
    // A share written as a plain number reads, as the docs say.
    layout["root"]["children"][2]["style"]["grow"] = json!(1);
    run(&mut session, "ui.layout.set", json!({"path": path, "layout": layout})).unwrap();
    let written = run(&mut session, "ui.layout.get", json!({"path": path})).unwrap()["layout"].clone();
    assert_eq!(written["root"]["children"][2]["style"]["grow"], "1");

    // A visual script: on start the first slot takes the focus; when it has it, it is marked.
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    let start = node(&registry, &mut session, "start");
    let focus = node(&registry, &mut session, "focusInterface");
    let focused = node(&registry, &mut session, "interfaceFocused");
    let restyle = node(&registry, &mut session, "setInterfaceStyle");
    let reclass = node(&registry, &mut session, "setInterfaceClass");
    for (n, name, value) in [
        (focus, "element", json!("Slot0")),
        (focused, "element", json!("Slot0")),
        (restyle, "element", json!("Slot0")),
        (restyle, "property", json!("borderColor")),
        (restyle, "value", json!("#ffb000")),
        (reclass, "element", json!("Slot0")),
        (reclass, "class", json!("selected")),
    ] {
        run(&mut session, "graph.node.set", json!({"node": n, "name": name, "value": value})).unwrap();
    }
    run(&mut session, "graph.link.add", pins(start, "then", focus, "run")).unwrap();
    run(&mut session, "graph.link.add", pins(focused, "then", restyle, "run")).unwrap();
    run(&mut session, "graph.link.add", pins(restyle, "then", reclass, "run")).unwrap();
    run(&mut session, "graph.save", json!({"path": dir.join("inventory.bscript")})).unwrap();
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Inventory", "components": {"interface": {"layout": path, "visible": true, "order": 0}, "scripts": [{"module": "inventory.bscript"}]}}),
    );
    let state = |session: &mut Session| registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
    let element = |state: &Value, name: &str| state["elements"].as_array().unwrap().iter().find(|e| e["name"] == name).cloned().unwrap();

    run(&mut session, "play.start", Value::Null).unwrap();
    run(&mut session, "play.step", json!({"steps": 2})).unwrap();
    let now = state(&mut session);
    assert_eq!(now["focused"], "Slot0", "the script focused the first slot: {now}");
    let first = element(&now, "Slot0");
    assert_eq!(first["classes"], json!(["selected"]), "it heard focused:Slot0 and marked the slot: {first}");
    assert_eq!(first["style"]["borderColor"], "#ffb000", "with its own border colour: {first}");
    assert_eq!(element(&now, "Slot1")["classes"], json!([]), "the other slots are as the file says");

    // Agents do what the player and the script do.
    run(&mut session, "play.ui.focus", json!({"id": id, "element": "Slot5"})).unwrap();
    run(&mut session, "play.ui.class", json!({"id": id, "element": "Slot0", "class": "selected", "change": "remove"})).unwrap();
    run(&mut session, "play.ui.class", json!({"id": id, "element": "Slot5", "class": "selected", "change": "only"})).unwrap();
    run(&mut session, "play.ui.style", json!({"id": id, "element": "Slot5", "property": "background", "value": "#203040"})).unwrap();
    run(&mut session, "play.ui.style", json!({"id": id, "element": "Slot0", "property": "borderColor", "value": ""})).unwrap();
    let now = state(&mut session);
    assert_eq!(now["focused"], "Slot5");
    assert_eq!(element(&now, "Slot0")["classes"], json!([]), "taken off");
    assert!(element(&now, "Slot0")["style"].get("borderColor").is_none(), "an empty value puts back what the file says");
    assert_eq!(element(&now, "Slot5")["classes"], json!(["selected"]));
    assert_eq!(element(&now, "Slot5")["style"]["background"], "#203040");
    assert!(run(&mut session, "play.ui.style", json!({"id": id, "element": "Slot5", "property": "background", "value": "blue"})).is_err());
    assert!(run(&mut session, "play.ui.style", json!({"id": id, "element": "Slot5", "property": "glow", "value": "1"})).is_err());
    assert!(run(&mut session, "play.ui.class", json!({"id": id, "element": "Slot5", "class": "two words", "change": "add"})).is_err());
    assert!(run(&mut session, "play.ui.focus", json!({"id": id, "element": "Nothing"})).is_err());
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());

    run(&mut session, "play.stop", Value::Null).unwrap();
    assert!(run(&mut session, "play.ui.focus", json!({"id": id, "element": "Slot0"})).is_err(), "only while playing");
    run(&mut session, "play.start", Value::Null).unwrap();
    let again = state(&mut session);
    assert_eq!(element(&again, "Slot5")["classes"], json!([]), "stopping put the interface back");
    run(&mut session, "play.stop", Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_game_exports_for_another_system_with_a_player_built_there() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-other-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Space Game");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let other = if crate::export::Platform::current() == crate::export::Platform::Linux { "windows" } else { "linux" };
    let errors = |report: &Value| report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == "error").count();

    // Without a player built there, the check says what to choose.
    let check = registry.execute(&mut session, "project.export.check", &json!({"platform": other, "mode": "interpreted"})).unwrap();
    assert_eq!(check["ready"], false);
    assert!(check.to_string().contains("needs a player built for"), "{check}");
    // A program for the wrong system is refused.
    let wrong = base.join("wrong-player");
    std::fs::write(&wrong, if other == "linux" { b"MZ\x90\x00rest".to_vec() } else { b"\x7fELFrest".to_vec() }).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"platform": other, "mode": "interpreted", "player": wrong})).unwrap();
    assert!(errors(&check) > 0 && check.to_string().contains("is a program for"), "{check}");
    let player = base.join("bayleaf-player-other");
    let head: &[u8] = if other == "linux" { b"\x7fELF\x02\x01\x01rest" } else { b"MZ\x90\x00rest" };
    std::fs::write(&player, [head, &crate::export::FORMATS].concat()).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"platform": other, "mode": "interpreted", "player": player})).unwrap();
    assert_eq!(errors(&check), 0, "{check}");
    let out = base.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let done = registry.execute(&mut session, "project.export", &json!({"folder": out, "platform": other, "mode": "interpreted", "player": player})).unwrap();
    let program = std::path::PathBuf::from(done["program"].as_str().unwrap());
    assert_eq!(std::fs::read(&program).unwrap(), std::fs::read(&player).unwrap(), "the chosen player is the game's program");
    let game = program.parent().unwrap();
    if other == "linux" {
        assert!(program.extension().is_none(), "no .exe on Linux: {}", program.display());
        let entry = std::fs::read_to_string(game.join("Space Game.desktop")).unwrap();
        assert!(entry.contains("[Desktop Entry]") && entry.contains("Exec=") && entry.contains("Space Game"), "{entry}");
        let install = std::fs::read_to_string(game.join("install.sh")).unwrap();
        assert!(install.starts_with("#!/bin/sh") && install.contains("chmod +x"), "{install}");
    } else {
        assert!(program.extension().is_some_and(|e| e == "exe"));
    }
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_game_exports_for_the_web_as_a_page_with_its_files_in_one_pack_that_plays() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-web-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Space Game");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    std::fs::create_dir_all(project.join("saves")).unwrap();
    std::fs::write(project.join("saves/progress.json"), "{}").unwrap();
    let errors = |report: &Value| report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == "error").count();

    // Without the web player the check says how to build it; a folder without one is refused.
    let empty = base.join("no-player");
    std::fs::create_dir_all(&empty).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"platform": "web", "mode": "interpreted", "player": empty})).unwrap();
    assert!(errors(&check) > 0 && check.to_string().contains("cargo xtask web-player"), "{check}");
    assert!(
        errors(&registry.execute(&mut session, "project.export.check", &json!({"platform": "web", "mode": "compiled"})).unwrap()) > 0,
        "browsers interpret"
    );

    let player = base.join("web-player");
    std::fs::create_dir_all(&player).unwrap();
    std::fs::write(player.join(crate::web_export::PLAYER_SCRIPT), "// loader").unwrap();
    std::fs::write(player.join(crate::web_export::PLAYER_MODULE), b"\0asm\x01\0\0\0").unwrap();
    std::fs::create_dir_all(player.join("snippets/eframe-1")).unwrap();
    std::fs::write(player.join("snippets/eframe-1/inline0.js"), "// kept by wasm-bindgen").unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"platform": "web", "mode": "interpreted", "player": player})).unwrap();
    assert_eq!(errors(&check), 0, "{check}");
    let out = base.join("out");
    let done = registry.execute(&mut session, "project.export", &json!({"folder": out, "platform": "web", "mode": "interpreted", "player": player})).unwrap();
    let site = out.join("Space Game");
    assert_eq!(std::path::PathBuf::from(done["program"].as_str().unwrap()), site.join("index.html"));
    let page = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(page.contains(crate::web_export::PLAYER_SCRIPT) && page.contains("Space Game"), "the page loads the player: {page}");
    assert_eq!(std::fs::read(site.join(crate::web_export::PLAYER_MODULE)).unwrap(), b"\0asm\x01\0\0\0", "the web player goes along");
    assert!(site.join("snippets/eframe-1/inline0.js").is_file(), "with the scripts wasm-bindgen keeps beside it");
    assert!(page.contains("[hidden]"), "the status line hides once the game runs");
    assert!(!site.join(crate::export::GAME_FOLDER).exists(), "the game's files are in the pack, not beside it");

    // The pack holds the game, visual scripts compiled and saved values left behind, and the
    // game plays from it.
    let files = crate::pack::unpack(&std::fs::read(site.join(crate::web_export::PACK_FILE)).unwrap()).unwrap();
    let file = |name: &str| files.iter().find(|(p, _)| p == name).map(|(_, b)| b.clone());
    assert!(file("scripts/spin.bscript").unwrap().starts_with(bayleaf_script::WASM_MAGIC), "visual scripts are compiled");
    assert!(file("saves/progress.json").is_none(), "saved values stay behind");
    let unpacked = base.join("unpacked");
    for (path, bytes) in &files {
        let target = unpacked.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
    }
    let mut game = Session::default();
    registry.execute(&mut game, "project.open", &json!({"path": unpacked})).unwrap();
    assert_eq!(crate::export::chosen_mode(&game, crate::export::Platform::Web), crate::export::ScriptMode::Interpreted, "the pack says how scripts run");
    let started = registry.execute(&mut game, "play.start", &Value::Null).unwrap();
    assert!(started["running"].as_u64().unwrap() > 0, "its scripts run: {started}");
    assert!(game.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", game.console());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn interface_elements_are_added_moved_changed_and_removed_one_by_one() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-elements-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    registry.execute(&mut session, "asset.create", &json!({"kind": "interface", "folder": "", "name": "menu"})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    let root = |session: &mut Session| registry.execute(session, "ui.layout.get", &json!({"path": "menu.bui"})).unwrap()["layout"]["root"].clone();
    let path = "menu.bui";

    // The starter is a title and a Start button; a row goes after them, a button into the row.
    let row = run(&mut session, "ui.element.add", json!({"path": path, "kind": "row"})).unwrap()["at"].clone();
    assert_eq!(row, json!([2]));
    let quit = run(&mut session, "ui.element.add", json!({"path": path, "into": [2], "kind": "button"})).unwrap()["at"].clone();
    assert_eq!(quit, json!([2, 0]));
    run(&mut session, "ui.element.set", json!({"path": path, "at": [2, 0], "element": {"name": "Quit", "text": "Quit", "style": {"grow": "1"}}})).unwrap();
    // The Start button moves into the row, before Quit; the row moves up as Start leaves.
    let moved = run(&mut session, "ui.element.move", json!({"path": path, "at": [1], "into": [2], "index": 0})).unwrap()["at"].clone();
    assert_eq!(moved, json!([1, 0]));
    let tree = root(&mut session);
    let names: Vec<&str> = tree["children"][1]["children"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Start", "Quit"]);
    assert_eq!(tree["children"][1]["children"][1]["style"]["grow"], "1");

    // What would break the layout is refused and nothing is written.
    let before = root(&mut session);
    assert!(run(&mut session, "ui.element.add", json!({"path": path, "into": [0], "kind": "button"})).is_err(), "text holds nothing");
    assert!(run(&mut session, "ui.element.move", json!({"path": path, "at": [1], "into": [1, 0], "index": 0})).is_err(), "not into itself");
    assert!(
        run(&mut session, "ui.element.set", json!({"path": path, "at": [1, 1], "element": {"style": {"width": "12"}}})).is_err(),
        "a length needs its unit"
    );
    assert!(run(&mut session, "ui.element.set", json!({"path": path, "at": [1, 1], "element": {"name": "Title"}})).is_err(), "names are used once");
    assert!(run(&mut session, "ui.element.set", json!({"path": path, "at": [1], "element": {"kind": "text"}})).is_err(), "a row with children stays a holder");
    assert!(run(&mut session, "ui.element.remove", json!({"path": path, "at": []})).is_err(), "the root stays");
    assert_eq!(root(&mut session), before);

    run(&mut session, "ui.element.remove", json!({"path": path, "at": [1]})).unwrap();
    assert_eq!(root(&mut session)["children"].as_array().unwrap().len(), 1, "the row went with both buttons");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_part_saved_from_a_menu_is_added_to_the_display_by_a_visual_script() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-parts-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);

    // A character menu built in one layout: a panel with a name and a health bar.
    run(&mut session, "asset.create", json!({"kind": "interface", "folder": "", "name": "menu"})).unwrap();
    let card = run(&mut session, "ui.element.add", json!({"path": "menu.bui", "kind": "panel"})).unwrap()["at"].clone();
    run(&mut session, "ui.element.set", json!({"path": "menu.bui", "at": card, "element": {"name": "Card"}})).unwrap();
    let name_at = run(&mut session, "ui.element.add", json!({"path": "menu.bui", "into": card, "kind": "text"})).unwrap()["at"].clone();
    run(&mut session, "ui.element.set", json!({"path": "menu.bui", "at": name_at, "element": {"name": "Name", "text": "Hero"}})).unwrap();
    // Saved as a part of its own; the menu now uses it in its place.
    run(&mut session, "ui.element.saveAsPart", json!({"path": "menu.bui", "at": card, "to": "card.bui"})).unwrap();
    let menu = run(&mut session, "ui.layout.get", json!({"path": "menu.bui"})).unwrap()["layout"]["root"].clone();
    assert_eq!(menu["children"][2]["kind"], "part");
    assert_eq!(menu["children"][2]["layout"], "card.bui");
    assert!(run(&mut session, "ui.element.saveAsPart", json!({"path": "menu.bui", "at": card, "to": "card.bui"})).is_err(), "never over a file");

    // A visual script: pressing Start adds another card, named Second, to the display.
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    let pressed = node(&registry, &mut session, "interfacePressed");
    let add = node(&registry, &mut session, "addInterfaceElement");
    for (n, name, value) in [(pressed, "element", json!("Start")), (add, "what", json!("card.bui")), (add, "name", json!("Second"))] {
        run(&mut session, "graph.node.set", json!({"node": n, "name": name, "value": value})).unwrap();
    }
    run(&mut session, "graph.link.add", pins(pressed, "then", add, "run")).unwrap();
    run(&mut session, "graph.save", json!({"path": dir.join("hud.bscript")})).unwrap();
    let id = create(
        &registry,
        &mut session,
        json!({"name": "HUD", "components": {"interface": {"layout": "menu.bui", "visible": true, "order": 0}, "scripts": [{"module": "hud.bscript"}]}}),
    );
    let names = |session: &mut Session| -> Vec<String> {
        let state = registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
        state["elements"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect()
    };

    run(&mut session, "play.start", Value::Null).unwrap();
    let before = names(&mut session);
    assert!(before.contains(&"Card/Name".to_owned()), "the part's names live under the part: {before:?}");
    run(&mut session, "play.ui.press", json!({"id": id, "element": "Start"})).unwrap();
    let after = names(&mut session);
    assert!(after.contains(&"Second".to_owned()) && after.contains(&"Second/Name".to_owned()), "added while playing: {after:?}");
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());
    run(&mut session, "play.stop", Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn game_values_are_read_by_prefix_and_set_several_at_once() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    assert!(run(&mut session, "game.state.set", json!({"values": {"act": 2}})).is_err(), "only while playing");
    run(&mut session, "play.start", Value::Null).unwrap();
    // A test starting mid-game sets the act's values at once, and reads only them.
    run(&mut session, "game.state.set", json!({"values": {"act.number": 2, "act.door": 1, "coins": 40}})).unwrap();
    let values = run(&mut session, "game.state", json!({"prefix": "act."})).unwrap();
    assert_eq!(values["game"], json!({"act.door": 1.0, "act.number": 2.0}), "only the act's values");
    assert_eq!(run(&mut session, "game.state", json!({})).unwrap()["game"]["coins"], 40.0);
    assert!(run(&mut session, "game.state.set", json!({"values": {"fine": 1, "": 2}})).is_err(), "a name that does not fit sets nothing");
    assert!(run(&mut session, "game.state", json!({"prefix": "fine"})).unwrap()["game"].as_object().unwrap().is_empty());
    assert!(run(&mut session, "game.state.set", json!({"name": "both", "value": 1, "values": {"x": 1}})).is_err(), "one or the other");
    run(&mut session, "play.stop", Value::Null).unwrap();
}

#[test]
fn agents_change_a_playing_interface_as_scripts_do_and_stop_puts_it_back() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-play-ui-set-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "asset.create", json!({"kind": "interface", "folder": "", "name": "hud"})).unwrap();
    let id = create(&registry, &mut session, json!({"name": "HUD", "components": {"interface": {"layout": "hud.bui", "visible": true, "order": 0}}}));
    assert!(run(&mut session, "play.ui.text", json!({"id": id, "element": "Title", "text": "Act 2"})).is_err(), "only while playing");
    run(&mut session, "scene.save", json!({})).unwrap();
    let steps = session.history().len();

    run(&mut session, "play.start", Value::Null).unwrap();
    let state = |session: &mut Session| registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
    let element = |state: &Value, name: &str| state["elements"].as_array().unwrap().iter().find(|e| e["name"] == name).cloned();
    run(&mut session, "play.ui.text", json!({"id": id, "element": "Title", "text": "Act 2"})).unwrap();
    run(&mut session, "play.ui.add", json!({"id": id, "name": "Health", "what": "progress"})).unwrap();
    run(&mut session, "play.ui.value", json!({"id": id, "element": "Health", "value": 0.25})).unwrap();
    run(&mut session, "play.ui.show", json!({"id": id, "element": "Start", "visible": false})).unwrap();
    let now = state(&mut session);
    assert_eq!(element(&now, "Title").unwrap()["text"], "Act 2");
    assert_eq!(element(&now, "Health").unwrap()["value"], 0.25, "added, then set");
    assert_eq!(element(&now, "Start").unwrap()["visible"], false);
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());
    run(&mut session, "play.ui.remove", json!({"id": id, "element": "Health"})).unwrap();
    run(&mut session, "play.ui.show", json!({"id": id, "visible": false})).unwrap();
    let now = state(&mut session);
    assert!(element(&now, "Health").is_none(), "removed");
    assert_eq!(now["visible"], false, "the whole interface hides");
    for (command, params) in [
        ("play.ui.text", json!({"id": id, "element": "Nobody", "text": "x"})),
        ("play.ui.value", json!({"id": id, "element": "Title", "value": 1, "extra": 1})),
        ("play.ui.remove", json!({"id": id, "element": "Nobody"})),
        ("play.ui.add", json!({"id": id, "name": "Title", "what": "text"})),
        ("play.ui.add", json!({"id": id, "name": "Box", "what": "teapot"})),
        ("play.ui.add", json!({"id": id, "name": "Box", "what": "text", "into": "Nobody"})),
    ] {
        assert!(run(&mut session, command, params.clone()).is_err(), "{command} {params} is refused");
    }

    run(&mut session, "play.stop", Value::Null).unwrap();
    assert_eq!(session.history().len(), steps, "play-mode changes are no undo steps");
    assert!(!session.is_dirty(), "nor do they change the file");
    run(&mut session, "play.start", Value::Null).unwrap();
    let again = state(&mut session);
    assert_eq!(again["visible"], true);
    assert_ne!(element(&again, "Title").unwrap()["text"], "Act 2", "stop put the interface back");
    run(&mut session, "play.stop", Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn any_element_with_on_click_sends_its_message_to_the_scripts() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-click-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "asset.create", json!({"kind": "interface", "folder": "", "name": "menu"})).unwrap();
    // A plain panel that opens a menu when clicked.
    let at = run(&mut session, "ui.element.add", json!({"path": "menu.bui", "kind": "panel"})).unwrap()["at"].clone();
    run(&mut session, "ui.element.set", json!({"path": "menu.bui", "at": at, "element": {"name": "Chest", "onClick": "openMenu"}})).unwrap();
    assert!(
        run(&mut session, "ui.element.set", json!({"path": "menu.bui", "at": at, "element": {"onClick": "x".repeat(65)}})).is_err(),
        "a message name is at most 64 bytes"
    );

    // A visual script: On Message openMenu sets the title.
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    let on_message = node(&registry, &mut session, "message");
    let set = node(&registry, &mut session, "setInterfaceValue");
    for (n, name, value) in
        [(on_message, "message", json!("openMenu")), (set, "element", json!("Title")), (set, "type", json!("Text")), (set, "text", json!("Chest opened"))]
    {
        run(&mut session, "graph.node.set", json!({"node": n, "name": name, "value": value})).unwrap();
    }
    run(&mut session, "graph.link.add", pins(on_message, "then", set, "run")).unwrap();
    run(&mut session, "graph.save", json!({"path": dir.join("chest.bscript")})).unwrap();
    let id = create(
        &registry,
        &mut session,
        json!({"name": "HUD", "components": {"interface": {"layout": "menu.bui", "visible": true, "order": 0}, "scripts": [{"module": "chest.bscript"}]}}),
    );
    run(&mut session, "play.start", Value::Null).unwrap();
    run(&mut session, "play.ui.press", json!({"id": id, "element": "Chest"})).unwrap();
    let state = run(&mut session, "play.ui.state", json!({"id": id})).unwrap();
    let title = state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone();
    assert_eq!(title, "Chest opened", "{:?}", session.console());
    assert!(run(&mut session, "play.ui.press", json!({"id": id, "element": "Title"})).is_err(), "text without On Click is not pressed");
    run(&mut session, "play.stop", Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn several_graphs_stay_open_and_undo_goes_back_in_the_graph_each_step_was_made_in() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let material = run(&mut session, "graph.new", json!({"domain": "material"}))["id"].as_u64().unwrap();
    node(&registry, &mut session, "color");
    let script = run(&mut session, "graph.new", json!({"domain": "script"}))["id"].as_u64().unwrap();
    node(&registry, &mut session, "log");
    let list = run(&mut session, "graph.list", Value::Null);
    let open: Vec<(u64, bool)> = list["graphs"].as_array().unwrap().iter().map(|g| (g["id"].as_u64().unwrap(), g["inUse"].as_bool().unwrap())).collect();
    assert_eq!(open, [(material, false), (script, true)], "both stay open; the newest is in use");

    // Undo takes back the script's node, then the material's, each in its own graph.
    let nodes = |session: &Session, id: u64| session.graph_by_id(id).unwrap().graph.nodes.len();
    let (material_nodes, script_nodes) = (nodes(&session, material), nodes(&session, script));
    run(&mut session, "edit.undo", Value::Null);
    assert_eq!((nodes(&session, material), nodes(&session, script)), (material_nodes, script_nodes - 1));
    run(&mut session, "edit.undo", Value::Null);
    assert_eq!((nodes(&session, material), nodes(&session, script)), (material_nodes - 1, script_nodes - 1));
    assert_eq!(session.graph().unwrap().id, material, "the material's step made it the graph in use");

    // Commands work on the graph in use; activate picks another.
    run(&mut session, "graph.activate", json!({"id": script}));
    node(&registry, &mut session, "log");
    assert_eq!(nodes(&session, script), script_nodes);
    assert!(registry.execute(&mut session, "graph.activate", &json!({"id": 999})).is_err());
    // Closing one leaves the other in use.
    run(&mut session, "graph.close", json!({"id": script}));
    assert_eq!(session.graphs().len(), 1);
    assert_eq!(session.graph().unwrap().id, material);
}

#[test]
fn scripts_read_what_the_player_typed_and_set_in_the_interface() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-interface-read-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let layout = json!({
        "format": "bayleaf.interface", "version": 1,
        "root": { "kind": "column", "children": [
            { "kind": "text", "name": "Title", "text": "Who?" },
            { "kind": "textField", "name": "Name" },
            { "kind": "slider", "name": "Volume", "max": 1.0 },
            { "kind": "progress", "name": "Bar" }
        ] }
    });
    run(&mut session, "ui.layout.set", json!({"path": "form.bui", "layout": layout}));
    // Typing a name puts it in the title; moving the slider fills the bar to match.
    run(&mut session, "graph.new", json!({"domain": "script"}));
    let typed = node(&registry, &mut session, "interfaceChanged");
    let name = node(&registry, &mut session, "interfaceValue");
    let title = node(&registry, &mut session, "setInterfaceValue");
    let moved = node(&registry, &mut session, "interfaceChanged");
    let volume = node(&registry, &mut session, "interfaceValue");
    let bar = node(&registry, &mut session, "setInterfaceValue");
    for (n, setting, value) in [
        (typed, "element", "Name"),
        (name, "element", "Name"),
        (name, "type", "Text"),
        (title, "element", "Title"),
        (title, "type", "Text"),
        (moved, "element", "Volume"),
        (volume, "element", "Volume"),
        (bar, "element", "Bar"),
    ] {
        run(&mut session, "graph.node.set", json!({"node": n, "name": setting, "value": value}));
    }
    run(&mut session, "graph.link.add", pins(typed, "then", title, "run"));
    run(&mut session, "graph.link.add", pins(name, "text", title, "text"));
    run(&mut session, "graph.link.add", pins(moved, "then", bar, "run"));
    run(&mut session, "graph.link.add", pins(volume, "value", bar, "value"));
    run(&mut session, "graph.save", json!({"path": dir.join("form.bscript")}));
    let id = create(
        &registry,
        &mut session,
        json!({"name": "Form", "components": {"interface": {"layout": "form.bui", "visible": true, "order": 0}, "scripts": [{"module": "form.bscript"}]}}),
    );
    let shown = |session: &mut Session, element: &str| {
        let state = registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == element).cloned().unwrap()
    };
    run(&mut session, "play.start", Value::Null);
    run(&mut session, "play.ui.change", json!({"id": id, "element": "Name", "text": "Ada"}));
    assert_eq!(shown(&mut session, "Title")["text"], "Ada", "{:?}", session.console());
    run(&mut session, "play.ui.change", json!({"id": id, "element": "Volume", "value": 0.4}));
    run(&mut session, "play.step", json!({"seconds": 0.02}));
    let filled = shown(&mut session, "Bar")["value"].as_f64().unwrap();
    assert!((filled - 0.4).abs() < 1e-5, "the bar follows the slider: {filled}");
    run(&mut session, "play.stop", Value::Null);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_visual_script_bursts_and_stops_an_emitter() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    run(&mut session, "graph.new", json!({"domain": "script"}));
    let start = session.graph().unwrap().graph.nodes.iter().find(|n| n.kind == "start").unwrap().id;
    let burst = node(&registry, &mut session, "burstParticles");
    run(&mut session, "graph.node.set", json!({"node": burst, "name": "count", "value": 10}));
    let stop = node(&registry, &mut session, "stopParticles");
    run(&mut session, "graph.link.add", pins(u64::from(start), "then", burst, "run"));
    run(&mut session, "graph.link.add", pins(burst, "then", stop, "run"));
    let dir = std::env::temp_dir().join(format!("bayleaf-particle-nodes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run(&mut session, "graph.save", json!({"path": dir.join("burst.bscript")}));
    let emitter = json!({"rate": 0.0, "burst": 0, "lifetime": [5.0, 5.0], "playing": true});
    let mut value = serde_json::to_value(bayleaf_scene::components::ParticleEmitter::default()).unwrap();
    for (k, v) in emitter.as_object().unwrap() {
        value[k] = v.clone();
    }
    create(&registry, &mut session, json!({"name": "Fountain", "components": {"particleEmitter": value, "scripts": [{"module": "burst.bscript"}]}}));
    run(&mut session, "scene.saveAs", json!({"path": dir.join("burst.bscene")}));
    run(&mut session, "play.start", Value::Null);
    run(&mut session, "play.step", json!({"seconds": 0.05, "steps": 3}));
    assert_eq!(session.particles().unwrap().count(None), 10, "the burst's ten, and no more once it stopped");
    run(&mut session, "play.stop", Value::Null);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_showcase_example_opens_and_everything_it_names_reads() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/showcase/Showcase.bproject");
    registry.execute(&mut session, "project.open", &json!({"path": project})).unwrap();
    for model in ["models/windmill.gltf", "models/crate.obj", "materials/ground.bmaterial"] {
        let info = registry.execute(&mut session, "asset.info", &json!({"path": model})).unwrap();
        assert_eq!(info["problems"], json!([]), "{model}: {info}");
    }
    let windmill = registry.execute(&mut session, "asset.info", &json!({"path": "models/windmill.gltf"})).unwrap();
    assert!(windmill.to_string().contains("Spin"), "the windmill keeps its animation");
    for layout in ["ui/hud.bui", "ui/sign.bui", "ui/card.bui"] {
        registry.execute(&mut session, "ui.layout.get", &json!({"path": layout})).unwrap();
    }
    let hud = bayleaf_interface::Layout::load(&session.script_dir().join("ui/hud.bui")).unwrap();
    let mut load = |path: &str| bayleaf_interface::Layout::load(&session.script_dir().join(path)).map_err(|e| e.to_string());
    bayleaf_interface::expand(&hud, &mut load).expect("the cards' texts name elements inside the card");
    let post = registry.execute(&mut session, "post.get", &json!({"path": "post/showcase.bpost"})).unwrap();
    assert_eq!(post["post"]["color"]["lookup"], "post/warm.png");
    let objects = registry.execute(&mut session, "scene.objects", &json!({})).unwrap().to_string();
    for name in ["Windmill", "Crate", "Spark Orb", "Sign", "HUD"] {
        assert!(objects.contains(name), "{name} is in the scene");
    }
}

#[test]
fn an_events_nodes_follow_its_new_name_and_values() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    registry.execute(&mut session, "graph.event.add", &json!({"name": "Open"})).unwrap();
    assert!(registry.execute(&mut session, "graph.event.add", &json!({"name": "Open"})).is_err(), "one event of a name");
    let on = registry.execute(&mut session, "graph.node.add", &json!({"kind": "eventStart", "position": [0, 0]})).unwrap()["node"].clone();
    let trigger = registry.execute(&mut session, "graph.node.add", &json!({"kind": "triggerEvent", "position": [0, 200]})).unwrap()["node"].clone();
    for node in [&on, &trigger] {
        registry.execute(&mut session, "graph.node.set", &json!({"node": node, "name": "event", "value": "Open"})).unwrap();
    }
    let speed = json!([{"name": "speed", "type": "number"}]);
    registry.execute(&mut session, "graph.event.set", &json!({"name": "Open", "rename": "OpenDoor", "params": speed})).unwrap();
    let graph = &session.graph().unwrap().graph;
    for node in [&on, &trigger] {
        let id = u32::try_from(node.as_u64().unwrap()).unwrap();
        assert_eq!(graph.value(id, "event"), Some(&json!("OpenDoor")), "the node follows the new name");
        assert_eq!(graph.value(id, "params"), Some(&json!(["speed:number"])), "and its values");
    }
    assert!(
        registry.execute(&mut session, "graph.event.set", &json!({"name": "OpenDoor", "params": [{"name": "run", "type": "number"}]})).is_err(),
        "a flow pin's name"
    );
    registry.execute(&mut session, "graph.event.remove", &json!({"name": "OpenDoor"})).unwrap();
    assert!(session.graph().unwrap().graph.events.is_empty());
}

#[test]
fn a_variables_nodes_follow_a_new_type_and_shape_and_lose_links_that_no_longer_fit() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "count", "type": "number", "start": 3.0})).unwrap();
    let get = run(&mut session, "graph.node.add", json!({"kind": "variable", "position": [0, 0]})).unwrap()["node"].clone();
    run(&mut session, "graph.node.set", json!({"node": get, "name": "name", "value": "count"})).unwrap();
    // Greater Than's A takes a number only (Log would take any value).
    let log = run(&mut session, "graph.node.add", json!({"kind": "greater", "position": [200, 0]})).unwrap()["node"].clone();
    run(&mut session, "graph.link.add", json!({"from": {"node": get, "pin": "value"}, "to": {"node": log, "pin": "a"}})).unwrap();

    // A number becomes text: its Get node stays a Variable and now holds text, and the number link goes.
    run(&mut session, "graph.variable.set", json!({"name": "count", "type": "text"})).unwrap();
    let graph = &session.graph().unwrap().graph;
    let id = u32::try_from(get.as_u64().unwrap()).unwrap();
    let node = graph.node(id).unwrap();
    assert_eq!(node.kind, "variable", "one node per job: the kind stays");
    assert_eq!(bayleaf_script::visual::item_type(node), bayleaf_graph::VariableType::Text, "and its Value takes the new type");
    assert_eq!(graph.variable("count").unwrap().start, json!(""), "3 is no text, so it starts empty");
    assert!(graph.links.iter().all(|l| l.from.node != id), "text does not go into a number input");
    // Choosing another variable for a node gives it that one's type.
    run(&mut session, "graph.variable.add", json!({"name": "aim", "type": "vector"})).unwrap();
    let set = run(&mut session, "graph.node.add", json!({"kind": "setVariable", "position": [0, 200]})).unwrap()["node"].clone();
    run(&mut session, "graph.node.set", json!({"node": set, "name": "name", "value": "aim"})).unwrap();
    let set = u32::try_from(set.as_u64().unwrap()).unwrap();
    let node = session.graph().unwrap().graph.node(set).unwrap();
    assert_eq!(bayleaf_script::visual::item_type(node), bayleaf_graph::VariableType::Vector, "the node holds what it names");

    // One value becomes a list, which starts with items and gets list nodes.
    run(&mut session, "graph.variable.set", json!({"name": "count", "shape": "list", "start": ["a", "b"]})).unwrap();
    assert!(run(&mut session, "graph.variable.set", json!({"name": "count", "start": [1, 2]})).is_err(), "a list of text holds text");
    // Add to List, with a Get List of `count` linked in (choice 0 is Get List alone).
    let add = run(&mut session, "graph.node.fromFile", json!({"variable": "count", "position": [0, 200], "choice": 1})).unwrap()["node"].clone();
    assert!(
        run(&mut session, "graph.node.set", json!({"node": add, "name": "name", "value": "count"})).is_err(),
        "it names no list: it works on the one linked in"
    );
    let name = run(&mut session, "graph.node.add", json!({"kind": "nameOf", "position": [0, 400]})).unwrap()["node"].clone();
    run(&mut session, "graph.link.add", json!({"from": {"node": name, "pin": "result"}, "to": {"node": add, "pin": "value"}})).unwrap();
    run(&mut session, "graph.variable.set", json!({"name": "count", "type": "number", "rename": "scores"})).unwrap();
    let graph = &session.graph().unwrap().graph;
    let id = u32::try_from(add.as_u64().unwrap()).unwrap();
    let get = graph.link_into(id, "list").map(|l| l.from.node).expect("the Get List stays linked in");
    assert_eq!(graph.value(get, "name"), Some(&json!("scores")), "its Get List follows the new name");
    assert_eq!(graph.value(get, "item"), Some(&json!(["number", "text"])), "and what the list now holds");
    assert_eq!(graph.value(id, "item"), Some(&json!(["number", "text"])), "and so does the node it feeds");
    assert!(graph.links.iter().all(|l| l.to.node != id || l.to.pin != "value"), "text no longer goes into a list of numbers");
    assert_eq!(graph.variable("scores").unwrap().start, json!([]), "text items do not fit numbers");

    // A property's shape and type change the same way.
    run(&mut session, "graph.property.add", json!({"name": "waves", "type": "wholeNumber", "shape": "map", "default": {"easy": 3}})).unwrap();
    run(&mut session, "graph.property.set", json!({"name": "waves", "shape": "list"})).unwrap();
    assert_eq!(session.graph().unwrap().graph.property("waves").unwrap().default, json!([]), "a map is no list, so the list starts empty");
}

#[test]
fn linking_a_list_into_a_list_node_gives_the_node_its_type_in_one_step() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "words", "type": "text", "shape": "list"})).unwrap();
    let get = run(&mut session, "graph.node.add", json!({"kind": "getList", "position": [0, 0]})).unwrap()["node"].clone();
    run(&mut session, "graph.node.set", json!({"node": get, "name": "item", "value": ["text"]})).unwrap();
    run(&mut session, "graph.node.set", json!({"node": get, "name": "name", "value": "words"})).unwrap();
    // A fresh For Each holds numbers; a number goes into nothing it has, so no link is lost.
    let each = run(&mut session, "graph.node.add", json!({"kind": "listForEach", "position": [200, 0]})).unwrap()["node"].clone();
    run(&mut session, "graph.link.add", json!({"from": {"node": get, "pin": "list"}, "to": {"node": each, "pin": "list"}})).unwrap();
    let graph = &session.graph().unwrap().graph;
    let id = u32::try_from(each.as_u64().unwrap()).unwrap();
    assert_eq!(graph.value(id, "item"), Some(&json!(["text", "text"])), "the node now goes through text");
    assert!(graph.links.iter().any(|l| l.to.node == id && l.to.pin == "list"), "and the list is linked");
    // Undo takes back both.
    run(&mut session, "edit.undo", Value::Null).unwrap();
    assert_eq!(session.graph().unwrap().graph.value(id, "item"), None);
}

#[test]
fn a_maps_key_type_changes_and_its_nodes_and_start_follow() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "waves", "type": "text", "shape": "map", "start": {"1": "one", "easy": "?"}})).unwrap();
    assert!(
        run(&mut session, "graph.variable.add", json!({"name": "bad", "type": "text", "shape": "map", "key": "wholeNumber", "start": {"easy": "?"}})).is_err(),
        "easy is no whole number"
    );
    // Set Map Value, with a Get Map of `waves` linked in.
    let set = run(&mut session, "graph.node.fromFile", json!({"variable": "waves", "position": [0, 0], "choice": 1})).unwrap()["node"].clone();
    run(&mut session, "graph.variable.set", json!({"name": "waves", "key": "wholeNumber"})).unwrap();
    let graph = &session.graph().unwrap().graph;
    let id = u32::try_from(set.as_u64().unwrap()).unwrap();
    assert_eq!(graph.value(id, "item"), Some(&json!(["text", "whole"])), "the node's key is a whole number now");
    assert_eq!(graph.variable("waves").unwrap().start, json!({}), "easy is no whole number, so the map starts empty");
    let (_, def) = graph.node_def(&bayleaf_script::visual::CATALOG, id).unwrap();
    assert_eq!(def.input("key").map(|p| p.ty), Some(bayleaf_graph::PinType::Int), "and its Key pin takes one");
    assert!(graph.link_into(id, "map").is_some(), "the Get Map stays linked in");
}

/// Moves its object to x = the `hp` field of `Goblin.bdata`, each step.
fn data_reader_wasm() -> Vec<u8> {
    wat::parse_str(
        r#"(module
            (import "bayleaf" "transform_get" (func $get (param i32)))
            (import "bayleaf" "transform_set" (func $set (param i32)))
            (import "bayleaf" "data_get" (func $data (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "Goblin.bdata")
            (data (i32.const 120) "hp")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param $dt f32)
              (call $get (i32.const 0))
              (drop (call $data (i32.const 100) (i32.const 12) (i32.const 120) (i32.const 2) (i32.const 64)))
              (f32.store (i32.const 0) (f32.load (i32.const 64)))
              (call $set (i32.const 0))))"#,
    )
    .unwrap()
}

#[test]
fn enums_are_made_read_and_written_inside_the_roots_and_give_a_property_its_choices() {
    let (registry, mut session, _, dir) = scripted_scene("enum", &data_reader_wasm());
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "asset.create", json!({"kind": "enum", "folder": ".", "name": "Difficulty"})).unwrap();
    assert_eq!(
        run(&mut session, "enum.get", json!({"path": "Difficulty.benum"})).unwrap()["values"].as_array().map(Vec::len),
        Some(2),
        "a new enum has names to rename"
    );
    run(&mut session, "enum.set", json!({"path": "Difficulty.benum", "values": ["Easy", "Normal", "Hard"]})).unwrap();
    assert_eq!(run(&mut session, "enum.get", json!({"path": "Difficulty.benum"})).unwrap()["values"], json!(["Easy", "Normal", "Hard"]));
    for bad in [json!(["Easy", "Easy"]), json!([" Easy"]), json!([""])] {
        assert!(run(&mut session, "enum.set", json!({"path": "Difficulty.benum", "values": bad})).is_err(), "{bad} was written");
    }
    assert!(run(&mut session, "enum.get", json!({"path": "Difficulty.bdata"})).is_err(), "not an enum file");

    // An enum of flags stays one when its names change without saying, and holds fewer names.
    run(&mut session, "asset.create", json!({"kind": "enum", "folder": ".", "name": "Elements"})).unwrap();
    let flags = |session: &mut Session| run(session, "enum.get", json!({"path": "Elements.benum"})).unwrap()["flags"].clone();
    assert_eq!(flags(&mut session), json!(false), "a new enum is one choice at a time");
    run(&mut session, "enum.set", json!({"path": "Elements.benum", "values": ["Fire", "Ice"], "flags": true})).unwrap();
    run(&mut session, "enum.set", json!({"path": "Elements.benum", "values": ["Fire", "Ice", "Poison"]})).unwrap();
    assert_eq!(flags(&mut session), json!(true), "left out, flags stay as they were");
    let many: Vec<String> = (0..=bayleaf_scene::enums::MAX_FLAGS).map(|i| format!("f{i}")).collect();
    assert!(run(&mut session, "enum.set", json!({"path": "Elements.benum", "values": many.clone()})).is_err(), "more flags than bits");
    run(&mut session, "enum.set", json!({"path": "Elements.benum", "values": many, "flags": false})).unwrap();
    assert_eq!(flags(&mut session), json!(false), "turned off when asked");

    // A data field takes its choices from it.
    let shape = json!({"fields": [{"name": "level", "type": "text", "default": "Normal", "choicesFrom": "Difficulty.benum"}]});
    run(&mut session, "data.shape.set", json!({"path": "Settings.bshape", "shape": shape})).unwrap();
    let shape = json!({"fields": [{"name": "speed", "type": "number", "default": 1.0, "choicesFrom": "Difficulty.benum"}]});
    assert!(run(&mut session, "data.shape.set", json!({"path": "Settings.bshape", "shape": shape})).is_err(), "a number takes no choices");
    // So does a visual script's text property.
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.property.add", json!({"name": "level", "type": "text"})).unwrap();
    run(&mut session, "graph.property.add", json!({"name": "speed", "type": "number"})).unwrap();
    run(&mut session, "graph.property.set", json!({"name": "level", "inspector": {"choicesFrom": "Difficulty.benum"}})).unwrap();
    assert!(run(&mut session, "graph.property.set", json!({"name": "speed", "inspector": {"choicesFrom": "Difficulty.benum"}})).is_err(), "a number property");
    let property = session.graph().unwrap().graph.property("level").unwrap().inspector.choices_from.clone();
    assert_eq!(property, "Difficulty.benum");

    // Agents read inside their read folders and write only inside their write folders.
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&elsewhere)).unwrap()));
    let before = std::fs::read_to_string(dir.join("Difficulty.benum")).unwrap();
    assert!(run(&mut session, "enum.get", json!({"path": dir.join("Difficulty.benum")})).is_ok());
    assert!(run(&mut session, "enum.set", json!({"path": dir.join("Difficulty.benum"), "values": ["A"]})).is_err());
    assert_eq!(std::fs::read_to_string(dir.join("Difficulty.benum")).unwrap(), before, "a refused write changes nothing");
    std::fs::remove_dir_all(&dir).ok();
}

/// engine-issues 24: through the commands, a data file's text goes past a script property's 1024
/// bytes, a list or map may be written as a plain array or object, and a refused value says which
/// and why; a path outside the roots is refused.
#[test]
fn data_commands_take_long_text_and_plain_maps_and_say_why_a_value_is_refused() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-data-long-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    let fields = json!([{"name": "start", "type": "text", "default": "start"}, {"name": "nodes", "type": "map:text:text", "default": {}}]);
    run(&mut session, "data.shape.set", json!({"path": "dialogue.bshape", "shape": {"fields": fields}})).unwrap();
    let shape = run(&mut session, "data.shape.get", json!({"path": "dialogue.bshape"})).unwrap();
    assert_eq!(shape["shape"]["fields"][1]["default"], json!({"map": {}}), "a plain {{}} default is an empty map");

    let long = "ą".repeat(600);
    run(&mut session, "data.set", json!({"path": "kowal.bdata", "data": {"shape": "dialogue.bshape", "values": {"nodes": {"start": long}}}})).unwrap();
    let read = run(&mut session, "data.get", json!({"path": "kowal.bdata"})).unwrap();
    assert_eq!(read["fields"][1]["value"]["map"]["start"], json!(long), "a 1200-byte line is kept: {read}");
    assert_eq!(read["problems"], json!([]));
    run(&mut session, "data.field.set", json!({"path": "kowal.bdata", "name": "nodes", "value": {"map": {"start": "Hi", "end": long}}})).unwrap();

    let too_long = "x".repeat(bayleaf_scene::data::MAX_TEXT + 1);
    let refused = run(&mut session, "data.set", json!({"path": "kowal.bdata", "data": {"shape": "dialogue.bshape", "values": {"nodes": {"start": too_long}}}}));
    let said = refused.unwrap_err().to_string();
    assert!(said.contains("nodes") && said.contains("bytes") && said.contains(&bayleaf_scene::data::MAX_TEXT.to_string()), "{said}");
    let said = run(&mut session, "data.field.set", json!({"path": "kowal.bdata", "name": "nodes", "value": {"start": 5}})).unwrap_err().to_string();
    assert!(said.contains("nodes") && said.contains("\"start\""), "the key whose value does not fit is named: {said}");
    assert_eq!(
        run(&mut session, "data.get", json!({"path": "kowal.bdata"})).unwrap()["fields"][1]["value"]["map"]["start"],
        "Hi",
        "a refused change writes nothing"
    );

    // Outside the roots, refused.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    assert!(run(&mut session, "data.set", json!({"path": "../outside.bdata", "data": {"shape": "", "values": {}}})).is_err());
    assert!(!dir.parent().unwrap().join("outside.bdata").exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn data_files_change_through_commands_and_play_reads_them_as_saved_never_writing() {
    let (registry, mut session, id, dir) = scripted_scene("data", &data_reader_wasm());
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    let x = |session: &Session| {
        let id = bayleaf_core::StableId::parse_hex(&id).unwrap();
        session.scene().component(id, "transform").unwrap()["position"][0].as_f64().unwrap()
    };
    run(&mut session, "asset.create", json!({"kind": "dataShape", "folder": ".", "name": "Enemy"})).unwrap();
    run(&mut session, "data.shape.set", json!({"path": "Enemy.bshape", "shape": {"fields": [{"name": "hp", "type": "number", "default": 100.0}]}})).unwrap();
    run(&mut session, "asset.create", json!({"kind": "dataFile", "folder": ".", "name": "Goblin"})).unwrap();
    run(&mut session, "data.set", json!({"path": "Goblin.bdata", "data": {"shape": "Enemy.bshape"}})).unwrap();
    let read = run(&mut session, "data.get", json!({"path": "Goblin.bdata"})).unwrap();
    assert_eq!((read["fields"][0]["value"].clone(), read["fields"][0]["set"].clone()), (json!(100.0), json!(false)), "the shape's default, not set");
    run(&mut session, "data.field.set", json!({"path": "Goblin.bdata", "name": "hp", "value": 40.0})).unwrap();
    assert!(run(&mut session, "data.field.set", json!({"path": "Goblin.bdata", "name": "speed", "value": 1.0})).is_err(), "a field the shape lacks");
    assert!(run(&mut session, "data.field.set", json!({"path": "Goblin.bdata", "name": "hp", "value": "lots"})).is_err(), "a value of another type");
    assert!(
        run(&mut session, "data.shape.set", json!({"path": "Enemy.bshape", "shape": {"fields": [{"name": "hp", "type": "number", "default": "x"}]}})).is_err()
    );

    // A shape that names a Create menu path is listed, and a data file made from the entry names it.
    assert_eq!(run(&mut session, "data.shape.menus", json!({})).unwrap()["shapes"], json!([]), "no shape names a menu yet");
    let menu = json!({"path": "Enemy.bshape", "shape": {"fields": [{"name": "hp", "type": "number", "default": 100.0}], "menu": "Enemies / Enemy", "description": "A foe"}});
    run(&mut session, "data.shape.set", menu).unwrap();
    assert_eq!(
        run(&mut session, "data.shape.menus", json!({})).unwrap()["shapes"],
        json!([{"path": "Enemy.bshape", "menu": "Enemies/Enemy", "description": "A foe"}])
    );
    run(&mut session, "asset.create", json!({"kind": "dataFile", "folder": ".", "name": "Orc", "shape": "Enemy.bshape"})).unwrap();
    assert_eq!(run(&mut session, "data.get", json!({"path": "Orc.bdata"})).unwrap()["fields"][0]["value"], json!(100.0), "made of its shape");
    for (kind, shape) in [("dataFile", "Missing.bshape"), ("dataFile", "Goblin.bdata"), ("scene", "Enemy.bshape")] {
        let made = run(&mut session, "asset.create", json!({"kind": kind, "folder": ".", "name": "Refused", "shape": shape}));
        assert!(made.is_err(), "{kind} of {shape} was made");
    }
    assert!(!dir.join("Refused.bdata").exists() && !dir.join("Refused.bscene").exists(), "a refused create writes nothing");
    assert!(
        run(&mut session, "data.shape.set", json!({"path": "Enemy.bshape", "shape": {"fields": [], "menu": "a/b/c/d/e"}})).is_err(),
        "a menu path too deep"
    );

    // Play reads the file as it was saved when play started; a change while playing waits for the
    // next play, and play itself never writes the file.
    run(&mut session, "play.start", Value::Null).unwrap();
    run(&mut session, "play.step", json!({"seconds": 0.1})).unwrap();
    assert_eq!(x(&session), 40.0);
    run(&mut session, "data.field.set", json!({"path": "Goblin.bdata", "name": "hp", "value": 7.0})).unwrap();
    let saved = std::fs::read_to_string(dir.join("Goblin.bdata")).unwrap();
    run(&mut session, "play.step", json!({"seconds": 0.1})).unwrap();
    assert_eq!(x(&session), 40.0, "still the value play started with");
    run(&mut session, "play.stop", Value::Null).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("Goblin.bdata")).unwrap(), saved, "play wrote nothing");
    run(&mut session, "play.start", Value::Null).unwrap();
    run(&mut session, "play.step", json!({"seconds": 0.1})).unwrap();
    assert_eq!(x(&session), 7.0, "the next play reads the change");
    run(&mut session, "play.stop", Value::Null).unwrap();

    run(&mut session, "data.field.set", json!({"path": "Goblin.bdata", "name": "hp", "value": null})).unwrap();
    assert_eq!(run(&mut session, "data.get", json!({"path": "Goblin.bdata"})).unwrap()["fields"][0]["value"], json!(100.0), "back to the default");

    // Agents read inside their read folders and write only inside their write folders.
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&elsewhere)).unwrap()));
    let before = std::fs::read_to_string(dir.join("Goblin.bdata")).unwrap();
    assert!(run(&mut session, "data.get", json!({"path": dir.join("Goblin.bdata")})).is_ok());
    assert!(run(&mut session, "data.field.set", json!({"path": dir.join("Goblin.bdata"), "name": "hp", "value": 1.0})).is_err());
    assert!(run(&mut session, "data.shape.set", json!({"path": dir.join("Enemy.bshape"), "shape": {"fields": []}})).is_err());
    assert_eq!(std::fs::read_to_string(dir.join("Goblin.bdata")).unwrap(), before, "a refused write changes nothing");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_starting_point_gives_a_new_project_its_modules_and_first_scene() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-starts-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    let refused = registry.execute(&mut session, "project.new", &json!({"path": dir.join("A"), "start": "nope"}));
    assert!(refused.is_err_and(|e| e.to_string().contains("2d")), "an unknown starting point is refused, naming the ones there are");
    assert!(!dir.join("A").exists(), "and nothing is written");

    registry.execute(&mut session, "project.new", &json!({"path": dir.join("Flat"), "start": "2d"})).unwrap();
    let listed = registry.execute(&mut session, "project.modules", &Value::Null).unwrap();
    let on: Vec<&str> = listed["modules"].as_array().unwrap().iter().filter(|m| m["on"] == true).filter_map(|m| m["id"].as_str()).collect();
    let start = listed["starts"].as_array().unwrap().iter().find(|s| s["id"] == "2d").expect("project.modules lists the starting points");
    assert_eq!(json!(on), start["modules"], "the project starts with the starting point's modules");
    let scene = session.scene();
    let camera = scene.world_matrices().into_iter().find_map(|(id, _)| scene.component(id, "camera").ok()).expect("the 2D scene has a camera");
    assert!(camera["projection"] == "orthographic" && camera["pixelsPerUnit"].as_f64().is_some_and(|p| p > 0.0), "seen in whole pixels: {camera}");
    let sprites = scene.world_matrices().into_iter().filter(|(id, _)| scene.component(*id, "sprite").is_ok()).count();
    assert!(sprites > 0, "drawn as sprites");

    // Modules given with a starting point win over its own.
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir.join("Own"), "start": "largeWorld", "modules": []})).unwrap();
    let listed = registry.execute(&mut session, "project.modules", &Value::Null).unwrap();
    assert!(listed["modules"].as_array().unwrap().iter().all(|m| m["on"] == false));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_starting_point_without_a_sample_refuses_one_and_writes_nothing() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-no-sample-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    let refused = registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty", "sample": true}));
    assert!(refused.is_err_and(|e| e.to_string().contains("no sample")), "the Empty starting point has no sample");
    assert!(!dir.exists(), "and nothing is written");
}

/// Makes a project from a starting point with its sample, then plays it holding `keys` for a second
/// and a half: the Player goes right, the first of the objects named `pickup` it reaches goes, and
/// the camera follows. Returns the session, still playing, and the Player.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn play_sample(start: &str, pickup: &str, keys: &[&str]) -> (CommandRegistry, Session, bayleaf_core::StableId, std::path::PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-sample-{start}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    let made = registry.execute(&mut session, "project.new", &json!({"path": dir, "start": start, "sample": true})).unwrap();
    assert!(made["scene"].as_str().is_some_and(|s| s.ends_with("sample.bscene")), "the sample's scene opens: {made}");
    let find =
        |session: &Session, name: &str| session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name));
    let count = |session: &Session| session.scene().world_matrices().into_iter().filter(|(id, _)| session.scene().name(*id) == Some(pickup)).count();
    let x = |session: &Session, id| session.scene().component(id, "transform").unwrap()["position"][0].as_f64().unwrap();
    let player = find(&session, "Player").expect("the sample has a Player");
    let camera = find(&session, "Camera").expect("and a camera");
    let pickups = count(&session);
    let (player_x, camera_x) = (x(&session, player), x(&session, camera));

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    registry.execute(&mut session, "play.input", &json!({ "keys": keys })).unwrap();
    for _ in 0..3 {
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    }
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    assert!(session.console().iter().all(|l| l.level != crate::Level::Error), "{:?}", session.console());
    assert!(x(&session, player) > player_x + 1.0, "{start}: the Move actions take the Player right");
    assert!(count(&session) < pickups, "{start}: the {pickup} in its way is collected");
    assert!(x(&session, camera) > camera_x + 0.5, "{start}: the camera follows");
    (registry, session, player, dir)
}

#[cfg(feature = "physics")]
#[test]
fn the_3d_sample_rolls_its_ball_to_a_gem() {
    let (registry, mut session, _, dir) = play_sample("3d", "Gem", &["D"]);
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics2d")]
#[test]
fn the_2d_sample_walks_to_a_coin_and_jumps_only_from_the_ground() {
    let (registry, mut session, player, dir) = play_sample("2d", "Coin", &["D"]);
    let y = |session: &Session| session.scene().component(player, "transform").unwrap()["position"][1].as_f64().unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
    let standing = y(&session);
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.2})).unwrap();
    let rising = y(&session);
    assert!(rising > standing + 0.5, "Jump lifts the Player off the ground: {standing} to {rising}");
    // In the air, Jump does nothing more.
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    assert!((y(&session) - standing).abs() < 0.1, "and it lands where it stood");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_module_a_project_turns_off_leaves_its_commands_and_play_but_its_data_stays() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-modules-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    assert!(registry.execute(&mut session, "project.modules.set", &json!({"modules": []})).is_err(), "outside a project there is no list to change");
    registry.execute(&mut session, "project.new", &json!({"path": dir, "modules": ["audio"]})).unwrap();
    let on = |session: &mut Session, id: &str| {
        let listed = registry.execute(session, "project.modules", &Value::Null).unwrap();
        listed["modules"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["on"].as_bool().unwrap()
    };
    assert!(!on(&mut session, "physics") && on(&mut session, "audio"), "a new project starts with the modules it was given");

    // Its commands refuse, naming the module, and show as unavailable.
    let refused = registry.execute(&mut session, "physics.raycast", &json!({"from": [0, 0, 0], "direction": [0, -1, 0]}));
    assert!(matches!(&refused, Err(CommandError::Disabled { reason, .. }) if reason.to_string().contains("Physics")), "{refused:?}");
    assert!(registry.list(&session).iter().any(|c| c.id == "physics.raycast" && !c.enabled));
    let object = create(&registry, &mut session, json!({"name": "Crate"}));
    let add = |session: &mut Session, component: &str| registry.execute(session, "scene.component.add", &json!({"id": object, "component": component}));
    assert!(add(&mut session, "rigidBody").is_err_and(|e| e.to_string().contains("Physics")), "its components are not added");
    add(&mut session, "audioSource").unwrap();

    // Data added while it was on stays when it goes off, and is reported.
    registry.execute(&mut session, "project.modules.set", &json!({"modules": ["physics", "audio"]})).unwrap();
    assert!(registry.list(&session).iter().any(|c| c.id == "physics.raycast" && c.enabled), "a module turned on later adds its commands at once");
    add(&mut session, "rigidBody").unwrap();
    let off = registry.execute(&mut session, "project.modules.set", &json!({"modules": ["audio"]})).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&object).unwrap();
    assert!(session.scene().component(id, "rigidBody").is_ok(), "turning a module off keeps its data");
    let problems = off["problems"].as_array().unwrap();
    assert!(problems.iter().filter_map(Value::as_str).any(|p| p.contains("Rigid Body") && p.contains("Physics")), "{off}");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!(session.console().iter().any(|line| line.text.contains("Rigid Body")), "play mode says what it leaves out");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    // The list is the project's: it is in the file, and a project file without one uses every module.
    let mut reopened = Session::default();
    registry.execute(&mut reopened, "project.open", &json!({"path": dir})).unwrap();
    assert!(!on(&mut reopened, "physics"));
    assert!(registry.execute(&mut reopened, "project.modules.set", &json!({"modules": ["teleport"]})).is_err());
    let tiles = registry.execute(&mut reopened, "project.modules.set", &json!({"modules": ["audio", "tilemap"]})).unwrap();
    assert!(tiles["added"].as_array().unwrap().iter().any(|m| m == "render2d"), "a module comes with what it needs: {tiles}");
    assert!(on(&mut reopened, "render2d") && on(&mut reopened, "tilemap"));
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    written.as_object_mut().unwrap().remove("modules");
    written["version"] = json!(10);
    std::fs::write(&file, written.to_string()).unwrap();
    let mut old = Session::default();
    registry.execute(&mut old, "project.open", &json!({"path": dir})).unwrap();
    assert!(crate::modules::MODULES.iter().all(|m| on(&mut old, m.id)), "a project from before modules uses them all");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn views_draw_with_the_drawing_modules_a_project_has_on_and_older_lists_keep_both() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    assert_eq!(crate::draw_paths(&session).makers().len(), crate::DRAW_PATHS.len(), "outside a project every path draws");
    let dir = std::env::temp_dir().join(format!("bayleaf-draw-modules-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    assert_eq!(crate::draw_paths(&session).modules, ["render2d"], "a 2D project draws sprites only");
    let object = create(&registry, &mut session, json!({"name": "Box"}));
    let add = |session: &mut Session, component: &str| registry.execute(session, "scene.component.add", &json!({"id": object, "component": component}));
    assert!(add(&mut session, "mesh").is_err_and(|e| e.to_string().contains("3D Drawing")), "meshes wait for 3D Drawing");
    assert!(registry.execute(&mut session, "animation.get", &json!({"id": object})).is_err(), "so do model animations");
    add(&mut session, "sprite").unwrap();

    // A list written before the drawing modules existed gains both: they always drew then.
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    written["modules"] = json!(["physics", "audio"]);
    written["version"] = json!(11);
    std::fs::write(&file, written.to_string()).unwrap();
    let mut old = Session::default();
    registry.execute(&mut old, "project.open", &json!({"path": dir})).unwrap();
    assert_eq!(crate::draw_paths(&old).modules, ["render3d", "render2d"], "an older project draws as it did");
    assert!(crate::modules::is_on(&old, "physics") && !crate::modules::is_on(&old, "gameplay"), "and keeps its other choices");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn every_module_names_components_nodes_and_commands_that_exist() {
    let registry = CommandRegistry::with_builtins();
    let components = bayleaf_scene::registry::ComponentRegistry::builtin();
    for module in crate::modules::MODULES {
        for name in module.components {
            assert!(components.find(name).is_some(), "{} names the component {name}, which there is not", module.id);
        }
        for kind in module.nodes {
            assert!(bayleaf_script::visual::CATALOG.nodes.iter().any(|n| n.kind == *kind), "{} names the node {kind}, which there is not", module.id);
        }
        for id in module.commands {
            assert!(registry.get(id).is_some(), "{} names the command {id}, which there is not", module.id);
        }
    }
}

#[cfg(feature = "physics2d")]
#[test]
fn a_tile_set_cut_from_an_image_paints_a_floor_that_holds_a_body_up() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-tiles-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    // Four tiles of 8 by 8 pixels, two across and two down.
    let image = bayleaf_render::Image { width: 16, height: 16, pixels: vec![200; 16 * 16 * 4] };
    image.write_png(&dir.join("assets").join("tiles.png")).unwrap();
    let made = registry.execute(&mut session, "tileset.create", &json!({"image": "assets/tiles.png", "tileSize": [8, 8]})).unwrap();
    assert_eq!((made["relative"].as_str(), made["columns"].as_u64(), made["rows"].as_u64()), (Some("assets/tiles.btileset"), Some(2), Some(2)));
    assert!(
        registry.execute(&mut session, "tileset.create", &json!({"image": "assets/tiles.png", "tileSize": [8, 8]})).is_err(),
        "not over a tile set already there"
    );
    registry.execute(&mut session, "tileset.solid.set", &json!({"path": "assets/tiles.btileset", "tiles": [3, 0], "solid": true})).unwrap();
    let solid = registry.execute(&mut session, "tileset.solid.set", &json!({"path": "assets/tiles.btileset", "tiles": [3], "solid": false})).unwrap();
    assert_eq!(solid["solid"], json!([0]));
    assert!(
        registry.execute(&mut session, "tileset.solid.set", &json!({"path": "assets/tiles.btileset", "tiles": [4], "solid": true})).is_err(),
        "no fifth tile"
    );

    let ground = create(&registry, &mut session, json!({"name": "Floor"}));
    registry.execute(&mut session, "scene.component.add", &json!({"id": ground, "component": "tileMap"})).unwrap();
    let map = json!({"tileSet": "assets/tiles.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "layer": 0, "order": 0, "cells": []});
    registry.execute(&mut session, "scene.component.set", &json!({"id": ground, "component": "tileMap", "value": map})).unwrap();
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": ground, "component": "transform", "value": {"position": [0, -10, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}),
        )
        .unwrap();
    let painted = registry.execute(&mut session, "tilemap.paint", &json!({"id": ground, "tile": 0, "from": [-6, -1], "to": [6, -1]})).unwrap();
    assert_eq!(painted["painted"], 13);
    assert!(registry.execute(&mut session, "tilemap.paint", &json!({"id": ground, "tile": 4, "cells": [[0, 0]]})).is_err(), "a tile past the set's last");
    registry.execute(&mut session, "tilemap.paint", &json!({"id": ground, "tile": null, "cells": [[6, -1]]})).unwrap();
    let row = registry.execute(&mut session, "tilemap.cells", &json!({"id": ground, "from": [5, -1], "to": [7, -1]})).unwrap();
    assert_eq!(row["cells"], json!([[5, -1, 0]]), "the emptied cell is gone");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(
        registry.execute(&mut session, "tilemap.cells", &json!({"id": ground, "from": [6, -1], "to": [6, -1]})).unwrap()["cells"],
        json!([[6, -1, 0]]),
        "painting undoes"
    );

    // A box over the floor falls onto it in play.
    let crate_id = create(&registry, &mut session, json!({"name": "Box"}));
    for (component, value) in [
        ("rigidBody2d", json!({"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": true})),
        ("collider2d", json!({"shape": "box", "size": [1, 1], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false})),
    ] {
        registry.execute(&mut session, "scene.component.add", &json!({"id": crate_id, "component": component})).unwrap();
        registry.execute(&mut session, "scene.component.set", &json!({"id": crate_id, "component": component, "value": value})).unwrap();
    }
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": crate_id, "component": "transform", "value": {"position": [0.5, -7, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}),
        )
        .unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    for _ in 0..4 {
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    }
    let id = bayleaf_core::StableId::parse_hex(&crate_id).unwrap();
    let y = session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position[1];
    assert!((y + 9.5).abs() < 0.05, "the box rests on the painted floor (top at -10): {y}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    // Agents read and write tile sets only inside their folders.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let elsewhere = std::env::temp_dir().join("elsewhere.btileset");
    assert!(registry.execute(&mut session, "tileset.get", &json!({"path": elsewhere})).is_err());
    assert!(registry.execute(&mut session, "tileset.create", &json!({"image": "assets/tiles.png", "path": elsewhere})).is_err());
    assert!(!elsewhere.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_set_s_joined_groups_and_animated_tiles_are_set_by_command_and_painting_with_a_group_undoes_in_one_step() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-joined-tiles-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    // 64 tiles of 2 by 2 pixels.
    let image = bayleaf_render::Image { width: 16, height: 16, pixels: vec![200; 16 * 16 * 4] };
    image.write_png(&dir.join("assets").join("ground.png")).unwrap();
    registry.execute(&mut session, "tileset.create", &json!({"image": "assets/ground.png", "tileSize": [2, 2]})).unwrap();
    let path = "assets/ground.btileset";
    let made =
        registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Grass", "kind": "sides", "first": 8, "tiles": [[0, 63]]})).unwrap();
    assert_eq!(made["group"]["tiles"].as_array().map(Vec::len), Some(16), "the 16 patterns from tile 8");
    assert_eq!(made["group"]["tiles"][0], json!([0, 63]), "a pattern given takes its own tile over the laid-out one");
    assert!(
        registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Big", "kind": "sidesAndCorners", "first": 20})).is_err(),
        "47 tiles from 20 run past the 64th"
    );
    let frames = json!([{"tile": 1, "seconds": 0.5}, {"tile": 2, "seconds": 0.5}]);
    let animated = registry.execute(&mut session, "tileset.animation.set", &json!({"path": path, "tile": 1, "frames": frames})).unwrap();
    assert_eq!(animated["animated"], json!([1]));
    assert!(registry.execute(&mut session, "tileset.animation.set", &json!({"path": path, "tile": 1, "frames": [{"tile": 99, "seconds": 1}]})).is_err());
    let set = registry.execute(&mut session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"].clone();
    assert_eq!((set["groups"][0]["name"].as_str(), set["animated"][0]["tile"].as_u64()), (Some("Grass"), Some(1)), "{set}");

    let map = json!({"tileSet": path, "cellSize": [1, 1], "color": [1, 1, 1, 1]});
    let ground = create(&registry, &mut session, json!({"name": "Ground", "components": {"tileMap": map}}));
    let before = session.scene().to_doc();
    let painted = registry.execute(&mut session, "tilemap.joined.paint", &json!({"id": ground, "group": "Grass", "from": [0, 0], "to": [3, 0]})).unwrap();
    assert_eq!(painted["changed"], 4);
    let cells = registry.execute(&mut session, "tilemap.cells", &json!({"id": ground})).unwrap()["cells"].clone();
    let tiles: Vec<u64> = cells.as_array().unwrap().iter().map(|c| c[2].as_u64().unwrap()).collect();
    assert_ne!(tiles[0], tiles[1], "an end and a middle of the row differ: {tiles:?}");
    assert_eq!(tiles[1], tiles[2], "the two middles match");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before, "the painting undoes in one step");
    assert!(registry.execute(&mut session, "tileset.group.remove", &json!({"path": path, "name": "Nothing"})).is_err(), "a group the set does not have");
    assert_eq!(registry.execute(&mut session, "tileset.group.remove", &json!({"path": path, "name": "Grass"})).unwrap()["groups"], json!([]));
    registry.execute(&mut session, "tileset.animation.set", &json!({"path": path, "tile": 1, "frames": []})).unwrap();
    assert!(registry.execute(&mut session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"].get("animated").is_none(), "no frames: not animated");

    // Agents change tile sets only inside their folders.
    let elsewhere = std::env::temp_dir().join(format!("bayleaf-elsewhere-joined-{}.btileset", std::process::id()));
    let mut outside = bayleaf_scene::tiles::TileSet::cut("assets/ground.png", 16, 16, [2, 2]).unwrap();
    outside.groups.push(bayleaf_scene::tiles::TileGroup::laid_out("G", bayleaf_scene::tiles::JoinKind::Sides, 0, 64).unwrap());
    outside.save(&elsewhere).unwrap();
    let text = std::fs::read_to_string(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    for (command, params) in [
        ("tileset.group.set", json!({"path": elsewhere, "name": "H", "kind": "sides", "first": 0})),
        ("tileset.group.remove", json!({"path": elsewhere, "name": "G"})),
        ("tileset.animation.set", json!({"path": elsewhere, "tile": 0, "frames": [{"tile": 1, "seconds": 1}]})),
    ] {
        assert!(registry.execute(&mut session, command, &params).is_err(), "{command} outside the folders");
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), text, "{command} left it as it was");
    }
    std::fs::remove_file(&elsewhere).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn one_way_tiles_are_set_by_command_are_solid_and_stop_being_one_way_when_no_longer_solid() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-one-way-tiles-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    let image = bayleaf_render::Image { width: 16, height: 16, pixels: vec![200; 16 * 16 * 4] };
    image.write_png(&dir.join("assets").join("ledges.png")).unwrap();
    registry.execute(&mut session, "tileset.create", &json!({"image": "assets/ledges.png", "tileSize": [8, 8]})).unwrap();
    let path = "assets/ledges.btileset";
    let set = registry.execute(&mut session, "tileset.oneWay.set", &json!({"path": path, "tiles": [2, 1], "oneWay": true, "angle": 90})).unwrap();
    assert_eq!(set["oneWay"], json!([{"tile": 1, "angle": 90.0}, {"tile": 2, "angle": 90.0}]));
    assert_eq!(set["solid"], json!([1, 2]), "one-way tiles are solid");
    assert!(registry.execute(&mut session, "tileset.oneWay.set", &json!({"path": path, "tiles": [4], "oneWay": true})).is_err(), "no fifth tile");
    let fewer = registry.execute(&mut session, "tileset.oneWay.set", &json!({"path": path, "tiles": [2], "oneWay": false})).unwrap();
    assert_eq!((fewer["oneWay"].as_array().map(Vec::len), &fewer["solid"]), (Some(1), &json!([1, 2])), "still solid, from every side");
    registry.execute(&mut session, "tileset.solid.set", &json!({"path": path, "tiles": [1], "solid": false})).unwrap();
    let read = registry.execute(&mut session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"].clone();
    assert!(read.get("oneWay").is_none(), "a tile no longer solid is no longer one-way: {read}");

    let elsewhere = std::env::temp_dir().join(format!("bayleaf-elsewhere-one-way-{}.btileset", std::process::id()));
    bayleaf_scene::tiles::TileSet::cut("assets/ledges.png", 16, 16, [8, 8]).unwrap().save(&elsewhere).unwrap();
    let text = std::fs::read_to_string(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    assert!(registry.execute(&mut session, "tileset.oneWay.set", &json!({"path": elsewhere, "tiles": [0], "oneWay": true})).is_err(), "outside the folders");
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), text);
    std::fs::remove_file(&elsewhere).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hexagon_groups_paint_on_hexagonal_maps_and_a_group_s_variants_and_joins_are_kept_until_given_or_their_group_goes() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-hex-groups-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    // 128 tiles of 2 by 2 pixels.
    let image = bayleaf_render::Image { width: 32, height: 16, pixels: vec![200; 32 * 16 * 4] };
    image.write_png(&dir.join("assets").join("hills.png")).unwrap();
    registry.execute(&mut session, "tileset.create", &json!({"image": "assets/hills.png", "tileSize": [2, 2]})).unwrap();
    let path = "assets/hills.btileset";
    let variants = json!([{"pattern": 0, "tile": 100, "weight": 1.5}]);
    let hills =
        registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Hills", "kind": "hex", "first": 0, "variants": variants})).unwrap();
    assert_eq!(hills["group"]["tiles"].as_array().map(Vec::len), Some(64), "the 64 patterns from tile 0");
    registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Sea", "kind": "hex", "first": 64})).unwrap();
    registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Hills", "kind": "hex", "first": 0, "joins": ["Sea"]})).unwrap();
    let again = registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Hills", "kind": "hex", "first": 0})).unwrap();
    assert_eq!((&again["group"]["variants"], &again["group"]["joins"]), (&variants, &json!(["Sea"])), "kept when not given");
    assert!(
        registry.execute(&mut session, "tileset.group.set", &json!({"path": path, "name": "Hills", "kind": "hex", "joins": ["Hills"]})).is_err(),
        "a group does not join itself"
    );

    let map = json!({"tileSet": path, "cellSize": [1, 1], "color": [1, 1, 1, 1], "grid": "hexPointyTop"});
    let ground = create(&registry, &mut session, json!({"name": "Ground", "components": {"tileMap": map}}));
    registry.execute(&mut session, "tilemap.joined.paint", &json!({"id": ground, "group": "Sea", "cells": [[1, 0]]})).unwrap();
    registry.execute(&mut session, "tilemap.joined.paint", &json!({"id": ground, "group": "Hills", "cells": [[0, 0]]})).unwrap();
    let cells = registry.execute(&mut session, "tilemap.cells", &json!({"id": ground})).unwrap()["cells"].clone();
    assert_eq!(cells, json!([[0, 0, 1], [1, 0, 64]]), "the hill joins the sea east of it (pattern 1), the sea keeps its own edge");
    let square =
        create(&registry, &mut session, json!({"name": "Square", "components": {"tileMap": {"tileSet": path, "cellSize": [1, 1], "color": [1, 1, 1, 1]}}}));
    assert!(
        registry.execute(&mut session, "tilemap.joined.paint", &json!({"id": square, "group": "Hills", "cells": [[0, 0]]})).is_err(),
        "not on a square grid"
    );

    registry.execute(&mut session, "tileset.group.remove", &json!({"path": path, "name": "Sea"})).unwrap();
    let set = registry.execute(&mut session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"].clone();
    assert!(set["groups"][0].get("joins").is_none(), "a group removed is no longer joined: {set}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_project_from_a_newer_editor_says_it_is_newer_rather_than_failing_on_a_field() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-newer-project-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Newer");
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    let file = crate::project_cmds::project_file_in(&project).unwrap();
    let mut text: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    // A later version may change what a field holds, as version 13 did to multisampling.
    text["version"] = json!(text["version"].as_u64().unwrap() + 1);
    text["settings"]["graphics"]["multisampling"] = json!({"samples": 4});
    std::fs::write(&file, text.to_string()).unwrap();
    let refused = registry.execute(&mut Session::default(), "project.open", &json!({"path": project})).unwrap_err().to_string();
    assert!(refused.contains("newer than this program reads"), "{refused}");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn export_takes_a_player_holding_the_project_modules_and_warns_of_parts_left_out() {
    use crate::export::{Platform, ScriptMode};
    let registry = CommandRegistry::with_builtins();
    let base = std::env::temp_dir().join(format!("bayleaf-export-modules-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).unwrap();
    // A stand-in for the 2D set's player: this build's formats, and only the 2D game's modules.
    let player = base.join("player-2d");
    let held = ["render2d", "lights2d", "tilemap", "animation2d", "physics2d", "audio", "gameplay"];
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS, &crate::modules::mark_of(&held)].concat()).unwrap();
    let check = |session: &mut Session| {
        registry.execute(session, "project.export.check", &json!({"platform": Platform::current(), "mode": ScriptMode::Interpreted, "player": player})).unwrap()
    };
    let messages = |report: &Value, severity: &str| -> Vec<String> {
        report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == severity).map(|f| f["message"].as_str().unwrap().to_owned()).collect()
    };

    let mut flat = Session::default();
    let flat_project = base.join("Flat");
    registry.execute(&mut flat, "project.new", &json!({"path": flat_project, "start": "2d"})).unwrap();
    let report = check(&mut flat);
    assert_eq!(report["ready"], true, "a 2D game plays in the 2D player: {report}");
    assert!(messages(&report, "note").iter().any(|n| n.contains("2D Drawing")), "the report says which modules the player holds: {report}");

    // A 3D game is refused that player, naming what it lacks.
    let mut lit = Session::default();
    registry.execute(&mut lit, "project.new", &json!({"path": base.join("Lit"), "start": "3d"})).unwrap();
    let report = check(&mut lit);
    assert_eq!(report["ready"], false);
    assert!(messages(&report, "error").iter().any(|e| e.contains("built without") && e.contains("3D Drawing")), "{report}");

    // A 2D game may keep a 3D part with 3D Drawing turned off: the export warns that the game leaves it out.
    let main = flat_project.join("scenes/main.bscene");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&main).unwrap()).unwrap();
    doc["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "5e1f0a2b3c4d5e6f708192a3b4c5d6e7", "components": {"name": "Statue", "mesh": {"model": "shapes/Cube.glb"}}}));
    std::fs::write(&main, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let report = check(&mut flat);
    assert!(messages(&report, "warning").iter().any(|w| w.contains("main.bscene") && w.contains("3D Drawing")), "{report}");
    std::fs::remove_dir_all(&base).ok();
}

/// Project Settings > Import: files brought in start with the project's defaults, files already in
/// the project keep theirs until the defaults are applied to their folder, and applying writes only
/// inside the confinement.
#[test]
fn files_brought_in_start_with_the_projects_import_defaults() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-import-defaults-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let (project, outside) = (base.join("Game"), base.join("outside"));
    registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(project.join("art")).unwrap();
    // Already in the project, read with the engine's defaults: smooth.
    bayleaf_render::Image { width: 6, height: 4, pixels: vec![200; 96] }.write_png(&project.join("art/old.png")).unwrap();
    bayleaf_render::Image { width: 8, height: 8, pixels: vec![90; 256] }.write_png(&outside.join("hero.png")).unwrap();
    let sharp = |session: &mut Session, path: &str| {
        let got = registry.execute(session, "asset.importSettings.get", &json!({"path": path})).unwrap();
        (got["settings"]["image"]["sharp"].as_bool().unwrap_or(false), got["settings"]["image"]["compression"].as_str().unwrap_or("").to_owned())
    };
    assert!(!sharp(&mut session, "art/old.png").0);

    // A pixel-art project: sharp pixels and block compression for every image brought in.
    let mut settings = registry.execute(&mut session, "project.settings", &json!({})).unwrap()["settings"].clone();
    settings["import"]["image"] = json!({"mipmaps": false, "sharp": true, "compression": "bc3"});
    registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).unwrap();
    let bad = settings_with(&settings, json!({"model": {"scale": -1.0, "upAxis": "y"}}));
    assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": bad})).is_err(), "defaults are checked as a file's settings are");
    registry.execute(&mut session, "asset.import", &json!({"files": [outside.join("hero.png")], "folder": "art"})).unwrap();
    assert_eq!(sharp(&mut session, "art/hero.png"), (true, "bc3".to_owned()), "a file brought in starts with the defaults");
    assert!(!sharp(&mut session, "art/old.png").0, "a file already there keeps its settings");

    // Applied to a folder the project's agent may only read, nothing is written.
    let (inside, scenes) = (project.clone(), project.join("scenes"));
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&scenes)).unwrap()));
    assert!(registry.execute(&mut session, "asset.importSettings.applyDefaults", &json!({"folder": "art"})).is_err());
    assert!(!bayleaf_render::assets::import::settings_path(&project.join("art/old.png")).exists());
    session.set_confinement(None);

    let applied = registry.execute(&mut session, "asset.importSettings.applyDefaults", &json!({"folder": "art", "kinds": ["image"]})).unwrap();
    let changed: Vec<&str> = applied["changed"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert_eq!(changed, ["art/old.png"], "only the file whose settings differ");
    assert!(applied["changed"][0]["note"].as_str().is_some_and(|n| n.contains("multiples of 4")), "a 6 x 4 image cannot be block-compressed");
    assert_eq!(sharp(&mut session, "art/old.png"), (true, "none".to_owned()));
    assert!(registry.execute(&mut session, "asset.importSettings.applyDefaults", &json!({"kinds": ["texture"]})).is_err());
    std::fs::remove_dir_all(&base).ok();
}

/// `settings` with its import defaults replaced by `import`.
fn settings_with(settings: &Value, import: Value) -> Value {
    let mut settings = settings.clone();
    settings["import"] = import;
    settings
}

/// A square 2 by 2 facing +Z, `models/<name>.gltf` in `project`, whose base colour image (red on
/// the left, blue on the right) reads its second texture coordinates, the first turned a quarter
/// (u' = 1 - v, v' = u), with `transform` (KHR_texture_transform) when given.
fn square_reading_second_coordinates(project: &std::path::Path, name: &str, transform: Option<Value>) {
    let folder = project.join("models");
    std::fs::create_dir_all(&folder).unwrap();
    bayleaf_render::Image { width: 2, height: 1, pixels: vec![255, 0, 0, 255, 0, 0, 255, 255] }.write_png(&folder.join("stripes.png")).unwrap();
    let positions: [[f32; 3]; 4] = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let uvs: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend([[0.0f32, 0.0, 1.0]; 4].iter().flatten().flat_map(|f| f.to_le_bytes()));
    bin.extend(uvs.iter().flatten().flat_map(|f| f.to_le_bytes()));
    bin.extend(uvs.map(|[u, v]| [1.0 - v, u]).iter().flatten().flat_map(|f| f.to_le_bytes()));
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    std::fs::write(folder.join(format!("{name}.bin")), &bin).unwrap();
    let mut texture = json!({"index": 0, "texCoord": 1});
    if let Some(transform) = transform {
        texture["extensions"] = json!({"KHR_texture_transform": transform});
    }
    let gltf = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "extensionsUsed": ["KHR_texture_transform"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_1": 3}, "indices": 4, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": texture, "metallicFactor": 0.0, "roughnessFactor": 1.0}}],
        "textures": [{"source": 0}],
        "images": [{"uri": "stripes.png"}],
        "buffers": [{"uri": format!("{name}.bin"), "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": 96, "byteLength": 32},
            {"buffer": 0, "byteOffset": 128, "byteLength": 32},
            {"buffer": 0, "byteOffset": 160, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    std::fs::write(folder.join(format!("{name}.gltf")), gltf.to_string()).unwrap();
}

/// Material Graph from Model reads each image at the texture coordinates the model gives it: the
/// second set when the image names it, moved by the model's texture transform when that moves the
/// set; the graph's square looks as the model's own material draws it.
#[test]
fn a_model_s_material_as_a_graph_reads_its_second_texture_coordinates_moved_as_the_file_says() {
    let registry = CommandRegistry::with_builtins();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    let project = std::env::temp_dir().join(format!("bayleaf-model-material-coordinates-{}", std::process::id()));
    std::fs::remove_dir_all(&project).ok();
    let mut session = Session::default();
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));
    let lens = json!({"projection": "perspective", "fov": 60, "size": 5, "near": 0.05, "far": 100});
    create(
        &registry,
        &mut session,
        json!({"name": "Eye", "components": {"camera": lens, "transform": {"position": [0, 0, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    // Read the second set as it is: turned a quarter. Moved back by a transform of that set: as the first.
    let back = json!({"rotation": -std::f32::consts::FRAC_PI_2, "offset": [0.0, 1.0], "texCoord": 1});
    for (name, transform, turned) in [("second", None, true), ("moved back", Some(back), false)] {
        square_reading_second_coordinates(&project, name, transform);
        let placed = run(&mut session, "scene.file.place", json!({"path": format!("models/{name}.gltf")}));
        let id = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();
        // Red (0) or blue (2) at the square's top left, top right, bottom left and bottom right.
        let corners = |session: &mut Session, what: &str| -> Option<[usize; 4]> {
            let png = project.join(format!("{name} {what}.png"));
            registry.execute(session, "scene.render", &json!({"path": png, "width": 64, "height": 64})).ok()?;
            let image = bayleaf_render::assets::load_image(&png).unwrap();
            Some([(23, 23), (41, 23), (23, 41), (41, 41)].map(|(x, y)| {
                let at = ((y * image.width + x) * 4) as usize;
                if image.rgba[at] > image.rgba[at + 2] { 0 } else { 2 }
            }))
        };
        let own = corners(&mut session, "own");
        let made = run(&mut session, "scene.mesh.materialGraph", json!({"id": id}));
        assert!(!made["leftOut"].to_string().contains("texture coordinates"), "{name}: nothing of the coordinates is left out: {made}");
        let graph = std::fs::read_to_string(project.join(made["material"].as_str().unwrap())).unwrap();
        assert!(graph.contains("\"Second\""), "{name}: the graph reads the second set: {graph}");
        let Some(own) = own else {
            assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
            continue; // no GPU here
        };
        assert_eq!(own, if turned { [2, 2, 0, 0] } else { [0, 2, 0, 2] }, "{name}: the model's own material");
        assert_eq!(corners(&mut session, "graph"), Some(own), "{name}: the graph draws the square as the model's own material does");
        run(&mut session, "scene.object.delete", json!({"id": id}));
    }
    std::fs::remove_dir_all(&project).ok();
}

#[test]
fn a_model_s_material_becomes_a_graph_beside_it_with_its_images_and_what_it_leaves_out() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-model-material-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    // Two parts: a masked, glowing, occluded leaf with a moved image, and unlit blended glass.
    std::fs::create_dir_all(dir.join("models")).unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets/gltf-material.gltf");
    std::fs::copy(source, dir.join("models/leaf.gltf")).unwrap();
    let placed = registry.execute(&mut session, "scene.file.place", &json!({"path": "models/leaf.gltf"})).unwrap();
    let id = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();

    let made = registry.execute(&mut session, "scene.mesh.materialGraph", &json!({"id": id})).unwrap();
    let material = made["material"].as_str().unwrap().to_owned();
    assert!(material.starts_with("models/") && material.ends_with(".bmaterial"), "beside the model: {made}");
    assert_eq!(session.scene().component(id, "mesh").unwrap()["material"], material.as_str(), "the mesh uses it");
    // The image inside the file is now a file of the project the graph reads.
    let images: Vec<String> = made["images"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_owned()).collect();
    assert_eq!(images.len(), 1, "{made}");
    let image = bayleaf_render::assets::load_image(&dir.join(&images[0])).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    let opened = registry.execute(&mut session, "graph.open", &json!({"path": dir.join(&material)})).unwrap();
    assert!(opened["problems"].as_array().unwrap().is_empty(), "{opened}");
    assert!(opened.to_string().contains(&images[0]), "the graph reads the image");
    let left_out = made["leftOut"].to_string();
    for what in ["occlusion", "cutting out", "back faces"] {
        assert!(left_out.contains(what), "{what} is named as left out: {left_out}");
    }
    // One undo step puts the mesh back on the model's own material.
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().component(id, "mesh").unwrap()["material"].as_str().unwrap_or_default().is_empty());

    // The second part: unlit and blended, without images.
    let glass = registry.execute(&mut session, "scene.mesh.materialGraph", &json!({"id": id, "part": 1})).unwrap();
    assert!(glass["images"].as_array().unwrap().is_empty());
    assert!(glass["leftOut"].to_string().contains("unlit"), "{glass}");
    assert_ne!(glass["material"], made["material"], "a file of its own");

    // A part the model does not have, and a mesh without a model, are refused.
    assert!(registry.execute(&mut session, "scene.mesh.materialGraph", &json!({"id": id, "part": 9})).is_err());
    let cube = registry
        .execute(
            &mut session,
            "scene.object.create",
            &json!({"name": "Cube", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}}}),
        )
        .unwrap();
    let cube = bayleaf_core::StableId::parse_hex(cube["id"].as_str().unwrap()).unwrap();
    assert!(registry.execute(&mut session, "scene.mesh.materialGraph", &json!({"id": cube})).is_err());

    // Confined to read the project but write elsewhere: refused, and nothing is written.
    let before = std::fs::read_dir(dir.join("models")).unwrap().count();
    let elsewhere = std::env::temp_dir().join(format!("bayleaf-model-material-elsewhere-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&elsewhere)).unwrap()));
    assert!(registry.execute(&mut session, "scene.mesh.materialGraph", &json!({"id": id})).is_err());
    assert_eq!(std::fs::read_dir(dir.join("models")).unwrap().count(), before);
    std::fs::remove_dir_all(&elsewhere).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_placed_as_objects_follows_its_file_and_keeps_changes_by_node_name() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-model-objects-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    for name in ["gltf-hierarchy.gltf", "gltf-hierarchy.bin"] {
        std::fs::copy(files.join(name), dir.join(name)).unwrap();
    }
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let find =
        |session: &Session, name: &str| session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name));

    // Each node is an object, in the file's tree, under a root linked to the file.
    let root = run(&mut session, "scene.file.place", json!({"path": "gltf-hierarchy.gltf", "asObjects": true}))["id"].as_str().unwrap().to_owned();
    let root = bayleaf_core::StableId::parse_hex(&root).unwrap();
    assert_eq!(session.scene().component(root, "prefab").unwrap()["source"], json!("gltf-hierarchy.gltf"));
    let (arm, tip) = (find(&session, "Arm").unwrap(), find(&session, "Tip").unwrap());
    assert_eq!(session.scene().parent(tip), Some(arm));
    assert_eq!(session.scene().component(tip, "mesh").unwrap()["node"], json!("Tip"));
    assert!(registry.execute(&mut session, "scene.prefab.apply", &json!({"id": root})).is_err(), "a model is changed where it was made");
    // Together the objects stand where the whole model would.
    let file = dir.join("gltf-hierarchy.gltf");
    let whole = bayleaf_render::assets::load_model(&file).unwrap();
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (id, world) in session.scene().world_matrices() {
        let Some(node) = session.scene().component(id, "mesh").ok().and_then(|m| m["node"].as_str().map(str::to_owned)) else { continue };
        for p in bayleaf_render::assets::load_model_node(&file, &node).unwrap().positions {
            let p = world.transform_point3(p.map(f64::from).into()).as_vec3();
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
    }
    for i in 0..3 {
        assert!((min[i] - whole.min[i]).abs() < 1e-3 && (max[i] - whole.max[i]).abs() < 1e-3, "{min:?}..{max:?} against {:?}..{:?}", whole.min, whole.max);
    }

    // The tip gets its own colour, then the file gains a node ahead of the others.
    let mut mesh = session.scene().component(tip, "mesh").unwrap();
    mesh["color"] = json!([0.1, 0.2, 0.9, 1]);
    run(&mut session, "scene.component.set", json!({"id": tip, "component": "mesh", "value": mesh}));
    let mut gltf: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    gltf["nodes"].as_array_mut().unwrap().push(json!({"name": "Shed", "mesh": 0, "translation": [5, 0, 0]}));
    let added = gltf["nodes"].as_array().unwrap().len() - 1;
    gltf["scenes"][1]["nodes"].as_array_mut().unwrap().insert(0, json!(added));
    std::fs::write(&file, gltf.to_string()).unwrap();
    let result = run(&mut session, "scene.prefab.update", json!({"sources": ["gltf-hierarchy.gltf"]}));
    assert_eq!(result["updated"], json!(1), "{result}");
    assert!(find(&session, "Shed").is_some(), "the new node arrived");
    let tip = find(&session, "Tip").unwrap();
    assert!((session.scene().component(tip, "mesh").unwrap()["color"][2].as_f64().unwrap() - 0.9).abs() < 1e-6, "the tip kept its colour");
    let base = find(&session, "Base").unwrap();
    assert!((session.scene().component(base, "mesh").unwrap()["color"][2].as_f64().unwrap() - 1.0).abs() < 1e-6, "others still follow the file");

    // Outside the confinement the model is not read.
    let outside = std::env::temp_dir().join(format!("bayleaf-model-objects-out-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&outside), std::slice::from_ref(&outside)).unwrap()));
    assert!(registry.execute(&mut session, "scene.file.place", &json!({"path": file, "asObjects": true})).is_err());
    let result = run(&mut session, "scene.prefab.update", json!({}));
    assert_eq!(result["updated"], json!(0), "{result}");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&outside).ok();
}

#[test]
fn a_model_s_lights_and_cameras_are_placed_as_the_engine_s_components() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-model-lights-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("gltf-lights.gltf"), dir.join("room.gltf")).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("room.bscene")})).unwrap();
    registry.execute(&mut session, "scene.file.place", &json!({"path": "room.gltf", "asObjects": true})).unwrap();
    let find = |name: &str| session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name)).unwrap();
    // Each is a component the scene accepts, so it is lit and seen as the file says.
    assert!(session.scene().component(find("Sun"), "directionalLight").is_ok());
    assert!(session.scene().component(find("Lamp"), "pointLight").is_ok());
    assert!(session.scene().component(find("Torch"), "spotLight").is_ok());
    assert_eq!(session.scene().component(find("Eye"), "camera").unwrap()["projection"], json!("perspective"));
    assert_eq!(session.scene().component(find("Map"), "camera").unwrap()["projection"], json!("orthographic"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_s_custom_properties_set_up_its_objects_and_say_what_they_could_not() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-model-properties-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("gltf-properties.gltf"), dir.join("yard.gltf")).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let lamp = create(&registry, &mut session, json!({"name": "Lamp"}));
    run(&mut session, "scene.prefab.create", json!({"id": lamp, "path": "lamp.bprefab"}));
    run(&mut session, "scene.object.delete", json!({"id": lamp}));
    let placed = run(&mut session, "scene.file.place", json!({"path": "yard.gltf", "asObjects": true}));
    let find = |session: &Session, name: &str| {
        session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name)).unwrap_or_else(|| panic!("no {name}"))
    };
    let component = |session: &Session, name: &str, component: &str| session.scene().component(find(session, name), component).ok();

    // A box around the crate's triangles, a body and tags.
    let crate_box = component(&session, "Crate", "collider").unwrap();
    let close = |value: &Value, want: [f64; 3]| (0..3).all(|i| (value[i].as_f64().unwrap() - want[i]).abs() < 1e-4);
    assert!(close(&crate_box["size"], [2.0, 2.0, 1.0]) && close(&crate_box["offset"], [0.0, 1.0, 0.0]), "{crate_box}");
    assert_eq!(component(&session, "Crate", "rigidBody").unwrap()["mass"], json!(4.0));
    assert_eq!(component(&session, "Crate", "tags").unwrap(), json!(["loot", "wooden"]));
    let ball = component(&session, "Ball", "collider").unwrap();
    assert!(ball["shape"] == json!("sphere") && ball["trigger"] == json!(true), "{ball}");
    // A collider node is not drawn; its own triangles are its shape.
    assert!(component(&session, "Wall_collider.001", "mesh").is_none());
    let wall = component(&session, "Wall_collider.001", "collider").unwrap();
    assert!(wall["shape"] == json!("mesh") && wall["model"] == json!("yard.gltf") && wall["node"] == json!("Wall_collider.001"), "{wall}");
    let door = component(&session, "Door", "scripts").unwrap();
    assert_eq!(door[0]["module"], json!("door.wasm"));
    assert!(door[0]["properties"]["speed"] == json!(2.5) && door[0]["properties"]["locked"] == json!(true), "{door}");
    // The prefab is placed under its node, once, also after the file is read again.
    let lamps = |session: &Session| session.scene().children(Some(find(session, "Spot"))).len();
    assert_eq!(lamps(&session), 1);
    assert_eq!(session.scene().component(session.scene().children(Some(find(&session, "Spot")))[0], "prefab").unwrap()["source"], json!("lamp.bprefab"));
    run(&mut session, "scene.prefab.update", json!({}));
    assert_eq!(lamps(&session), 1);

    // What could not be used is said.
    let notes = placed["notes"].to_string();
    for word in ["hinge", "cone", "floaty", "colour", "Spot: a collider shaped by its triangles"] {
        assert!(notes.contains(word), "{word} in {notes}");
    }
    assert!(!notes.contains("Crate"), "{notes}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_script_holds_a_morph_of_its_model_and_stopping_play_lets_go() {
    use bayleaf_graph::{Graph, Link, PinRef};
    use bayleaf_script::visual::CATALOG;
    let dir = std::env::temp_dir().join(format!("bayleaf-morph-script-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    std::fs::copy(files.join("gltf-morph.gltf"), dir.join("face.gltf")).unwrap();
    // On Start: smile three quarters, then a morph the model does not have.
    let mut graph = Graph::empty(&CATALOG);
    let start = graph.add_node(&CATALOG, "start", [0.0, 0.0]).unwrap();
    let smile = graph.add_node(&CATALOG, "setMorphWeight", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, smile, "morph", json!("Smile")).unwrap();
    graph.set_value(&CATALOG, smile, "weight", json!(0.75)).unwrap();
    let missing = graph.add_node(&CATALOG, "setMorphWeight", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, missing, "morph", json!("Frown")).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(start, "then"), to: PinRef::new(smile, "run") }).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(smile, "then"), to: PinRef::new(missing, "run") }).unwrap();
    std::fs::write(dir.join("smile.bscript"), graph.to_json()).unwrap();

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("face.bscene")})).unwrap();
    let mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "face.gltf"});
    let id = create(&registry, &mut session, json!({"name": "Face", "components": {"mesh": mesh, "scripts": [{"module": "smile.bscript"}]}}));
    let face = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let morphs = |s: &Session| s.scene().component(face, "mesh").unwrap()["morphs"].clone();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 2})).unwrap();
    assert_eq!(morphs(&session), json!({"Smile": 0.75}));
    let status = registry.execute(&mut session, "play.status", &Value::Null).unwrap();
    assert!(status["console"].to_string().contains("no morph target named Frown"), "{status}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(morphs(&session).is_null(), "stopping play gives the morph back: {}", morphs(&session));
    // A clip previewed in the editor weighs the morphs the views draw.
    registry.execute(&mut session, "animation.preview", &json!({"id": id, "clip": "Talk", "time": 0.5, "playing": false})).unwrap();
    let weights = session.animation_weights().get(&face).cloned().unwrap();
    assert!((weights[0] - 0.5).abs() < 1e-4, "{weights:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tile_set_takes_the_normal_map_beside_its_image_and_only_one_of_its_size() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-tile-normals-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    let assets = dir.join("assets");
    for (name, side) in [("walk.png", 16), ("walk_normal.png", 16), ("small.png", 8)] {
        bayleaf_render::Image { width: side, height: side, pixels: vec![128; (side * side * 4) as usize] }.write_png(&assets.join(name)).unwrap();
    }
    let made = registry.execute(&mut session, "tileset.create", &json!({"image": "assets/walk.png", "tileSize": [8, 8]})).unwrap();
    assert_eq!(made["normal"], "assets/walk_normal.png", "the image's _normal partner is its normal map");
    let path = "assets/walk.btileset";
    let read = |session: &mut Session| registry.execute(session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"]["normal"].clone();
    assert!(registry.execute(&mut session, "tileset.normal.set", &json!({"path": path, "normal": "assets/small.png"})).is_err(), "not another size");
    assert_eq!(read(&mut session), "assets/walk_normal.png", "a refused one changes nothing");
    registry.execute(&mut session, "tileset.normal.set", &json!({"path": path, "normal": ""})).unwrap();
    assert_eq!(read(&mut session), Value::Null, "none");
    registry.execute(&mut session, "tileset.normal.set", &json!({"path": path, "normal": "assets\\walk_normal.png"})).unwrap();
    assert_eq!(read(&mut session), "assets/walk_normal.png");

    // Agents give it only images inside their folders.
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let outside = std::env::temp_dir().join(format!("bayleaf-outside-normal-{}.png", std::process::id()));
    bayleaf_render::Image { width: 16, height: 16, pixels: vec![128; 16 * 16 * 4] }.write_png(&outside).unwrap();
    assert!(registry.execute(&mut session, "tileset.normal.set", &json!({"path": path, "normal": outside})).is_err());
    assert_eq!(read(&mut session), "assets/walk_normal.png");
    std::fs::remove_file(&outside).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn numbered_frames_become_a_sprite_sheet_made_again_when_they_change_and_placed_as_an_animated_sprite() {
    let registry = CommandRegistry::with_builtins();
    let dir = std::env::temp_dir().join(format!("bayleaf-sequence-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let mut session = Session::default();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "2d"})).unwrap();
    let hero = dir.join("assets").join("hero");
    std::fs::create_dir_all(&hero).unwrap();
    // 32 by 32 frames drawing a 4 by 8 figure standing on the frame's bottom edge, moving right.
    let frame = |x0: u32| {
        let mut pixels = vec![0u8; 32 * 32 * 4];
        for y in 24..32 {
            for x in x0..x0 + 4 {
                pixels[((y * 32 + x) * 4) as usize..][..4].copy_from_slice(&[200, 50, 50, 255]);
            }
        }
        bayleaf_render::Image { width: 32, height: 32, pixels }
    };
    for (name, x0) in [("walk_0001.png", 10), ("walk_0002.png", 12), ("walk_0003.png", 14), ("jump_01.png", 12), ("jump_02.png", 12)] {
        frame(x0).write_png(&hero.join(name)).unwrap();
    }
    frame(10).write_png(&hero.join("walk_normal_0001.png")).unwrap();
    std::fs::write(hero.join("notes.txt"), "not a frame").unwrap();

    let made =
        registry.execute(&mut session, "asset.sequence.import", &json!({"from": "assets/hero", "rate": 12, "pivot": [0.5, 0.0], "viewWidth": 2.0})).unwrap();
    assert_eq!(made["relative"], "assets/hero/hero.btileset", "named after the folder, inside it");
    assert_eq!(made["clips"], json!(["jump", "walk"]), "a clip per sequence");
    assert_eq!(made["frames"], 5);
    assert!(dir.join("assets/hero/hero.png").exists() && dir.join("assets/hero/hero_normal.png").exists(), "the sheet and its normal map");
    let tile = made["tileSize"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect::<Vec<_>>();
    assert!(tile[0] < 32 && tile[1] < 32, "the clear border every frame shares is trimmed: {tile:?}");
    let path = "assets/hero/hero.btileset";
    let set = |session: &mut Session| registry.execute(session, "tileset.get", &json!({"path": path})).unwrap()["tileSet"].clone();
    let first = set(&mut session);
    assert_eq!(first["clips"][1]["rate"], 12.0);
    assert!(first["pivot"][1].as_f64().unwrap().abs() < 1e-6, "the feet stay the pivot after trimming: {}", first["pivot"]);
    assert!(first["pixelsPerUnit"].as_f64().unwrap() > 15.9, "32 pixels over 2 units: {}", first["pixelsPerUnit"]);

    // Placed, it plays the sheet's clips at the size the render's camera gave.
    let placed = registry.execute(&mut session, "scene.file.place", &json!({"path": path})).unwrap();
    let id = bayleaf_core::StableId::parse_hex(placed["id"].as_str().unwrap()).unwrap();
    assert_eq!(session.scene().component(id, "spriteAnimation").unwrap()["sheet"], path);
    let size = session.scene().component(id, "sprite").unwrap()["size"].clone();
    assert!(size[1].as_f64().unwrap() < 1.0, "a frame of fewer than 16 pixels is less than a unit: {size}");

    // Rendered again with a frame more: made again from the same place, keeping its settings.
    frame(16).write_png(&hero.join("walk_0004.png")).unwrap();
    let again = registry.execute(&mut session, "asset.sequence.import", &json!({"path": path})).unwrap();
    assert_eq!(again["frames"], 6);
    let second = set(&mut session);
    assert_eq!(second["clips"][1]["frames"].as_array().unwrap().len(), 4, "the new frame joins its clip");
    assert_eq!(second["clips"][1]["rate"], 12.0, "the rate given before stays");

    // Not over a file that was not made from frames, nor from folders agents may not read.
    std::fs::write(dir.join("assets/other.btileset"), "{}").unwrap();
    assert!(registry.execute(&mut session, "asset.sequence.import", &json!({"from": "assets/hero", "path": "assets/other.btileset"})).is_err());
    assert!(registry.execute(&mut session, "asset.sequence.import", &json!({"from": "assets/hero/notes.txt"})).is_err(), "not a numbered image");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let outside = std::env::temp_dir().join(format!("bayleaf-outside-frames-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    frame(10).write_png(&outside.join("run_0001.png")).unwrap();
    assert!(registry.execute(&mut session, "asset.sequence.import", &json!({"from": outside, "path": "assets/run.btileset"})).is_err());
    assert!(!dir.join("assets/run.btileset").exists(), "nothing written");
    std::fs::remove_dir_all(&outside).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn light_bake_writes_each_area_s_light_beside_the_scene_names_it_and_stays_inside_the_roots() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-bake-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    assert!(registry.execute(&mut session, "light.bake", &json!({})).is_err(), "a scene without an area has nothing to bake");
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"mesh": {"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1}}}),
    );
    let small = json!({"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": ""});
    let area = create(&registry, &mut session, json!({"name": "Area", "components": {"bakedLightArea": small}}));
    assert!(registry.execute(&mut session, "light.bake", &json!({})).is_err(), "an unsaved scene has nowhere to put its light");
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();

    let result = registry.execute(&mut session, "light.bake", &json!({})).unwrap();
    let path = result["baked"][0]["path"].as_str().unwrap().to_owned();
    assert!(path.ends_with(".bbake") && dir.join(&path).is_file(), "the light is written beside the scene: {path}");
    let area = bayleaf_core::StableId::parse_hex(&area).unwrap();
    let named = |session: &Session| session.scene().get::<bayleaf_scene::components::BakedLightArea>(area).unwrap().baked.clone();
    assert_eq!(named(&session), path, "the area names its file");
    let baked = bayleaf_scene::baked::BakedLight::load(&dir.join(&path)).unwrap();
    assert_eq!(baked.points() as u64, result["baked"][0]["points"].as_u64().unwrap());
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(named(&session), "", "naming the file is one undo step");

    // Agents only bake into their write roots; nothing is written on refusal.
    std::fs::remove_file(dir.join(&path)).unwrap();
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), &[dir.join("elsewhere")]).unwrap()));
    assert!(registry.execute(&mut session, "light.bake", &json!({})).is_err());
    assert!(!dir.join(&path).exists(), "a refused bake writes nothing");
    std::fs::remove_dir_all(&dir).ok();
}

/// A scene baked before a relative scene path was read from the project folder names its baked
/// light from the scene's folder (`yard light.bbake` for `scenes/yard light.bbake`). Opened, it
/// reads the file it meant, says so, and keeps the mended name when saved; a name no file
/// answers to falls back to the one a bake gives beside the scene.
#[test]
fn a_baked_light_named_from_the_scene_s_folder_is_found_beside_the_scene_and_saved_mended() {
    let registry = CommandRegistry::with_builtins();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    let project = std::env::temp_dir().join(format!("bayleaf-mend-bake-{}", std::process::id()));
    std::fs::remove_dir_all(&project).ok();
    let mut session = Session::default();
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"mesh": {"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1}}}),
    );
    let small = json!({"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": ""});
    let area = create(&registry, &mut session, json!({"name": "Yard Light", "components": {"bakedLightArea": small}}));
    let area = bayleaf_core::StableId::parse_hex(&area).unwrap();
    std::fs::create_dir_all(project.join("scenes")).unwrap();
    let scene = project.join("scenes").join("yard.bscene");
    run(&mut session, "scene.saveAs", json!({"path": scene}));
    run(&mut session, "light.bake", json!({}));
    let named = |session: &Session| session.scene().get::<bayleaf_scene::components::BakedLightArea>(area).unwrap().baked.clone();
    let right = named(&session);
    assert_eq!(right, "scenes/yard light.bbake", "baked beside the scene, named from the project folder");

    let saved_name = || {
        let text = std::fs::read_to_string(&scene).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        let mut found = Vec::new();
        let mut stack = vec![doc];
        while let Some(value) = stack.pop() {
            match value {
                Value::Object(map) => {
                    if let Some(baked) = map.get("bakedLightArea").and_then(|a| a.get("baked")).and_then(Value::as_str) {
                        found.push(baked.to_owned());
                    }
                    stack.extend(map.into_iter().map(|(_, v)| v));
                }
                Value::Array(list) => stack.extend(list),
                _ => {}
            }
        }
        found
    };
    for wrong in ["yard light.bbake", "old folder/yard light.bbake"] {
        run(
            &mut session,
            "scene.component.set",
            json!({"id": area, "component": "bakedLightArea", "value": {"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": wrong}}),
        );
        run(&mut session, "scene.save", json!({"force": true}));
        assert_eq!(saved_name(), [wrong], "the scene names the wrong file");

        let mut editor = Session::default();
        let opened = run(&mut editor, "scene.open", json!({"path": scene}));
        assert_eq!(named(&editor), right, "{wrong}: the area reads the file beside the scene");
        let said = opened["warnings"].to_string();
        assert!(said.contains(wrong) && said.contains(&right), "{wrong}: scene.open says what it read in its place: {said}");
        assert!(editor.console().iter().any(|line| line.text.contains(&right)), "{wrong}: the console says so too");
        assert!(editor.is_dirty(), "{wrong}: the mended name is a change to save");
        run(&mut editor, "scene.save", json!({}));
        assert_eq!(saved_name(), std::slice::from_ref(&right), "{wrong}: saving keeps the mended name");

        let mut again = Session::default();
        let reopened = run(&mut again, "scene.open", json!({"path": scene}));
        assert_eq!(reopened["warnings"], json!([]), "{wrong}: a mended scene opens without a word");
        assert!(!again.is_dirty());
    }

    // A name no file answers to, with no light beside the scene either, stays as it is.
    std::fs::remove_file(project.join(&right)).unwrap();
    run(
        &mut session,
        "scene.component.set",
        json!({"id": area, "component": "bakedLightArea", "value": {"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": "gone.bbake"}}),
    );
    run(&mut session, "scene.save", json!({"force": true}));
    let mut editor = Session::default();
    run(&mut editor, "scene.open", json!({"path": scene}));
    assert_eq!(named(&editor), "gone.bbake");
    assert!(!editor.is_dirty());
    std::fs::remove_dir_all(&project).ok();
}

/// The relative path of the scene `a_scene_opened_from_its_project_folder_by_a_relative_path_bakes_where_the_editor_finds_it`
/// has a process of its own open, bake and save, from the project folder.
const RELATIVE_SCENE: &str = "BAYLEAF_TEST_RELATIVE_SCENE";

/// Run by the test below in a process of its own whose working folder is the project's, as
/// `bayleaf-cli batch steps.json --scene scenes/tunnel.bscene` runs there: opens the scene by its
/// relative path, bakes its light and saves it. Alone, it does nothing.
#[test]
fn bake_the_scene_from_the_working_folder() {
    let Ok(relative) = std::env::var(RELATIVE_SCENE) else { return };
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    for (id, params) in [("scene.open", json!({"path": relative})), ("light.bake", json!({})), ("scene.save", json!({}))] {
        registry.execute(&mut session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
}

/// A scene opened from its project folder by a relative path belongs to the project, so its Baked
/// Light Area's light is named from the project folder and found again when the editor opens the
/// scene by its whole path: deep in a roofed tunnel the floor is then no brighter than the walls.
/// Named from the scene's folder, the light was not found, and the even light of the open sky
/// lit the floor, which faces it, more than the walls.
#[test]
fn a_scene_opened_from_its_project_folder_by_a_relative_path_bakes_where_the_editor_finds_it() {
    let registry = CommandRegistry::with_builtins();
    let base = std::env::temp_dir().join(format!("bayleaf-relative-bake-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Tunnel");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
    let mut session = Session::default();
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));
    let place = |at: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({"position": at, "rotation": rotation, "scale": scale});
    let slab = |name: &str, at: [f32; 3], scale: [f32; 3]| {
        let mesh = json!({"model": "shapes/Cube.glb", "color": [0.3, 0.3, 0.3, 1], "metallic": 0, "roughness": 0.85});
        json!({"name": name, "components": {"mesh": mesh, "transform": place(at, [0.0; 3], scale)}})
    };
    // A tunnel open at x 0, 8 long, 2.4 wide and high inside, under a sun that casts shadows.
    let sun = json!({"color": [1, 1, 1], "intensity": 3, "shadows": true});
    for params in [
        slab("Floor", [4.0, -0.1, 0.0], [8.4, 0.2, 2.8]),
        slab("Roof", [4.0, 2.5, 0.0], [8.4, 0.2, 2.8]),
        slab("Wall N", [4.0, 1.2, -1.3], [8.4, 2.4, 0.2]),
        slab("Wall S", [4.0, 1.2, 1.3], [8.4, 2.4, 0.2]),
        slab("End", [8.1, 1.2, 0.0], [0.2, 2.4, 2.8]),
        json!({"name": "Sun", "components": {"directionalLight": sun, "transform": place([0.0, 5.0, 0.0], [-60.0, 30.0, 0.0], [1.0; 3])}}),
    ] {
        create(&registry, &mut session, params);
    }
    let area = json!({"size": [8, 2.4, 2.4], "spacing": 0.6, "bounces": 1, "rays": 64, "baked": ""});
    create(
        &registry,
        &mut session,
        json!({"name": "Tunnel Light", "components": {"bakedLightArea": area, "transform": place([4.0, 1.2, 0.0], [0.0; 3], [1.0; 3])}}),
    );
    let lens = json!({"projection": "perspective", "fov": 70, "size": 5, "near": 0.05, "far": 100});
    create(&registry, &mut session, json!({"name": "Eye", "components": {"camera": lens, "transform": place([3.0, 1.2, 0.0], [-15.0, -90.0, 0.0], [1.0; 3])}}));
    std::fs::create_dir_all(project.join("scenes")).unwrap();
    let scene = project.join("scenes").join("tunnel.bscene");
    run(&mut session, "scene.saveAs", json!({"path": scene}));

    // Baked by a program running in the project folder, given the scene from there.
    let test = std::env::current_exe().unwrap();
    let baked = std::process::Command::new(test)
        .args(["--exact", "tests::bake_the_scene_from_the_working_folder", "--test-threads=1"])
        .current_dir(&project)
        .env(RELATIVE_SCENE, "scenes/tunnel.bscene")
        .output()
        .unwrap();
    assert!(baked.status.success(), "the bake ran: {}", String::from_utf8_lossy(&baked.stdout));

    // The editor opens it by its whole path and reads that light.
    let mut editor = Session::default();
    run(&mut editor, "scene.open", json!({"path": scene}));
    let area =
        editor.scene().world_matrices().into_iter().find_map(|(id, _)| editor.scene().get::<bayleaf_scene::components::BakedLightArea>(id).cloned()).unwrap();
    assert!(project.join(&area.baked).is_file(), "the area names its light from the project folder: {:?}", area.baked);
    let png = base.join("tunnel.png");
    let Ok(result) = registry.execute(&mut editor, "scene.render", &json!({"path": png, "width": 64, "height": 64, "mode": "lighting"})) else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        std::fs::remove_dir_all(&base).ok();
        return; // no GPU here
    };
    assert_eq!(result["warnings"], json!([]), "the baked light is read: {result}");
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    let brightness = |x: u32, y: u32| {
        let at = ((y * image.width + x) * 4) as usize;
        image.rgba[at..at + 3].iter().map(|v| u32::from(*v)).sum::<u32>()
    };
    let (floor, walls) = (brightness(32, 60), brightness(3, 30).max(brightness(60, 30)));
    assert!(floor <= walls + 24, "deep in the tunnel the floor ({floor}) is no brighter than the walls ({walls})");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_bake_with_a_light_map_lays_out_the_still_floor_counts_its_texels_and_the_views_draw_the_floor_with_it() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-light-map-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let floor = json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "still": true});
    let floor = create(&registry, &mut session, json!({"name": "Floor", "components": {"mesh": floor}}));
    let floor = bayleaf_core::StableId::parse_hex(&floor).unwrap();
    let area = json!({"size": [2, 1, 2], "spacing": 1, "bounces": 1, "rays": 16, "baked": "", "lightMapDetail": 8});
    create(&registry, &mut session, json!({"name": "Area", "components": {"bakedLightArea": area}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();

    let job = crate::bake_cmds::prepare(&session, &json!({})).unwrap();
    let progress = bayleaf_render::bake::BakeProgress::default();
    let baked = crate::bake_cmds::run(&job, &progress).unwrap();
    assert_eq!(progress.done(), job.steps(), "the light map's texels are counted among the steps, to the last");
    let path = baked.result()["baked"][0]["path"].as_str().unwrap().to_owned();
    let file = bayleaf_scene::baked::BakedLight::load(&dir.join(&path)).unwrap();
    let map = file.light_map.as_ref().expect("an area with light map detail bakes a light map");
    assert!(map.objects.iter().any(|o| o.object == floor), "the still floor is in it");
    assert!(job.steps() > file.points(), "more steps than the grid's points");
    for (id, value) in baked.names() {
        registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "bakedLightArea", "value": value})).unwrap();
    }

    // The views' frames (through the session's posed assets) find the baked file and draw the
    // floor with its light map.
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| Ok(path.to_path_buf());
    let mut files = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, &mut cache, &allow);
    let graphics = crate::project_cmds::settings_of(&session).graphics;
    let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
    let options = bayleaf_render::FrameOptions { shadows: graphics.shadows(), effects, ..bayleaf_render::FrameOptions::DEFAULT };
    let camera = bayleaf_render::CameraView::framing(bayleaf_core::math::DVec3::ZERO, 2.0, 1.0);
    let frame = bayleaf_render::extract_with(session.scene(), camera, options, &mut crate::animation::Posed::new(&mut files, &session));
    assert_eq!(frame.baked_lights.len(), 1, "the area's baked light reaches the frame");
    let item = frame.items.iter().find(|i| i.object == floor).expect("the floor is drawn");
    assert_eq!(item.look.light_map, Some(0), "the floor draws with the area's light map");
    std::fs::remove_dir_all(&dir).ok();
}

/// A behaviour tree: while it sees the object named Player, it keeps it in `target` and walks to
/// it; else it waits.
fn chaser_tree() -> String {
    use bayleaf_behaviour::CATALOG as C;
    use bayleaf_graph::{Graph, Link, PinRef, VariableType};
    let mut g = Graph::empty(&C);
    g.add_variable("target", VariableType::Object, None).unwrap();
    g.add_variable("bonus", VariableType::Number, Some(json!(0.0))).unwrap();
    let mut y = 0.0;
    let mut add = |g: &mut Graph, kind: &str, values: Value| {
        y += 100.0;
        let id = g.add_node(&C, kind, [0.0, y]).unwrap();
        for (k, v) in values.as_object().unwrap() {
            g.set_value(&C, id, k, v.clone()).unwrap();
        }
        id
    };
    let link =
        |g: &mut Graph, from: u32, out: &str, to: u32, input: &str| g.connect(&C, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
    let root = add(&mut g, "root", json!({}));
    let top = add(&mut g, "selector", json!({}));
    let chase = add(&mut g, "condition", json!({"stops": "Both"}));
    let sight = add(&mut g, "sight", json!({"find": "Name", "what": "Player", "keepObject": "target"}));
    let target = add(&mut g, "value", json!({"name": "target", "item": bayleaf_behaviour::catalog::item_value(VariableType::Object)}));
    let walk = add(&mut g, "moveTo", json!({"speed": 2.0, "within": 0.5}));
    let wait = add(&mut g, "wait", json!({"seconds": 0.5}));
    link(&mut g, root, "child", top, "parent");
    link(&mut g, top, "children", chase, "parent");
    link(&mut g, top, "children", wait, "parent");
    link(&mut g, chase, "child", walk, "parent");
    link(&mut g, sight, "found", chase, "when");
    link(&mut g, target, "value", walk, "target");
    g.to_json()
}

/// A script that keeps in the game state whether its object's tree holds a target, and sets the
/// tree's `bonus` to 7.
fn tree_reader() -> Vec<u8> {
    wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "tree_object" (func $object (param i32 i32 i32) (result i32)))
            (import "bayleaf" "tree_set_number" (func $set_number (param i32 i32 i32 f64) (result i32)))
            (import "bayleaf" "state_set" (func $keep (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "target") (data (i32.const 110) "bonus") (data (i32.const 120) "sawTarget")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (drop (call $keep (i32.const 0) (i32.const 0) (i32.const 120) (i32.const 9)
                (f64.convert_i32_u (i32.ne (call $object (call $me) (i32.const 100) (i32.const 6)) (i32.const 0)))))
              (drop (call $set_number (call $me) (i32.const 110) (i32.const 5) (f64.const 7)))))"#,
    )
    .unwrap()
}

#[test]
fn a_behaviour_tree_sees_walks_to_what_it_sees_and_shares_its_values_with_scripts() {
    let dir = std::env::temp_dir().join(format!("bayleaf-behaviour-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("chaser.bbehaviour"), chaser_tree()).unwrap();
    std::fs::write(dir.join("reader.wasm"), tree_reader()).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "chaser.bbehaviour", "rate": 10});
    let player = create(
        &registry,
        &mut session,
        json!({"name": "Player", "components": {"transform": {"position": [0, 0, -6], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    let chaser = create(&registry, &mut session, json!({"name": "Chaser", "components": {"behaviourTree": tree, "scripts": [{"module": "reader.wasm"}]}}));
    // Facing away from the Player, it does not see it.
    let away = create(
        &registry,
        &mut session,
        json!({"name": "Away", "components": {"behaviourTree": tree, "transform": {"position": [3, 0, 0], "rotation": [0, 180, 0], "scale": [1, 1, 1]}}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("chase.bscene")})).unwrap();
    assert!(registry.execute(&mut session, "behaviour.get", &json!({"id": chaser})).is_err(), "only while playing");
    let edited = session.scene().to_doc();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 10})).unwrap();
    let at = |session: &Session, id: &str| {
        let id = bayleaf_core::StableId::parse_hex(id).unwrap();
        session.scene().component(id, "transform").unwrap()["position"].clone()
    };
    let z = at(&session, &chaser)[2].as_f64().unwrap();
    assert!(z < -0.5 && z > -6.0, "the chaser walks towards the Player it sees: {z}");
    assert_eq!(at(&session, &away), json!([3.0, 0.0, 0.0]), "the one facing away stays");

    let report = registry.execute(&mut session, "behaviour.get", &json!({"id": chaser})).unwrap();
    assert_eq!(report["values"]["target"], json!(player), "sight keeps what it sees: {report}");
    assert_eq!(report["values"]["bonus"], json!(7.0), "a script set a tree value: {report}");
    assert!(report["nodes"].as_array().unwrap().iter().any(|n| n["running"] == true), "the walk runs: {report}");
    let all = registry.execute(&mut session, "behaviour.get", &json!({})).unwrap();
    assert_eq!(all["trees"].as_array().unwrap().len(), 2);
    let game = registry.execute(&mut session, "game.state", &Value::Null).unwrap();
    assert_eq!(game["game"]["sawTarget"], json!(1.0), "the script read the tree's target: {game}");

    // Agents set values; one the tree lacks, or of the wrong type, is refused.
    registry.execute(&mut session, "behaviour.value.set", &json!({"id": chaser, "name": "bonus", "value": 2.5})).unwrap();
    assert!(registry.execute(&mut session, "behaviour.value.set", &json!({"id": chaser, "name": "nothing", "value": 1})).is_err());
    assert!(registry.execute(&mut session, "behaviour.value.set", &json!({"id": chaser, "name": "target", "value": [1, 2, 3]})).is_err());

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), edited, "stopping puts the scene back");
    std::fs::remove_dir_all(&dir).ok();
}

/// Run Function: the script reads the tree's values as they are when it is called, and what it
/// sets and finishes while it runs counts at once, so the Sequence goes on in the same tick.
#[test]
fn run_function_reads_the_tree_now_and_what_the_script_sets_counts_in_the_same_tick() {
    use bayleaf_behaviour::CATALOG as C;
    use bayleaf_graph::{Graph, Link, PinRef, VariableType};
    // On call:aim it keeps twice the tree's x in y, and finishes the task.
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "tree_number" (func $get (param i32 i32 i32) (result f64)))
            (import "bayleaf" "tree_set_number" (func $set (param i32 i32 i32 f64) (result i32)))
            (import "bayleaf" "tree_finish" (func $finish (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "call:aim") (data (i32.const 120) "x") (data (i32.const 130) "y")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 8))
                (then
                  (drop (call $set (call $me) (i32.const 130) (i32.const 1) (f64.mul (call $get (call $me) (i32.const 120) (i32.const 1)) (f64.const 2))))
                  (drop (call $finish (call $me) (i32.const 1)))))))"#,
    )
    .unwrap();
    let mut g = Graph::empty(&C);
    for name in ["x", "y", "z"] {
        g.add_variable(name, VariableType::Number, Some(json!(0.0))).unwrap();
    }
    let item = bayleaf_behaviour::catalog::item_value(VariableType::Number);
    let mut y = 0.0;
    let mut add = |g: &mut Graph, kind: &str, values: Value| {
        y += 100.0;
        let id = g.add_node(&C, kind, [0.0, y]).unwrap();
        for (k, v) in values.as_object().unwrap() {
            g.set_value(&C, id, k, v.clone()).unwrap();
        }
        id
    };
    let root = add(&mut g, "root", json!({}));
    let sequence = add(&mut g, "sequence", json!({}));
    let set_x = add(&mut g, "setValue", json!({"name": "x", "item": item, "value": 5.0}));
    let call = add(&mut g, "runFunction", json!({"function": "aim", "finish": "When the Script Says"}));
    let set_z = add(&mut g, "setValue", json!({"name": "z", "item": item}));
    let read_y = add(&mut g, "value", json!({"name": "y", "item": item}));
    let link =
        |g: &mut Graph, from: u32, out: &str, to: u32, input: &str| g.connect(&C, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
    link(&mut g, root, "child", sequence, "parent");
    for child in [set_x, call, set_z] {
        link(&mut g, sequence, "children", child, "parent");
    }
    link(&mut g, read_y, "value", set_z, "value");
    let dir = std::env::temp_dir().join(format!("bayleaf-run-function-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("aim.bbehaviour"), g.to_json()).unwrap();
    std::fs::write(dir.join("aim.wasm"), module).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "aim.bbehaviour", "rate": 0});
    let archer = create(&registry, &mut session, json!({"name": "Archer", "components": {"behaviourTree": tree, "scripts": [{"module": "aim.wasm"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("range.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
    let report = registry.execute(&mut session, "behaviour.get", &json!({"id": archer})).unwrap();
    assert_eq!(report["values"]["y"], json!(10.0), "the script read x as Set Value left it: {report}");
    assert_eq!(report["values"]["z"], json!(10.0), "the Sequence went on with y in the same tick: {report}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Builds a behaviour tree for the tests below: nodes top to bottom in the order they are added.
struct TreeBuild {
    graph: bayleaf_graph::Graph,
    y: f32,
}

impl TreeBuild {
    fn new() -> Self {
        Self { graph: bayleaf_graph::Graph::empty(&bayleaf_behaviour::CATALOG), y: 0.0 }
    }

    fn value(&mut self, name: &str, ty: bayleaf_graph::VariableType) {
        self.graph.add_variable(name, ty, None).unwrap();
    }

    fn node(&mut self, kind: &str, values: Value) -> u32 {
        self.y += 100.0;
        let id = self.graph.add_node(&bayleaf_behaviour::CATALOG, kind, [0.0, self.y]).unwrap();
        for (k, v) in values.as_object().unwrap() {
            self.graph.set_value(&bayleaf_behaviour::CATALOG, id, k, v.clone()).unwrap();
        }
        id
    }

    /// A Tree Value or Set Value node of the true-or-false value `name`.
    fn flag(&mut self, kind: &str, name: &str, values: Value) -> u32 {
        let id = self.node(kind, json!({"name": name, "item": bayleaf_behaviour::catalog::item_value(bayleaf_graph::VariableType::TrueFalse)}));
        for (k, v) in values.as_object().unwrap() {
            self.graph.set_value(&bayleaf_behaviour::CATALOG, id, k, v.clone()).unwrap();
        }
        id
    }

    fn link(&mut self, from: u32, out: &str, to: u32, input: &str) {
        let link = bayleaf_graph::Link { from: bayleaf_graph::PinRef::new(from, out), to: bayleaf_graph::PinRef::new(to, input) };
        self.graph.connect(&bayleaf_behaviour::CATALOG, link).unwrap();
    }

    fn under(&mut self, parent: u32, pin: &str, children: &[u32]) {
        for child in children {
            self.link(parent, pin, *child, "parent");
        }
    }
}

/// A folder for a behaviour test, with the tree `tree.bbehaviour` written in it.
fn behaviour_dir(name: &str, tree: &TreeBuild) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-behaviour-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tree.bbehaviour"), tree.graph.to_json()).unwrap();
    dir
}

#[test]
fn a_script_finishes_the_run_function_that_called_it_from_inside_the_call() {
    // The tree calls `attack` and waits for the script; then it sets `done`.
    let mut b = TreeBuild::new();
    b.value("done", bayleaf_graph::VariableType::TrueFalse);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, "child", &[sequence]);
    let call = b.node("runFunction", json!({"function": "attack", "finish": "When the Script Says"}));
    let set = b.flag("setValue", "done", json!({"value": true}));
    b.under(sequence, "children", &[call, set]);
    let dir = behaviour_dir("finish", &b);
    // Its script finishes the task as soon as it is called.
    let finisher = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "tree_finish" (func $finish (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "call:attack")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 11))
                (then (drop (call $finish (call $me) (i32.const 1)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("finisher.wasm"), finisher).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    let guard = create(&registry, &mut session, json!({"name": "Guard", "components": {"behaviourTree": tree, "scripts": [{"module": "finisher.wasm"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("guard.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 5})).unwrap();
    let report = registry.execute(&mut session, "behaviour.get", &json!({"id": guard})).unwrap();
    assert_eq!(report["values"]["done"], json!(true), "the script finished the task, so the tree went on: {report}");
    let refused: Vec<&str> = session.console().iter().map(|l| l.text.as_str()).filter(|t| t.contains("cannot change the behaviour tree")).collect();
    assert!(refused.is_empty(), "{refused:?}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Text, file, list and map tree values: scripts read them and change them through the tree calls,
/// agents set them through `behaviour.value.set`, each only with what fits, and `behaviour.get`
/// gives them with their types.
#[test]
fn text_file_list_and_map_tree_values_are_read_and_set_by_scripts_and_agents() {
    use bayleaf_graph::{Shape, VariableType};
    let mut b = TreeBuild::new();
    b.graph.add_variable("label", VariableType::Text, Some(json!("guard"))).unwrap();
    b.value("crumb", VariableType::Prefab);
    b.value("stops", VariableType::Text);
    b.graph.retype_variable("stops", VariableType::Text, Shape::List, VariableType::Text).unwrap();
    b.graph.set_variable("stops", None, Some(json!(["a"])), &[]).unwrap();
    b.value("grades", VariableType::WholeNumber);
    b.graph.retype_variable("grades", VariableType::WholeNumber, Shape::Map, VariableType::Text).unwrap();
    b.graph.set_variable("grades", None, Some(json!({"ann": 1})), &[]).unwrap();
    let root = b.node("root", json!({}));
    let wait = b.node("wait", json!({"seconds": 100.0}));
    b.under(root, "child", &[wait]);
    let dir = behaviour_dir("lists", &b);
    // Each step it keeps how many items `stops` has, how long `label` is and how many keys
    // `grades` has; with one item it adds "x", and with two it sets `label` to "x"; with one key
    // it keeps 7 under "x".
    let lister = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $me (result i32)))
            (import "bayleaf" "tree_text" (func $text (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "tree_set_text" (func $set_text (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "tree_list_len" (func $len (param i32 i32 i32) (result i32)))
            (import "bayleaf" "tree_list_put" (func $put (param i32 i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $keep (param i32 i32 i32 i32 f64) (result i32)))
            (import "bayleaf" "tree_map_count" (func $keys (param i32 i32 i32) (result i32)))
            (import "bayleaf" "tree_map_put" (func $map_put (param i32 i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "stops") (data (i32.const 110) "label") (data (i32.const 120) "x")
            (data (i32.const 130) "stopCount") (data (i32.const 150) "labelLength")
            (data (i32.const 170) "grades") (data (i32.const 180) "gradeCount")
            ;; The slot of "x": kind 4 (text), where it is, its length.
            (data (i32.const 200) "\04\00\00\00\78\00\00\00\01\00\00\00\00\00\00\00")
            ;; The slot of 7: kind 1 (whole number).
            (data (i32.const 220) "\01\00\00\00\07\00\00\00\00\00\00\00\00\00\00\00")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32) (local $n i32) (local $k i32)
              (local.set $k (call $keys (call $me) (i32.const 170) (i32.const 6)))
              (drop (call $keep (i32.const 0) (i32.const 0) (i32.const 180) (i32.const 10) (f64.convert_i32_s (local.get $k))))
              (if (i32.eq (local.get $k) (i32.const 1))
                (then (drop (call $map_put (call $me) (i32.const 170) (i32.const 6) (i32.const 120) (i32.const 1) (i32.const 220)))))
              (local.set $n (call $len (call $me) (i32.const 100) (i32.const 5)))
              (drop (call $keep (i32.const 0) (i32.const 0) (i32.const 130) (i32.const 9) (f64.convert_i32_s (local.get $n))))
              (drop (call $keep (i32.const 0) (i32.const 0) (i32.const 150) (i32.const 11)
                (f64.convert_i32_s (call $text (call $me) (i32.const 110) (i32.const 5) (i32.const 0) (i32.const 0)))))
              (if (i32.eq (local.get $n) (i32.const 1))
                (then (drop (call $put (call $me) (i32.const 100) (i32.const 5) (i32.const 0) (i32.const 0) (i32.const 200)))))
              (if (i32.eq (local.get $n) (i32.const 2))
                (then (drop (call $set_text (call $me) (i32.const 110) (i32.const 5) (i32.const 120) (i32.const 1)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("lister.wasm"), lister).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    let guard = create(&registry, &mut session, json!({"name": "Guard", "components": {"behaviourTree": tree, "scripts": [{"module": "lister.wasm"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("guard.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 6})).unwrap();
    let report = |session: &mut Session| registry.execute(session, "behaviour.get", &json!({"id": guard})).unwrap();
    let got = report(&mut session);
    assert_eq!(got["values"]["stops"], json!(["a", "x"]), "the script added once, then read the list it changed: {got}");
    assert_eq!(got["values"]["label"], json!("x"), "{got}");
    assert_eq!(got["types"]["stops"], json!("list:text"), "{got}");
    assert_eq!(got["types"]["crumb"], json!("prefab"), "{got}");
    assert_eq!(got["values"]["grades"], json!({"ann": 1, "x": 7}), "the script kept a value under a new key: {got}");
    assert_eq!(got["types"]["grades"], json!("map:text:whole"), "{got}");
    let game = registry.execute(&mut session, "game.state", &Value::Null).unwrap();
    assert_eq!(game["game"]["stopCount"], json!(2.0), "{game}");
    assert_eq!(game["game"]["gradeCount"], json!(2.0), "the script read the map it changed: {game}");
    assert_eq!(game["game"]["labelLength"], json!(1.0), "the script read the text it set: {game}");
    let refused: Vec<&str> = session.console().iter().map(|l| l.text.as_str()).filter(|t| t.contains("cannot change the behaviour tree")).collect();
    assert!(refused.is_empty(), "{refused:?}");

    let set =
        |session: &mut Session, name: &str, value: Value| registry.execute(session, "behaviour.value.set", &json!({"id": guard, "name": name, "value": value}));
    set(&mut session, "label", json!("hello")).unwrap();
    set(&mut session, "crumb", json!("props/crate.bprefab")).unwrap();
    set(&mut session, "stops", json!(["p", "q"])).unwrap();
    let got = report(&mut session);
    assert_eq!(
        (&got["values"]["label"], &got["values"]["crumb"], &got["values"]["stops"]),
        (&json!("hello"), &json!("props/crate.bprefab"), &json!(["p", "q"]))
    );
    assert!(set(&mut session, "label", json!(5)).is_err(), "a text value holds text");
    assert!(set(&mut session, "crumb", json!("props/crate.png")).is_err(), "a prefab value holds a prefab file");
    assert!(set(&mut session, "stops", json!("p")).is_err(), "a list takes an array");
    assert!(set(&mut session, "stops", json!([1])).is_err(), "a list of text holds text");
    set(&mut session, "grades", json!({"bo": 3.4})).unwrap();
    assert_eq!(report(&mut session)["values"]["grades"], json!({"bo": 3}), "a map is set whole, each value as its type holds it");
    assert!(set(&mut session, "grades", json!([3])).is_err(), "a map takes an object");
    assert!(set(&mut session, "grades", json!({"bo": "high"})).is_err(), "a map of whole numbers holds numbers");
    set(&mut session, "crumb", Value::Null).unwrap();
    assert_eq!(report(&mut session)["values"]["crumb"], json!(""), "null is no file");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// A behaviour tree's values may be text, files, lists and maps by text, not maps by other keys; a
/// list or map node named a value keeps the value's item type as the value changes type.
#[test]
fn tree_value_commands_take_text_files_lists_and_maps_and_their_nodes_follow() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "graph.new", json!({"domain": "behaviour"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "stops", "type": "text", "shape": "list", "start": ["a"]})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "crumb", "type": "prefab"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "ammo", "type": "wholeNumber", "shape": "map", "start": {"pistol": 6}})).unwrap();
    let by_number = json!({"name": "byNumber", "type": "text", "shape": "map", "key": "wholeNumber"});
    assert!(run(&mut session, "graph.variable.add", by_number).is_err(), "a tree's maps have text keys");
    let map_node = run(&mut session, "graph.node.add", json!({"kind": "mapSet"})).unwrap()["node"].as_u64().unwrap();
    run(&mut session, "graph.node.set", json!({"node": map_node, "name": "name", "value": "ammo"})).unwrap();
    let node = run(&mut session, "graph.node.add", json!({"kind": "listAdd"})).unwrap()["node"].as_u64().unwrap();
    run(&mut session, "graph.node.set", json!({"node": node, "name": "name", "value": "stops"})).unwrap();
    let item = |session: &mut Session| {
        let graph = run(session, "graph.get", Value::Null).unwrap();
        graph["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(node)).unwrap()["values"]["item"].clone()
    };
    assert_eq!(item(&mut session), json!(["list:text"]), "the node names a list of text");
    run(&mut session, "graph.variable.set", json!({"name": "stops", "type": "vector"})).unwrap();
    assert_eq!(item(&mut session), json!(["list:vector"]), "it follows the list's new item type");
    run(&mut session, "graph.variable.set", json!({"name": "stops", "rename": "spots"})).unwrap();
    let graph = run(&mut session, "graph.get", Value::Null).unwrap();
    let named = graph["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(node)).unwrap()["values"]["name"].clone();
    assert_eq!(named, json!("spots"), "and a rename");
    assert!(run(&mut session, "graph.variable.set", json!({"name": "ammo", "key": "wholeNumber"})).is_err(), "a tree's maps have text keys");
    run(&mut session, "graph.variable.set", json!({"name": "ammo", "type": "vector"})).unwrap();
    let graph = run(&mut session, "graph.get", Value::Null).unwrap();
    let held = graph["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(map_node)).unwrap()["values"]["item"].clone();
    assert_eq!(held, json!(["map:text:vector"]), "a map node follows its map's new type");
    run(&mut session, "graph.variable.set", json!({"name": "spots", "shape": "map"})).unwrap();
    assert_eq!(item(&mut session), json!(["list:vector"]), "a list node names a list still, which the tree then says it is not");
}

#[test]
fn loading_a_scene_in_the_playing_scene_s_place_starts_its_behaviour_trees_over() {
    let mut b = TreeBuild::new();
    b.value("alerted", bayleaf_graph::VariableType::TrueFalse);
    let root = b.node("root", json!({}));
    let wait = b.node("wait", json!({"seconds": 100.0}));
    b.under(root, "child", &[wait]);
    let dir = behaviour_dir("reload", &b);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let guard = create(&registry, &mut session, json!({"name": "Guard", "components": {"behaviourTree": {"tree": "tree.bbehaviour", "rate": 10}}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 2})).unwrap();
    let alerted = |session: &mut Session| registry.execute(session, "behaviour.get", &json!({"id": guard})).unwrap()["values"]["alerted"].clone();
    let start = alerted(&mut session);
    registry.execute(&mut session, "behaviour.value.set", &json!({"id": guard, "name": "alerted", "value": start != json!(true)})).unwrap();
    assert_ne!(alerted(&mut session), start);

    // The same scene again, in its place: the same objects, but their trees start over.
    registry.execute(&mut session, "play.scene.load", &json!({"path": "level.bscene"})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 2})).unwrap();
    assert_eq!(alerted(&mut session), start, "the tree's values are back where they started");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn trees_hear_each_other_whichever_ticks_first() {
    // Each object shouts once, then keeps in `heard` whether it heard the other.
    let mut b = TreeBuild::new();
    b.value("heard", bayleaf_graph::VariableType::TrueFalse);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, "child", &[sequence]);
    let once = b.node("runOnce", json!({}));
    let shout = b.node("sendEvent", json!({"event": "alarm", "heard": 30.0}));
    b.under(once, "child", &[shout]);
    let listen = b.node("condition", json!({}));
    let set = b.flag("setValue", "heard", json!({"value": true}));
    b.under(listen, "child", &[set]);
    b.under(sequence, "children", &[once, listen]);
    let hearing = b.node("hearing", json!({"listen": "alarm", "range": 30.0}));
    b.link(hearing, "found", listen, "when");
    let dir = behaviour_dir("hearing", &b);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    let placed = |x: f64| json!({"position": [x, 0.0, 0.0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    // Both tick in the same steps, one after the other.
    let one = create(&registry, &mut session, json!({"name": "One", "components": {"behaviourTree": tree, "transform": placed(0.0)}}));
    let two = create(&registry, &mut session, json!({"name": "Two", "components": {"behaviourTree": tree, "transform": placed(2.0)}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 5})).unwrap();
    for id in [&one, &two] {
        let report = registry.execute(&mut session, "behaviour.get", &json!({"id": id})).unwrap();
        assert_eq!(report["values"]["heard"], json!(true), "each heard the other: {report}");
    }
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sounds_and_events_trees_make_are_kept_only_while_they_can_be_heard() {
    // Every step the tree sends an event heard around it.
    let mut b = TreeBuild::new();
    let root = b.node("root", json!({}));
    let shout = b.node("sendEvent", json!({"event": "step", "heard": 20.0}));
    b.under(root, "child", &[shout]);
    let dir = behaviour_dir("noises", &b);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    create(&registry, &mut session, json!({"name": "Walker", "components": {"behaviourTree": {"tree": "tree.bbehaviour", "rate": 0}}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let steps = 60;
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": steps})).unwrap();
    let kept = crate::behaviour::noises_kept(&session);
    assert!(kept > 0 && kept < steps, "the old ones went: {kept} of {steps} kept");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn a_character_a_tree_walked_stops_when_the_tree_goes() {
    let mut b = TreeBuild::new();
    let root = b.node("root", json!({}));
    let go = b.node("moveTo", json!({"position": [50.0, 0.0, 0.0], "speed": 2.0}));
    b.under(root, "child", &[go]);
    let dir = behaviour_dir("character", &b);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [200, 1, 200]}}}),
    );
    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    let hero = create(
        &registry,
        &mut session,
        json!({"name": "Hero", "components": {"characterBody": character, "behaviourTree": tree, "transform": {"position": [0, 1, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("walk.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
    let id = bayleaf_core::StableId::parse_hex(&hero).unwrap();
    let x = |session: &Session| session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position[0];
    assert!(x(&session) > 0.5, "the tree walks the Character: x = {}", x(&session));

    registry.execute(&mut session, "scene.component.remove", &json!({"id": hero, "component": "behaviourTree"})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 4})).unwrap();
    let stopped = x(&session);
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 20})).unwrap();
    assert!((x(&session) - stopped).abs() < 0.1, "without its tree it stops: from {stopped} to {}", x(&session));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_scene_a_tree_s_script_loads_in_the_playing_scene_s_place_stops_the_tree_at_once() {
    // The tree calls `leave`, whose script loads another scene in this one's place, then spawns a
    // Coin: the Coin must not land in the new scene.
    let mut b = TreeBuild::new();
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, "child", &[sequence]);
    let call = b.node("runFunction", json!({"function": "leave"}));
    let spawn = b.node("spawn", json!({"prefab": "coin.bprefab"}));
    b.under(sequence, "children", &[call, spawn]);
    let dir = behaviour_dir("leave", &b);
    let leaver = wat::parse_str(
        r#"(module
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "scene_load" (func $load (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "call:leave")
            (data (i32.const 120) "other.bscene")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_message") (param f32)
              (if (call $is (i32.const 100) (i32.const 10))
                (then (drop (call $load (i32.const 120) (i32.const 12) (i32.const 0)))))))"#,
    )
    .unwrap();
    std::fs::write(dir.join("leaver.wasm"), leaver).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    // The other scene holds only a Room.
    let room = create(&registry, &mut session, json!({"name": "Room"}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("other.bscene")})).unwrap();
    registry.execute(&mut session, "scene.object.delete", &json!({"id": room})).unwrap();
    let coin = create(&registry, &mut session, json!({"name": "Coin"}));
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": coin, "path": "coin.bprefab"})).unwrap();
    registry.execute(&mut session, "scene.object.delete", &json!({"id": coin})).unwrap();
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    create(&registry, &mut session, json!({"name": "Guard", "components": {"behaviourTree": tree, "scripts": [{"module": "leaver.wasm"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    let named = |session: &Session, name: &str| session.scene().world_matrices().into_iter().filter(|(id, _)| session.scene().name(*id) == Some(name)).count();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 3})).unwrap();
    assert!(named(&session, "Room") > 0 && named(&session, "Guard") == 0, "the script loaded the other scene");
    assert_eq!(named(&session, "Coin"), 0, "the old tree stopped at once: it spawned nothing into the new scene");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_slow_tree_hears_what_was_made_since_its_last_tick() {
    // The listener ticks every 4 seconds and keeps in `heard` whether it heard the alarm.
    let mut b = TreeBuild::new();
    b.value("heard", bayleaf_graph::VariableType::TrueFalse);
    let root = b.node("root", json!({}));
    let listen = b.node("condition", json!({}));
    b.under(root, "child", &[listen]);
    let set = b.flag("setValue", "heard", json!({"value": true}));
    b.under(listen, "child", &[set]);
    let hearing = b.node("hearing", json!({"listen": "alarm", "range": 30.0}));
    b.link(hearing, "found", listen, "when");
    let dir = behaviour_dir("slow-hearing", &b);
    // The shouter, every step: a footstep; once, after half a second, the alarm.
    let mut s = TreeBuild::new();
    let root = s.node("root", json!({}));
    let sequence = s.node("sequence", json!({}));
    s.under(root, "child", &[sequence]);
    let step = s.node("sendEvent", json!({"event": "step", "heard": 30.0}));
    let once = s.node("runOnce", json!({}));
    s.under(sequence, "children", &[step, once]);
    let later = s.node("sequence", json!({}));
    s.under(once, "child", &[later]);
    let wait = s.node("wait", json!({"seconds": 0.5}));
    let alarm = s.node("sendEvent", json!({"event": "alarm", "heard": 30.0}));
    s.under(later, "children", &[wait, alarm]);
    std::fs::write(dir.join("shouter.bbehaviour"), s.graph.to_json()).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let placed = |x: f64| json!({"position": [x, 0.0, 0.0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    let listener = create(
        &registry,
        &mut session,
        json!({"name": "Listener", "components": {"behaviourTree": {"tree": "tree.bbehaviour", "rate": 0.25}, "transform": placed(0.0)}}),
    );
    create(
        &registry,
        &mut session,
        json!({"name": "Shouter", "components": {"behaviourTree": {"tree": "shouter.bbehaviour", "rate": 0}, "transform": placed(2.0)}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let heard = |session: &mut Session| registry.execute(session, "behaviour.get", &json!({"id": listener})).unwrap()["values"]["heard"].clone();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 30})).unwrap();
    assert_ne!(heard(&mut session), json!(true), "it has not listened since the alarm");
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 15})).unwrap();
    assert_eq!(heard(&mut session), json!(true), "at its next tick it hears the alarm, though it was made long before");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Navigation: baking writes the area's file and names it, a path goes round a wall, and an agent a
/// script sends (`nav_move_to`) walks round it to the point, while the script reads its status and
/// finds paths itself (`nav_status`, `nav_path`).
#[cfg(feature = "navigation")]
#[test]
fn navigation_bakes_finds_a_way_round_a_wall_and_agents_walk_it() {
    // On its first update the script sends its own agent to (0, 0, 6); every update it keeps the
    // agent's status in the game value "s" and how many corners a path from (0, 0, -6) to (0, 0, 6)
    // has in "c".
    let module = wat::parse_str(
        r#"(module
            (import "bayleaf" "self_handle" (func $self (result i32)))
            (import "bayleaf" "nav_move_to" (func $go (param i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "nav_status" (func $status (param i32) (result i32)))
            (import "bayleaf" "nav_path" (func $path (param i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "sc")
            (global $sent (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (i32.eqz (global.get $sent))
                (then
                  (global.set $sent (i32.const 1))
                  (drop (call $go (call $self) (f32.const 0) (f32.const 0) (f32.const 6)))))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 100) (i32.const 1) (f64.convert_i32_s (call $status (call $self)))))
              (f32.store (i32.const 200) (f32.const 0))
              (f32.store (i32.const 204) (f32.const 0))
              (f32.store (i32.const 208) (f32.const -6))
              (f32.store (i32.const 212) (f32.const 0))
              (f32.store (i32.const 216) (f32.const 0))
              (f32.store (i32.const 220) (f32.const 6))
              (drop (call $set (i32.const 0) (i32.const 0) (i32.const 101) (i32.const 1) (f64.convert_i32_s (call $path (i32.const 200) (i32.const 300) (i32.const 8)))))))"#,
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-navigation-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("walk.wasm"), module).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let placed = |p: [f64; 3], s: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": s});
    create(&registry, &mut session, json!({"name": "Floor", "components": {"collider": collider, "transform": placed([0.0, -0.5, 0.0], [20.0, 1.0, 20.0])}}));
    create(&registry, &mut session, json!({"name": "Wall", "components": {"collider": collider, "transform": placed([0.0, 1.0, 0.0], [12.0, 2.0, 0.5])}}));
    let area =
        create(&registry, &mut session, json!({"name": "Ground", "components": {"navigationArea": {}, "transform": placed([0.0, 1.0, 0.0], [1.0, 1.0, 1.0])}}));
    let walker = create(
        &registry,
        &mut session,
        json!({"name": "Walker", "components": {"navigationAgent": {}, "transform": placed([0.0, 0.0, -6.0], [1.0, 1.0, 1.0]), "scripts": [{"module": "walk.wasm"}]}}),
    );
    let walker = bayleaf_core::StableId::parse_hex(&walker).unwrap();
    assert!(registry.execute(&mut session, "navigation.bake", &json!({})).is_err(), "an unsaved scene has nowhere to put its baked file");
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();
    let baked = registry.execute(&mut session, "navigation.bake", &json!({"id": area})).unwrap();
    assert!(baked["baked"][0]["cells"].as_u64().unwrap() > 1000, "{baked}");
    let named = session.scene().get::<bayleaf_scene::components::NavigationArea>(bayleaf_core::StableId::parse_hex(&area).unwrap()).unwrap().baked.clone();
    assert_eq!(named, "yard navigation.bnav");
    assert!(dir.join(&named).is_file());

    let way = registry.execute(&mut session, "navigation.path", &json!({"from": [0, 0, -6], "to": [0, 0, 6]})).unwrap();
    assert_eq!(way["found"], true);
    assert!(way["length"].as_f64().unwrap() > 15.0, "round an end of the wall, not through it: {way}");
    assert!(registry.execute(&mut session, "navigation.path", &json!({"from": [0, 0], "to": [0, 0, 6]})).is_err());

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 10})).unwrap();
    let value = |session: &Session, name: &str| session.game_state().and_then(|s| s.game.get(name).copied()).unwrap_or(f64::NAN);
    assert_eq!(value(&session, "s"), 1.0, "the script sees its agent on its way");
    assert!(value(&session, "c") >= 3.0, "and finds the way round itself: {} corners", value(&session, "c"));
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 200})).unwrap();
    let agents = registry.execute(&mut session, "navigation.agent.get", &json!({"id": walker})).unwrap();
    assert_eq!(agents["agents"][0]["status"], "arrived", "{agents}");
    assert_eq!(value(&session, "s"), 2.0);
    let p = session.scene().get::<bayleaf_scene::components::Transform>(walker).unwrap().position;
    assert!(bayleaf_core::math::DVec3::from(p).distance(bayleaf_core::math::DVec3::new(0.0, 0.0, 6.0)) < 0.3, "the object is where its agent went: {p:?}");
    assert_eq!(crate::navigation::status(&session, walker), Some("arrived"));

    // Commands send and stop it as well.
    let sent = registry.execute(&mut session, "navigation.agent.moveTo", &json!({"id": walker, "to": [5, 0, 6]})).unwrap();
    assert_eq!(sent["status"], "moving");
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 4})).unwrap();
    registry.execute(&mut session, "navigation.agent.stop", &json!({"id": walker})).unwrap();
    assert_eq!(crate::navigation::status(&session, walker), Some("idle"));
    let walled_in = registry.execute(&mut session, "navigation.agent.moveTo", &json!({"id": walker, "to": [0, 30, 0]})).unwrap();
    assert_eq!(walled_in["status"], "noPath", "a point far from the ground has no way to it");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    let back = session.scene().get::<bayleaf_scene::components::Transform>(walker).unwrap().position;
    assert_eq!(back, [0.0, 0.0, -6.0], "stopping play puts it back");
    assert!(registry.execute(&mut session, "navigation.agent.moveTo", &json!({"id": walker, "to": [0, 0, 0]})).is_err(), "agents move only in play");
    std::fs::remove_dir_all(&dir).ok();
}

/// A behaviour tree's Move To on baked ground goes round a wall it could not walk through: a
/// Character walks the path (physics would stop it at the wall), an object without one is moved
/// along it and never through the wall, and a Navigation Agent is sent along it by its agent. When
/// the target moves to the other side, they find a new way back.
#[cfg(all(feature = "navigation", feature = "physics"))]
#[test]
fn move_to_walks_round_a_wall_on_baked_ground_and_finds_a_new_way_when_the_target_moves() {
    use bayleaf_behaviour::CATALOG as C;
    use bayleaf_core::StableId;
    use bayleaf_graph::{Graph, Link, PinRef};
    let mut g = Graph::empty(&C);
    let root = g.add_node(&C, "root", [0.0, 0.0]).unwrap();
    let walk = g.add_node(&C, "moveTo", [0.0, 100.0]).unwrap();
    let find = g.add_node(&C, "findObject", [-200.0, 100.0]).unwrap();
    g.set_value(&C, walk, "speed", json!(3.0)).unwrap();
    g.set_value(&C, walk, "within", json!(0.5)).unwrap();
    g.set_value(&C, find, "find", json!("Name")).unwrap();
    g.set_value(&C, find, "what", json!("Goal")).unwrap();
    g.connect(&C, Link { from: PinRef::new(root, "child"), to: PinRef::new(walk, "parent") }).unwrap();
    g.connect(&C, Link { from: PinRef::new(find, "object"), to: PinRef::new(walk, "target") }).unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-move-to-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("go.bbehaviour"), g.to_json()).unwrap();

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let placed = |p: [f64; 3], s: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": s});
    let tree = json!({"tree": "go.bbehaviour", "rate": 10});
    create(&registry, &mut session, json!({"name": "Floor", "components": {"collider": collider, "transform": placed([0.0, -0.5, 0.0], [20.0, 1.0, 20.0])}}));
    create(&registry, &mut session, json!({"name": "Wall", "components": {"collider": collider, "transform": placed([0.0, 1.0, 0.0], [12.0, 2.0, 0.5])}}));
    create(&registry, &mut session, json!({"name": "Ground", "components": {"navigationArea": {}, "transform": placed([0.0, 1.0, 0.0], [1.0, 1.0, 1.0])}}));
    let goal = create(&registry, &mut session, json!({"name": "Goal", "components": {"transform": placed([0.0, 0.0, 6.0], [1.0, 1.0, 1.0])}}));
    let mut add = |name: &str, x: f64, more: Value| {
        let mut components = json!({"behaviourTree": tree, "transform": placed([x, 0.95, -6.0], [1.0, 1.0, 1.0])});
        for (k, v) in more.as_object().unwrap() {
            components[k] = v.clone();
        }
        StableId::parse_hex(&create(&registry, &mut session, json!({"name": name, "components": components}))).unwrap()
    };
    let guard = add("Guard", 0.0, json!({"characterBody": {"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3}}));
    let ghost = add("Ghost", 2.0, json!({}));
    let scout = add("Scout", -2.0, json!({"navigationAgent": {}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("yard.bscene")})).unwrap();

    let at =
        |session: &Session, id: StableId| bayleaf_core::math::DVec3::from(session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position);
    let from_goal = |session: &Session, id: StableId, z: f64| (at(session, id) * bayleaf_core::math::DVec3::new(1.0, 0.0, 1.0)).distance([0.0, 0.0, z].into());
    let in_wall = |p: bayleaf_core::math::DVec3| p.x.abs() < 6.0 && p.z.abs() < 0.25;
    let mut agent_took_it = false;
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    for _ in 0..240 {
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        assert!(!in_wall(at(&session, ghost)), "the object without a Character is moved round the wall, not through it: {:?}", at(&session, ghost));
        agent_took_it |= crate::navigation::status(&session, scout) == Some("moving");
    }
    for (name, id) in [("Guard", guard), ("Ghost", ghost), ("Scout", scout)] {
        assert!(from_goal(&session, id, 6.0) < 1.0, "{name} went round the wall to its target: {:?}", at(&session, id));
    }
    assert!(agent_took_it, "the Navigation Agent took its object there");

    // The target goes back past the wall: a new way is found.
    let value = json!({"position": [0, 0, -6], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    registry.execute(&mut session, "scene.component.set", &json!({"id": goal, "component": "transform", "value": value})).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 240})).unwrap();
    assert!(from_goal(&session, guard, -6.0) < 1.0, "the Guard followed its target round the wall again: {:?}", at(&session, guard));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Seen from the side, an agent on a Character 2D jumps up onto a block by physics (it leaves the
/// ground going up), instead of being carried across.
#[cfg(all(feature = "navigation", feature = "physics2d"))]
#[test]
fn an_agent_on_a_character_2d_jumps_by_physics() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let placed = |p: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    let solid = |size: [f64; 2]| json!({"shape": "box", "size": size, "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
    create(&registry, &mut session, json!({"name": "Ground", "components": {"collider2d": solid([20.0, 1.0]), "transform": placed([0.0, -0.5, 0.0])}}));
    create(&registry, &mut session, json!({"name": "Block", "components": {"collider2d": solid([4.0, 1.5]), "transform": placed([4.0, 0.75, 0.0])}}));
    let area = json!({"flat": true, "sideView": true, "size": [20, 8, 2], "agentRadius": 0.3, "agentHeight": 1, "stepHeight": 0.2, "cellSize": 0.2, "jumpHeight": 2, "jumpDistance": 3});
    create(&registry, &mut session, json!({"name": "Level", "components": {"navigationArea": area, "transform": placed([0.0, 3.0, 0.0])}}));
    let body = json!({"height": 1, "radius": 0.25, "maxSlope": 45, "stepHeight": 0.2});
    let walker = create(
        &registry,
        &mut session,
        json!({"name": "Walker", "components": {"navigationAgent": {"speed": 4}, "characterBody2d": body, "transform": placed([-4.0, 0.5, 0.0])}}),
    );
    let id = bayleaf_core::StableId::parse_hex(&walker).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02, "steps": 10})).unwrap();
    let sent = registry.execute(&mut session, "navigation.agent.moveTo", &json!({"id": walker, "to": [4, 1.5, 0]})).unwrap();
    assert_eq!(sent["status"], "moving", "{sent}");
    let mut rose = 0.0f32;
    for _ in 0..300 {
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.02})).unwrap();
        let carried = session.play.as_ref().and_then(|p| p.physics.as_ref()).and_then(|p| p.character_velocity(id)).unwrap_or([0.0; 3]);
        rose = rose.max(carried[1]);
    }
    assert!(rose > 2.0, "physics made the jump: the character carried a speed up of {rose}");
    let at = session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position;
    assert!(at[1] > 1.5 && (at[0] - 4.0).abs() < 0.5, "on top of the block: {at:?}");
    assert_eq!(crate::navigation::status(&session, id), Some("arrived"));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
}

#[cfg(not(feature = "navigation"))]
#[test]
fn without_navigation_its_commands_say_this_build_has_none() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let refused = registry.execute(&mut session, "navigation.path", &json!({"from": [0, 0, 0], "to": [1, 0, 0]}));
    assert!(matches!(&refused, Err(CommandError::Failed(m)) if m.contains("no Navigation")), "{refused:?}");
}

/// Baking leaves a Navigation Obstacle out, so the baked ground runs under it; the Scene view's
/// overlay shows the cells it cuts out of paths where it is now, follows it when it moves, and
/// shows none once it no longer cuts paths.
#[cfg(feature = "navigation")]
#[test]
fn navigation_overlay_shows_what_an_obstacle_cuts_where_it_is() {
    use bayleaf_core::math::DVec3;

    let dir = std::env::temp_dir().join(format!("bayleaf-navigation-cut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let placed = |p: [f64; 3], s: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": s});
    create(&registry, &mut session, json!({"name": "Floor", "components": {"collider": collider, "transform": placed([0.0, -0.5, 0.0], [20.0, 1.0, 20.0])}}));
    let area =
        create(&registry, &mut session, json!({"name": "Ground", "components": {"navigationArea": {}, "transform": placed([0.0, 1.0, 0.0], [1.0, 1.0, 1.0])}}));
    let block = create(
        &registry,
        &mut session,
        json!({"name": "Block", "components": {"collider": collider, "navigationObstacle": {}, "transform": placed([3.0, 0.5, 0.0], [2.0, 1.0, 2.0])}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("cut.bscene")})).unwrap();
    registry.execute(&mut session, "navigation.bake", &json!({"id": area})).unwrap();

    // What the Scene view draws, read as agents read it: navigation.overlay.
    let read = |session: &mut Session| registry.execute(session, "navigation.overlay", &json!({"limit": 4096})).unwrap();
    let middle = |overlay: &serde_json::Value| -> Option<DVec3> {
        let points = overlay["cut"].get(0)?["points"].as_array()?;
        let sum: DVec3 = points.iter().map(|p| DVec3::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap(), p[2].as_f64().unwrap())).sum();
        (!points.is_empty()).then(|| sum / points.len() as f64)
    };
    let overlay = crate::navigation::overlay(&session);
    let near = |p: DVec3, x: f64| (p.x - x).abs() < 0.5 && p.z.abs() < 0.5;
    let under = overlay.areas.iter().any(|a| a.cells.iter().any(|c| near(a.origin + DVec3::from(c[0] + c[2]) * 0.5, 3.0)));
    assert!(under, "baking leaves the obstacle out, so the ground runs under it");
    let listed = read(&mut session);
    let walkable: u64 = listed["areas"].as_array().unwrap().iter().map(|a| a["cells"].as_u64().unwrap()).sum();
    let cut: u64 = listed["cut"].as_array().unwrap().iter().map(|a| a["cells"].as_u64().unwrap()).sum();
    assert!(cut > 0 && cut < walkable, "it cuts some of the ground, not all: {cut} of {walkable}");
    assert!(middle(&listed).is_some_and(|p| near(p, 3.0)), "round where it stands: {listed}");
    let few = registry.execute(&mut session, "navigation.overlay", &json!({"limit": 1})).unwrap();
    assert!(few["truncated"] == true || cut == 1, "a smaller limit says what it left out: {few}");

    let params = json!({"id": block, "component": "transform", "value": placed([-4.0, 0.5, 0.0], [2.0, 1.0, 2.0])});
    registry.execute(&mut session, "scene.component.set", &params).unwrap();
    let moved = read(&mut session);
    assert!(middle(&moved).is_some_and(|p| near(p, -4.0)), "the cut follows it without baking again: {moved}");

    let params = json!({"id": block, "component": "navigationObstacle", "value": {"shape": "box", "size": [1, 1, 1], "cutPaths": false}});
    registry.execute(&mut session, "scene.component.set", &params).unwrap();
    assert_eq!(read(&mut session)["cut"], json!([]), "one that only makes agents step aside cuts nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of a baked Navigation Area names the same baked file; baking gives the copy a file of its
/// own, so the original's ground is not overwritten with the copy's.
#[cfg(feature = "navigation")]
#[test]
fn navigation_bake_gives_a_copied_area_its_own_file() {
    let dir = std::env::temp_dir().join(format!("bayleaf-navigation-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let placed = |p: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]}}}),
    );
    let original = create(&registry, &mut session, json!({"name": "Ground", "components": {"navigationArea": {}, "transform": placed([0.0, 1.0, 0.0])}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("copies.bscene")})).unwrap();
    registry.execute(&mut session, "navigation.bake", &json!({})).unwrap();
    let named = |session: &Session, id: &str| {
        session.scene().get::<bayleaf_scene::components::NavigationArea>(bayleaf_core::StableId::parse_hex(id).unwrap()).unwrap().baked.clone()
    };
    let first = named(&session, &original);
    let ground = std::fs::read(dir.join(&first)).unwrap();
    // The copy: a smaller area elsewhere, naming the original's file.
    let copy = create(
        &registry,
        &mut session,
        json!({"name": "Ground copy", "components": {"navigationArea": {"size": [6, 6, 6], "baked": first}, "transform": placed([5.0, 1.0, 5.0])}}),
    );
    registry.execute(&mut session, "navigation.bake", &json!({"id": copy})).unwrap();
    assert_ne!(named(&session, &copy), first, "the copy gets a file of its own");
    assert_eq!(std::fs::read(dir.join(&first)).unwrap(), ground, "the original's ground is kept");
    assert!(dir.join(named(&session, &copy)).is_file());
    // Baking every area keeps them apart too, the first in the hierarchy keeping its name.
    let again = create(
        &registry,
        &mut session,
        json!({"name": "Ground copy 2", "components": {"navigationArea": {"size": [6, 6, 6], "baked": first}, "transform": placed([-5.0, 1.0, -5.0])}}),
    );
    registry.execute(&mut session, "navigation.bake", &json!({})).unwrap();
    let names = [named(&session, &original), named(&session, &copy), named(&session, &again)];
    assert_eq!(names[0], first);
    assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2], "{names:?}");
    assert_eq!(std::fs::read(dir.join(&first)).unwrap(), ground, "the original's ground is kept");
    std::fs::remove_dir_all(&dir).ok();
}

/// A copy of a baked Navigation Area pasted before the original in the hierarchy, then baked alone,
/// gets a file of its own: which area keeps a shared file does not hang on hierarchy order.
#[cfg(feature = "navigation")]
#[test]
fn navigation_bake_gives_a_copy_pasted_before_the_original_its_own_file() {
    let dir = std::env::temp_dir().join(format!("bayleaf-navigation-paste-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    create(
        &registry,
        &mut session,
        json!({"name": "Floor", "components": {"collider": collider, "transform": {"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]}}}),
    );
    let original = create(
        &registry,
        &mut session,
        json!({"name": "Ground", "components": {"navigationArea": {}, "transform": {"position": [0, 1, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
    );
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("pasted.bscene")})).unwrap();
    registry.execute(&mut session, "navigation.bake", &json!({})).unwrap();
    let named = |session: &Session, id: &str| {
        session.scene().get::<bayleaf_scene::components::NavigationArea>(bayleaf_core::StableId::parse_hex(id).unwrap()).unwrap().baked.clone()
    };
    let first = named(&session, &original);
    let ground = std::fs::read(dir.join(&first)).unwrap();
    // The copy goes first in the hierarchy, smaller and elsewhere, still naming the original's file.
    let clipboard = registry.execute(&mut session, "scene.object.copy", &json!({"ids": [original]})).unwrap();
    let pasted = registry.execute(&mut session, "scene.object.paste", &json!({"objects": clipboard, "index": 0})).unwrap();
    let copy = pasted["ids"][0].as_str().unwrap().to_owned();
    let copy_id = bayleaf_core::StableId::parse_hex(&copy).unwrap();
    assert_eq!(session.scene().children(None).first(), Some(&copy_id), "the copy is before the original");
    assert_eq!(named(&session, &copy), first);
    let smaller = json!({"id": copy, "component": "navigationArea", "value": {"size": [6, 6, 6], "baked": first}});
    registry.execute(&mut session, "scene.component.set", &smaller).unwrap();
    let elsewhere = json!({"id": copy, "component": "transform", "value": {"position": [5, 1, 5], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    registry.execute(&mut session, "scene.component.set", &elsewhere).unwrap();
    registry.execute(&mut session, "navigation.bake", &json!({"id": copy})).unwrap();
    assert_ne!(named(&session, &copy), first, "the copy gets a file of its own");
    assert_eq!(named(&session, &original), first);
    assert_eq!(std::fs::read(dir.join(&first)).unwrap(), ground, "the original's ground is kept");
    std::fs::remove_dir_all(&dir).ok();
}

/// Game text comes only from a project's tables: a scene outside any project does not search the
/// folder it happens to be in (or the program's), so a broken table lying there is not read.
#[test]
fn a_scene_outside_a_project_reads_no_text_tables_around_it() {
    let dir = std::env::temp_dir().join(format!("bayleaf-text-no-project-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.btext"), "{ not a table").unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("loose.bscene")})).unwrap();
    assert!(session.project_dir().is_none(), "the folder has no project");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let console = registry.execute(&mut session, "console.read", &Value::Null).unwrap().to_string();
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(!console.contains("broken.btext"), "the table beside the scene is not read: {console}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A Navigation Agent on a Character or a dynamic body is moved by physics, which follows the
/// velocity the agent wants: the Character walks round the wall standing on the floor, and the
/// ball rolls round it resting on the floor, instead of being put at the ground's height.
#[cfg(all(feature = "navigation", feature = "physics"))]
#[test]
fn navigation_agents_on_characters_and_dynamic_bodies_are_moved_by_physics() {
    use bayleaf_core::StableId;
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let placed = |p: [f64; 3], s: [f64; 3]| json!({"position": p, "rotation": [0, 0, 0], "scale": s});
    create(&registry, &mut session, json!({"name": "Floor", "components": {"collider": collider, "transform": placed([0.0, -0.5, 0.0], [20.0, 1.0, 20.0])}}));
    create(&registry, &mut session, json!({"name": "Wall", "components": {"collider": collider, "transform": placed([0.0, 1.0, 0.0], [12.0, 2.0, 0.5])}}));
    create(&registry, &mut session, json!({"name": "Ground", "components": {"navigationArea": {}, "transform": placed([0.0, 1.0, 0.0], [1.0, 1.0, 1.0])}}));
    let walker = create(
        &registry,
        &mut session,
        json!({"name": "Walker", "components": {
            "navigationAgent": {"speed": 3},
            "characterBody": {"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3},
            "transform": placed([2.0, 0.95, -6.0], [1.0, 1.0, 1.0])}}),
    );
    let ball = create(
        &registry,
        &mut session,
        json!({"name": "Ball", "components": {
            "navigationAgent": {"speed": 3},
            "rigidBody": {"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": true},
            "collider": {"shape": "sphere", "size": [0.8, 0.8, 0.8], "friction": 0.0, "restitution": 0, "trigger": false},
            "transform": placed([-2.0, 0.45, -6.0], [1.0, 1.0, 1.0])}}),
    );
    let (walker, ball) = (StableId::parse_hex(&walker).unwrap(), StableId::parse_hex(&ball).unwrap());
    let at =
        |session: &Session, id: StableId| bayleaf_core::math::DVec3::from(session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position);
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    for (id, x) in [(walker, 2.0), (ball, -2.0)] {
        let sent = registry.execute(&mut session, "navigation.agent.moveTo", &json!({"id": id, "to": [x, 0, 6]})).unwrap();
        assert_eq!(sent["status"], "moving");
    }
    let mut lowest = [f64::INFINITY; 2];
    for _ in 0..240 {
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        for (i, id) in [walker, ball].into_iter().enumerate() {
            let p = at(&session, id);
            lowest[i] = lowest[i].min(p.y);
            assert!(!(p.x.abs() < 6.0 && p.z.abs() < 0.25), "it went through the wall at {p}");
        }
    }
    for (i, (id, x)) in [(walker, 2.0), (ball, -2.0)].into_iter().enumerate() {
        let p = at(&session, id);
        assert!(bayleaf_core::math::DVec2::new(p.x - x, p.z - 6.0).length() < 0.6, "it went round the wall to its point: {p}");
        assert!(lowest[i] > 0.3, "physics kept it standing on the floor, not put at the ground's height: lowest {}", lowest[i]);
    }
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
}

#[test]
fn an_export_run_away_from_the_session_tells_each_step_and_stops_when_asked() {
    use crate::export::Step;
    use std::sync::atomic::{AtomicBool, Ordering};
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-export-steps-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    registry.execute(&mut session, "project.new", &json!({"path": base.join("Steps")})).unwrap();
    let player = base.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    let job = crate::export::prepare(&session, &json!({"folder": base.join("out"), "player": player})).unwrap();

    // Stopped before it starts or while it packs, it writes nothing and says it was stopped.
    for stop_at in [Step::Gathering, Step::Packing] {
        let stop = AtomicBool::new(false);
        let answer = crate::export::run(
            &job,
            &mut |now| {
                if now.step == stop_at {
                    stop.store(true, Ordering::Relaxed);
                }
            },
            &stop,
        );
        assert!(matches!(&answer, Err(CommandError::Said(m)) if m.to_string().contains("stopped")), "{stop_at:?}: {answer:?}");
        assert!(!job.folder().exists(), "{stop_at:?}: nothing is written");
    }

    // Run through, it tells each step once, in order, never past its parts in all.
    let mut seen: Vec<Step> = Vec::new();
    let finished = crate::export::run(
        &job,
        &mut |now| {
            assert!(now.total == 0 || now.done <= now.total, "{now:?}");
            if seen.last() != Some(&now.step) {
                assert!(!seen.contains(&now.step), "{:?} came back after {seen:?}", now.step);
                seen.push(now.step);
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(seen, [Step::Gathering, Step::Compiling, Step::Reading, Step::Sheets, Step::Packing, Step::Writing], "the project's visual script compiles");
    let program = std::fs::metadata(finished.result["program"].as_str().unwrap()).unwrap().len();
    let pack = std::fs::metadata(job.folder().join(crate::pack::PACK_FILE)).unwrap().len();
    assert!(finished.result["bytes"].as_u64().unwrap() >= program + pack, "the folder's size: {}", finished.result);
    assert!(!session.console().iter().any(|l| l.text.starts_with("Exported")), "the console is told only when asked");
    finished.tell(&mut session);
    assert!(session.console().iter().any(|l| l.text.starts_with("Exported")));
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_native_export_stops_its_build_when_asked() {
    use crate::export::{Platform, ScriptMode, Step};
    use std::sync::atomic::{AtomicBool, Ordering};
    assert!(ScriptMode::Native.available_for(Platform::current()), "a test run from the source tree has the engine's source and cargo");
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-native-stop-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    registry.execute(&mut session, "project.new", &json!({"path": base.join("Stopped")})).unwrap();
    let job = crate::export::prepare(&session, &json!({"folder": base.join("out"), "mode": "native"})).unwrap();
    let stop = AtomicBool::new(false);
    let mut steps = Vec::new();
    let answer = crate::export::run(
        &job,
        &mut |now| {
            steps.push(now.step);
            if now.step == Step::Building {
                assert!(now.step.can_stop(), "a build stops cleanly");
                stop.store(true, Ordering::Relaxed);
            }
        },
        &stop,
    );
    assert!(matches!(&answer, Err(CommandError::Said(m)) if m.to_string().contains("stopped")), "{answer:?}");
    assert!(steps.contains(&Step::Building), "it got to the build: {steps:?}");
    assert!(!job.folder().exists(), "the game's folder is written only once the player is built");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn players_rebind_actions_which_is_kept_between_plays_and_conflicts_are_told() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-rebinding-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    std::fs::write(dir.join("walker.wasm"), action_reader(&[("Jump", "jump"), ("Fire", "fire")])).unwrap();
    create(&registry, &mut session, json!({"name": "Walker", "components": {"scripts": [{"module": "walker.wasm"}]}}));
    let bindings = |registry: &CommandRegistry, session: &mut Session, action: &str| -> Vec<String> {
        let all = registry.execute(session, "input.bindings", &Value::Null).unwrap();
        let found = all["actions"].as_array().unwrap().iter().find(|a| a["action"] == action).unwrap().clone();
        found["bindings"].as_array().unwrap().iter().map(|b| b["binding"].as_str().unwrap().to_owned()).collect()
    };
    let game = |session: &Session, key: &str| session.game_state().and_then(|s| s.game.get(key).copied()).unwrap_or(f64::NAN);
    let kept = dir.join(crate::input_cmds::BINDINGS_FILE);
    let original = bindings(&registry, &mut session, "Player/Jump");
    assert!(!original.is_empty() && !kept.exists(), "the Input Map's bindings, and nothing kept yet");

    // A binding another action of the map has is told as a conflict, and kept all the same.
    let set = registry.execute(&mut session, "input.bindings.set", &json!({"action": "Jump", "bindings": ["key:F", "mouse:Left"]})).unwrap();
    assert_eq!(set["action"], "Player/Jump");
    assert_eq!(set["sharedWith"][0]["action"], "Player/Fire", "{set}");
    assert!(kept.is_file(), "kept for the next plays");
    assert!(registry.execute(&mut session, "input.bindings.set", &json!({"action": "Nowhere", "bindings": []})).is_err());
    assert!(registry.execute(&mut session, "input.bindings.set", &json!({"action": "Jump", "bindings": ["key:"]})).is_err());

    // Play reads the player's bindings over the Input Map's.
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["F"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "jump"), 1.0, "the player's binding");
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "jump"), 0.0, "the Input Map's is overridden");

    // Listening: what is held counts once let go; the next press is the binding, and nothing
    // reads meanwhile.
    assert!(registry.execute(&mut session, "input.bindings.listen", &json!({"action": "Jump", "slot": 5})).is_err(), "past the end");
    registry.execute(&mut session, "input.bindings.listen", &json!({"action": "Jump", "slot": 1})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["Space", "G"], "buttons": 1})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "fire"), 0.0, "no action reads while listening");
    let after = registry.execute(&mut session, "input.bindings", &Value::Null).unwrap();
    assert_eq!(after["listening"], Value::Null);
    assert_eq!(after["rebound"]["binding"], "key:G", "{after}");
    assert_eq!(bindings(&registry, &mut session, "Player/Jump"), ["key:F", "key:G"]);
    // Esc cancels, and leaves the bindings be.
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "input.bindings.listen", &json!({"action": "Jump"})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["Escape"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(bindings(&registry, &mut session, "Player/Jump"), ["key:F", "key:G"]);
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert!(registry.execute(&mut session, "input.bindings.listen", &json!({"cancel": true})).is_err(), "only in play mode");

    // Another session of the project reads them back; resetting goes back to the Input Map's.
    let mut again = Session::default();
    registry.execute(&mut again, "project.open", &json!({"path": dir})).unwrap();
    assert_eq!(bindings(&registry, &mut again, "Player/Jump"), ["key:F", "key:G"]);
    let reset = registry.execute(&mut again, "input.bindings.reset", &json!({"action": "Jump"})).unwrap();
    assert!(reset["actions"].as_array().unwrap().iter().all(|a| a["changed"] == false), "{reset}");
    assert_eq!(bindings(&registry, &mut again, "Player/Jump"), original);

    // A bindings file that does not read is told at play start, and play goes on.
    std::fs::write(&kept, "{").unwrap();
    registry.execute(&mut again, "play.start", &Value::Null).unwrap();
    assert!(again.console().iter().any(|l| l.text.contains("player's bindings")), "{:?}", again.console());
    registry.execute(&mut again, "play.stop", &Value::Null).unwrap();

    // Agents keep them only inside their write roots.
    let scenes = dir.join("scenes");
    again.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&scenes)).unwrap()));
    std::fs::remove_file(&kept).unwrap();
    assert!(registry.execute(&mut again, "input.bindings.set", &json!({"action": "Jump", "bindings": ["key:H"]})).is_err());
    assert!(!kept.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn players_rebind_an_object_s_own_input_map_kept_by_its_file() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-own-rebinding-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let asset = json!({"maps": [{"name": "Player", "actions": [{"name": "Jump", "kind": "trigger", "bindings": ["key:K"]}]}]});
    registry.execute(&mut session, "input.asset.set", &json!({"path": "second.binput", "asset": asset})).unwrap();
    std::fs::write(dir.join("jumper.wasm"), action_reader(&[("Jump", "jump")])).unwrap();
    let two =
        create(&registry, &mut session, json!({"name": "Two", "components": {"inputMap": {"asset": "second.binput"}, "scripts": [{"module": "jumper.wasm"}]}}));
    let plain = create(&registry, &mut session, json!({"name": "Plain"}));
    let bindings = |registry: &CommandRegistry, session: &mut Session, object: &Value| -> Vec<String> {
        let all = registry.execute(session, "input.bindings", &json!({"object": object})).unwrap();
        let jump = all["actions"].as_array().unwrap().iter().find(|a| a["action"] == "Player/Jump").unwrap().clone();
        jump["bindings"].as_array().unwrap().iter().map(|b| b["binding"].as_str().unwrap().to_owned()).collect()
    };
    let two = json!(two);
    let project = registry.execute(&mut session, "input.bindings", &Value::Null).unwrap();
    assert_eq!(bindings(&registry, &mut session, &two), ["key:K"], "the object's own map, not the project's");
    let none = registry.execute(&mut session, "input.bindings", &json!({"object": plain})).unwrap_err().to_string();
    assert!(none.contains("no Input Map of its own"), "{none}");

    // Set outside play, it is kept by the object's Input Map file; the project's stay.
    registry.execute(&mut session, "input.bindings.set", &json!({"object": two, "action": "Jump", "bindings": ["key:L"]})).unwrap();
    let kept = dir.join(crate::input_cmds::BINDINGS_FILE);
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    assert_eq!(file["maps"]["second.binput"]["Player/Jump"], json!(["key:L"]), "{file}");
    assert_eq!(registry.execute(&mut session, "input.bindings", &Value::Null).unwrap(), project, "the project's bindings are left as they were");

    // Play reads them over the file's; listening takes the next press for the object's own map.
    let game = |session: &Session| session.game_state().and_then(|s| s.game.get("jump").copied()).unwrap_or(f64::NAN);
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["L"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session), 1.0, "the player's binding of the object's own map");
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "input.bindings.listen", &json!({"object": two, "action": "Jump"})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": ["M"]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(bindings(&registry, &mut session, &two), ["key:M"]);
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    assert_eq!(file["maps"]["second.binput"]["Player/Jump"], json!(["key:M"]), "kept at the step's end: {file}");
    assert!(registry.execute(&mut session, "input.bindings.listen", &json!({"object": plain, "action": "Jump"})).is_err());
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    // Reset, the file keeps nothing for the object's map.
    registry.execute(&mut session, "input.bindings.reset", &json!({"object": two})).unwrap();
    assert_eq!(bindings(&registry, &mut session, &two), ["key:K"]);
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    assert!(file.get("maps").is_none() && file["version"] == 1, "{file}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fingers_and_on_screen_controls_drive_actions_and_gestures_are_told() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-touch-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let touch = json!({"start": "", "touch": {"mouseFromTouch": false}, "maps": [{"name": "Touch", "actions": [
        {"name": "Jump", "kind": "trigger", "bindings": ["touch:Tap", "screen:Jump"]},
        {"name": "Walk", "kind": "value", "bindings": ["screen:Stick/X+"]},
        {"name": "Zoom", "kind": "value", "bindings": ["touch:PinchOut"]}
    ]}]});
    registry.execute(&mut session, "input.asset.set", &json!({"path": "input/touch.binput", "asset": touch})).unwrap();
    let written: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("input/touch.binput")).unwrap()).unwrap();
    assert_eq!(written["version"], json!(crate::input_cmds::VERSION));
    assert_eq!(written["touch"]["mouseFromTouch"], false);
    // A version 2 file, from before touch, reads with the usual settings.
    let mut old = written.clone();
    old["version"] = json!(2);
    old.as_object_mut().unwrap().remove("touch");
    old["maps"][0]["actions"] = json!([{"name": "Jump", "kind": "trigger", "bindings": ["key:Space"]}]);
    std::fs::write(dir.join("input/old.binput"), old.to_string()).unwrap();
    let read = registry.execute(&mut session, "input.asset", &json!({"path": "input/old.binput"})).unwrap();
    assert_eq!(read["asset"]["touch"]["mouseFromTouch"], true, "{read}");

    std::fs::write(dir.join("toucher.wasm"), action_reader(&[("Jump", "jump"), ("Walk", "walk"), ("Zoom", "zoom")])).unwrap();
    create(
        &registry,
        &mut session,
        json!({"name": "Toucher", "components": {"scripts": [{"module": "toucher.wasm"}], "inputMap": {"asset": "input/touch.binput", "start": ""}}}),
    );
    let game = |session: &Session, key: &str| session.game_state().and_then(|s| s.game.get(key).copied()).unwrap_or(f64::NAN);
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    // A quick still touch taps once it lifts.
    registry.execute(&mut session, "play.input", &json!({"keys": [], "touches": [{"id": 1, "x": 0.2, "y": 0.1}]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    let state = registry.execute(&mut session, "input.state", &Value::Null).unwrap();
    assert_eq!(state["touch"]["touches"].as_array().map(Vec::len), Some(1), "{state}");
    assert_eq!(game(&session, "jump"), 0.0, "not while down");
    registry.execute(&mut session, "play.input", &json!({"keys": []})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "jump"), 1.0, "a tap");
    let state = registry.execute(&mut session, "input.state", &Value::Null).unwrap();
    assert_eq!(state["touch"]["gestures"]["tap"], true, "{state}");
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!(game(&session, "jump"), 0.0, "once");

    // Two fingers spreading apart pinch out.
    registry.execute(&mut session, "play.input", &json!({"keys": [], "touches": [{"id": 1, "x": -0.1, "y": 0}, {"id": 2, "x": 0.1, "y": 0}]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    registry.execute(&mut session, "play.input", &json!({"keys": [], "touches": [{"id": 1, "x": -0.3, "y": 0}, {"id": 2, "x": 0.3, "y": 0}]})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert!(game(&session, "zoom") > 0.0, "spread apart");
    let state = registry.execute(&mut session, "input.state", &Value::Null).unwrap();
    assert!(state["touch"]["gestures"]["pinch"].as_f64().unwrap() > 1.0, "{state}");

    // On-screen controls, by element name.
    registry.execute(&mut session, "play.input", &json!({"keys": [], "screen": {"Jump": {"pressed": true}, "Stick": {"x": 3, "y": 0}}})).unwrap();
    registry.execute(&mut session, "play.step", &Value::Null).unwrap();
    assert_eq!((game(&session, "jump"), game(&session, "walk")), (1.0, 1.0), "pressed, and the stick leans at most 1");
    assert!(registry.execute(&mut session, "play.input", &json!({"keys": [], "touches": [{"id": 1, "x": 0, "y": 0}, {"id": 1, "x": 1, "y": 0}]})).is_err());

    // Vibration: none until the gamepad can.
    let state = registry.execute(&mut session, "input.state", &Value::Null).unwrap();
    assert_eq!(state["vibration"]["canVibrate"], false);
    registry.execute(&mut session, "play.input", &json!({"keys": [], "pad": {"axes": [0, 0, 0, 0, 0, 0], "buttons": []}, "padVibrates": true})).unwrap();
    let state = registry.execute(&mut session, "input.state", &Value::Null).unwrap();
    assert_eq!(state["vibration"]["canVibrate"], true);
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// Hostile params for the visual script debugger, in play mode with a script running: nothing
/// panics, a refusal changes neither the scene nor the breakpoints, and no file is written but the
/// breakpoints' own.
#[test]
fn hostile_script_debug_params_change_nothing() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-script-debug-hostile-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    script_file(&dir.join("walker.bscript"), &[("log", json!({ "message": "hello" }))]);
    let real = create(&registry, &mut session, json!({"name": "Walker", "components": {"scripts": [{"module": "walker.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("walk.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let hostile = [
        json!({"file": "../../outside.bscript", "node": 1, "on": true}),
        json!({"file": "C:/Windows/win.ini", "node": 1, "on": true}),
        json!({"file": format!("{}.bscript", "x".repeat(10_000)), "node": u32::MAX, "on": true}),
        json!({"file": "walker.bscript", "node": -1, "on": "yes"}),
        json!({"file": "walker.bscript", "node": 99_999, "on": true}),
        json!({"file": "", "node": 1, "on": true}),
        json!({"file": "walker.bscript", "object": "0".repeat(32)}),
        json!({"file": "walker.bscript", "object": "not-hex"}),
        json!({"file": null, "object": real}),
        json!({"file": 5}),
        json!({"file": "\u{0}.bscript", "node": 1, "on": false, "extra": 1}),
        json!({"unexpected": true}),
    ];
    let ids: Vec<_> = registry.list(&session).into_iter().map(|c| c.id).filter(|id| id.starts_with("script.debug.")).collect();
    assert_eq!(ids.len(), 5, "{ids:?}");
    for id in &ids {
        for bad in &hostile {
            let (scene, breakpoints) =
                (session.scene().to_doc(), registry.execute(&mut session, "script.debug.state", &json!({})).unwrap()["breakpoints"].clone());
            if registry.execute(&mut session, id, bad).is_err() {
                assert_eq!(session.scene().to_doc(), scene, "{id} changed the scene on failure with {bad}");
                let after = registry.execute(&mut session, "script.debug.state", &json!({})).unwrap()["breakpoints"].clone();
                assert_eq!(after, breakpoints, "{id} changed the breakpoints on failure with {bad}");
            }
        }
    }
    let written: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(written.iter().all(|name| ["walker.bscript", "walk.bscene", ".user"].contains(&name.as_str())), "{written:?}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// A visual script's function that a tree calls with Run Function reads a tree value (Tree Value),
/// sets another (Set Tree Value) and ends the task (Finish Tree Task); the tree goes on.
#[test]
fn a_visual_script_reads_and_sets_tree_values_and_finishes_the_task_that_called_it() {
    use bayleaf_graph::{Graph, Link, PinRef, VariableType};
    // The tree: x starts at 5; it calls `aim` and waits for the script, then sets `done`.
    let mut b = TreeBuild::new();
    b.graph.add_variable("x", VariableType::Number, Some(json!(5.0))).unwrap();
    b.value("y", VariableType::Number);
    b.value("done", VariableType::TrueFalse);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, "child", &[sequence]);
    let call = b.node("runFunction", json!({"function": "aim", "finish": "When the Script Says"}));
    let set = b.flag("setValue", "done", json!({"value": true}));
    b.under(sequence, "children", &[call, set]);
    let dir = behaviour_dir("visual-tree-nodes", &b);
    // The script's `aim` keeps y = 2 × x in the tree, then says the task succeeded.
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut script = Graph::empty(catalog);
    script.add_function("aim").unwrap();
    let mut node = |kind: &str, values: Value| {
        let id = script.add_node(catalog, kind, [0.0, 0.0]).unwrap();
        for (k, v) in values.as_object().unwrap() {
            script.set_value(catalog, id, k, v.clone()).unwrap();
        }
        id
    };
    let begin = node("functionStart", json!({"function": "aim"}));
    let x = node("treeValue", json!({"name": "x"}));
    let twice = node("multiply", json!({"b": 2.0}));
    let set_y = node("setTreeValue", json!({"name": "y"}));
    let finish = node("finishTreeTask", json!({}));
    for (from, out, to, input) in [(x, "value", twice, "a"), (twice, "result", set_y, "value"), (begin, "then", set_y, "run"), (set_y, "then", finish, "run")] {
        script.connect(catalog, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
    }
    assert!(bayleaf_script::visual::compile(&script).is_ok(), "{:?}", bayleaf_script::visual::compile(&script).err());
    std::fs::write(dir.join("aim.bscript"), script.to_json()).unwrap();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let tree = json!({"tree": "tree.bbehaviour", "rate": 10});
    let archer = create(&registry, &mut session, json!({"name": "Archer", "components": {"behaviourTree": tree, "scripts": [{"module": "aim.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("range.bscene")})).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1, "steps": 5})).unwrap();
    let report = registry.execute(&mut session, "behaviour.get", &json!({"id": archer})).unwrap();
    assert_eq!(report["values"]["y"], json!(10.0), "the script read x and set y: {report}");
    assert_eq!(report["values"]["done"], json!(true), "the script finished the task, so the tree went on: {report}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn capturing_reflections_asks_the_scene_s_volumes_and_an_edit_asks_them_too() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let plain = create(&registry, &mut session, json!({"name": "Plain"}));
    assert!(registry.execute(&mut session, "render.reflections.capture", &json!({})).is_err(), "no volume to capture");
    let volume = create(&registry, &mut session, json!({"name": "Room", "components": {"reflectionVolume": null}}));
    let id = bayleaf_core::StableId::parse_hex(&volume).unwrap();
    let asked = |session: &Session| session.scene.reflection_captures(id);
    let before = asked(&session);
    let result = registry.execute(&mut session, "render.reflections.capture", &json!({"id": volume})).unwrap();
    assert_eq!(result["volumes"], json!([volume]));
    assert_ne!(asked(&session), before, "the volume is asked to draw again");
    assert!(registry.execute(&mut session, "render.reflections.capture", &json!({"id": plain})).is_err(), "an object without a volume");
    let before = asked(&session);
    registry.execute(&mut session, "scene.object.moveUp", &json!({"id": volume})).unwrap();
    assert_ne!(asked(&session), before, "an edit asks the volumes to draw the changed scene");
}

/// Everything about reflections by command alone, as an agent does it: a Reflection Volume made,
/// changed and captured; Screen Reflections set in a post-processing asset and turned off and on
/// for the project; and the result seen through `scene.render`.
#[test]
fn reflections_are_made_set_captured_and_seen_by_command_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-reflections-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Shiny");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));

    // Screen Reflections in a post-processing asset the scene uses; out-of-range settings are refused.
    let made = run(&mut session, "asset.create", json!({"kind": "postProcessing", "folder": project, "name": "shiny"}));
    let path = made["path"].as_str().unwrap().to_owned();
    let mut post = run(&mut session, "post.get", json!({"path": path}))["post"].clone();
    assert_eq!(post["reflections"]["enabled"], false, "off in a new asset");
    post["reflections"] = json!({"enabled": true, "intensity": 1, "maxDistance": 20, "steps": 64});
    run(&mut session, "post.set", json!({"path": path, "post": post}));
    for (field, value) in [("steps", json!(2)), ("steps", json!(4000)), ("intensity", json!(1.5)), ("maxDistance", json!(-1))] {
        let mut bad = post.clone();
        bad["reflections"][field] = value.clone();
        assert!(registry.execute(&mut session, "post.set", &json!({"path": path, "post": bad})).is_err(), "{field} {value} is refused");
    }
    assert_eq!(run(&mut session, "post.get", json!({"path": path}))["post"]["reflections"]["steps"], 64, "the refused ones changed nothing");
    run(&mut session, "scene.settings.set", json!({"postProcessing": "shiny.bpost"}));
    let effects = |session: &mut Session, on: bool| {
        run(session, "project.settings.set", json!({"settings": {"graphics": {"effects": {"reflections": on}}}}));
        assert_eq!(run(session, "project.settings", json!({}))["settings"]["graphics"]["effects"]["reflections"], on);
    };

    // A mirror floor, a red cube above it lit from behind the camera, and the camera.
    let transform = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({"position": position, "rotation": rotation, "scale": scale});
    let floor = json!({"model": "shapes/Plane.glb", "color": [1, 1, 1, 1], "metallic": 1, "roughness": 0.05});
    create(&registry, &mut session, json!({"name": "Floor", "components": {"mesh": floor, "transform": transform([0.0; 3], [0.0; 3], [20.0, 1.0, 20.0])}}));
    let cube = json!({"model": "shapes/Cube.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.9});
    create(&registry, &mut session, json!({"name": "Cube", "components": {"mesh": cube, "transform": transform([0.0, 1.5, 0.0], [0.0; 3], [2.0; 3])}}));
    let sun = json!({"color": [1, 1, 1], "intensity": 3});
    create(
        &registry,
        &mut session,
        json!({"name": "Sun", "components": {"directionalLight": sun, "transform": transform([0.0; 3], [-20.0, 0.0, 0.0], [1.0; 3])}}),
    );
    let lens = json!({"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100});
    let camera = create(
        &registry,
        &mut session,
        json!({"name": "Camera", "components": {"camera": lens, "transform": transform([0.0, 2.0, 7.0], [-12.0, 0.0, 0.0], [1.0; 3])}}),
    );

    let render = |session: &mut Session, name: &str| -> Option<Vec<[u8; 3]>> {
        let png = base.join(name);
        registry.execute(session, "scene.render", &json!({"path": png, "width": 64, "height": 64, "camera": camera})).ok()?;
        let image = bayleaf_render::assets::load_image(&png).ok()?;
        Some(image.rgba.chunks(4).map(|p| [p[0], p[1], p[2]]).collect())
    };
    let red = |pixels: &[[u8; 3]]| pixels.iter().filter(|[r, g, b]| u32::from(*r) > u32::from(*g) + 60 && u32::from(*r) > u32::from(*b) + 60).count();
    effects(&mut session, false);
    let Some(plain) = render(&mut session, "plain.png") else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        return; // no GPU here
    };
    effects(&mut session, true);
    let screen = render(&mut session, "screen.png").unwrap();
    assert!(red(&screen) > red(&plain) + 20, "with Screen Reflections the floor shows the red cube: {} red pixels, {} before", red(&screen), red(&plain));

    // A Reflection Volume: made, changed (an impossible resolution refused), captured, seen.
    effects(&mut session, false);
    let volume = create(&registry, &mut session, json!({"name": "Room", "components": {"reflectionVolume": null}}));
    let room = json!({"size": [16, 8, 16], "blendDistance": 1, "intensity": 1, "resolution": 64, "update": "once"});
    run(&mut session, "scene.component.set", json!({"id": volume, "component": "reflectionVolume", "value": room}));
    run(&mut session, "scene.component.set", json!({"id": volume, "component": "transform", "value": transform([0.0, 3.0, 4.0], [0.0; 3], [1.0; 3])}));
    let mut bad = room.clone();
    bad["resolution"] = json!(5);
    assert!(registry.execute(&mut session, "scene.component.set", &json!({"id": volume, "component": "reflectionVolume", "value": bad})).is_err());
    let captured = run(&mut session, "render.reflections.capture", json!({"id": volume}));
    assert_eq!(captured["volumes"], json!([volume]));
    let volumed = render(&mut session, "volume.png").unwrap();
    let changed = plain.iter().zip(&volumed).filter(|(a, b)| a != b).count();
    assert!(changed > 100, "the volume's pictures change what the floor reflects: {changed} pixels");
    std::fs::remove_dir_all(&base).ok();
}

/// A module that draws: a line and a label on every drawing, a point while its object is
/// selected, a wire box in each update, and `extra` more lines on each drawing. Its drawing also
/// tries to move its object.
fn drawing_wasm(extra: u32) -> Vec<u8> {
    let json = r#"{\"properties\": [[\"speed\", 1.0]], \"draw\": true, \"drawSelected\": true}"#;
    let len = json.replace("\\\"", "\"").len();
    wat::parse_str(format!(
        r#"(module
            (import "bayleaf" "transform_get" (func $get (param i32)))
            (import "bayleaf" "transform_set" (func $set (param i32)))
            (import "bayleaf" "draw" (func $draw (param i32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
            (import "bayleaf" "draw_text" (func $text (param i32 i32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 120) "Here")
            (data (i32.const 400) "{json}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
            (func (export "bayleaf_update") (param $dt f32)
              (drop (call $draw (i32.const 3) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 0)
                (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 1))))
            (func (export "bayleaf_draw") (local $i i32)
              (call $get (i32.const 0))
              (f32.store (i32.const 0) (f32.const 50))
              (call $set (i32.const 0))
              (drop (call $draw (i32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 2) (f32.const 0) (f32.const 0)
                (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 1)))
              (drop (call $text (i32.const 120) (i32.const 4) (f32.const 0) (f32.const 3) (f32.const 0) (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 1)))
              (block $done (loop $more
                (br_if $done (i32.ge_u (local.get $i) (i32.const {extra})))
                (drop (call $draw (i32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 0)
                  (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 1)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $more))))
            (func (export "bayleaf_draw_selected")
              (drop (call $draw (i32.const 6) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0)
                (f32.const 1) (f32.const 1) (f32.const 0) (f32.const 1)))))"#
    ))
    .unwrap()
}

fn drawn_kinds(drawings: &Value) -> Vec<String> {
    drawings["drawings"].as_array().unwrap().iter().map(|d| d["kind"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn scripts_draw_in_the_editor_outside_play_and_scene_drawings_reads_their_shapes() {
    let (registry, mut session, id, dir) = scripted_scene("drawings", &drawing_wasm(0));
    let other = create(&registry, &mut session, json!({"name": "Other"}));
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    let before = session.scene().to_doc();
    let drawings = registry.execute(&mut session, "scene.drawings", &json!({})).unwrap();
    assert_eq!(drawn_kinds(&drawings), ["line", "text"], "outside play, without starting the script: {drawings}");
    let line = &drawings["drawings"][0];
    assert_eq!((line["object"].as_str(), line["name"].as_str(), line["script"].as_str()), (Some(id.as_str()), Some("Spinner"), Some("Spin")));
    assert_eq!(line["to"], json!([0.0, 2.0, 0.0]));
    assert_eq!(line["color"], json!([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(drawings["drawings"][1]["text"], "Here");
    let selected = registry.execute(&mut session, "scene.drawings", &json!({"selected": [id]})).unwrap();
    assert_eq!(drawn_kinds(&selected), ["line", "text", "point"], "selected, On Draw Selected runs too");
    let only_other = registry.execute(&mut session, "scene.drawings", &json!({"id": other, "selected": [id]})).unwrap();
    assert!(drawn_kinds(&only_other).is_empty(), "filtered by object");
    assert_eq!(session.scene().to_doc(), before, "drawing moved nothing");
    assert!(!session.is_dirty(), "drawing dirties nothing");
    assert!(session.console().iter().all(|l| l.level == crate::Level::Info), "{:?}", session.console());

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1})).unwrap();
    let playing = registry.execute(&mut session, "scene.drawings", &json!({"id": id})).unwrap();
    assert_eq!(drawn_kinds(&playing), ["wireBox", "line", "text"], "in play, what the step drew shows too");
    let position = session.scene().component(bayleaf_core::StableId::parse_hex(&id).unwrap(), "transform").unwrap()["position"][0].as_f64().unwrap();
    assert!(position < 1.0, "the drawing's move does not happen in play either");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_script_that_draws_past_the_limit_keeps_the_first_shapes_and_the_console_says_so_once() {
    let limit = bayleaf_script::drawing::MAX_SHAPES;
    let (registry, mut session, _, dir) = scripted_scene("drawing-limit", &drawing_wasm(limit + 5));
    for _ in 0..3 {
        let drawings = registry.execute(&mut session, "scene.drawings", &json!({})).unwrap();
        assert_eq!(drawings["drawings"].as_array().unwrap().len(), limit as usize);
    }
    let said: Vec<_> = session.console().iter().filter(|l| l.text.contains("drew more than")).collect();
    assert_eq!(said.len(), 1, "{:?}", session.console());
    assert!(said[0].text.contains("Spinner") && said[0].level == crate::Level::Error);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_visual_script_draws_on_its_drawing_events_through_the_command() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let draw = node(&registry, &mut session, "draw");
    let sphere = node(&registry, &mut session, "drawWireSphere");
    registry.execute(&mut session, "graph.node.set", &json!({"node": sphere, "name": "radius", "value": 3})).unwrap();
    registry.execute(&mut session, "graph.link.add", &pins(draw, "then", sphere, "run")).unwrap();
    let selected = node(&registry, &mut session, "drawSelected");
    let label = node(&registry, &mut session, "drawText");
    registry.execute(&mut session, "graph.node.set", &json!({"node": label, "name": "text", "value": "Guard"})).unwrap();
    registry.execute(&mut session, "graph.link.add", &pins(selected, "then", label, "run")).unwrap();
    let dir = std::env::temp_dir().join(format!("bayleaf-graph-draw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "graph.save", &json!({"path": dir.join("guard.bscript")})).unwrap();
    let id = create(&registry, &mut session, json!({"name": "Guard", "components": {"scripts": [{"module": "guard.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("guard.bscene")})).unwrap();
    let drawings = registry.execute(&mut session, "scene.drawings", &json!({})).unwrap();
    assert_eq!(drawn_kinds(&drawings), ["wireSphere"], "{drawings}");
    assert_eq!(drawings["drawings"][0]["radius"], json!(3.0));
    let selected = registry.execute(&mut session, "scene.drawings", &json!({"selected": [id]})).unwrap();
    assert_eq!(drawn_kinds(&selected), ["wireSphere", "text"]);
    assert_eq!(selected["drawings"][1]["text"], "Guard");
    std::fs::remove_dir_all(&dir).ok();
}

/// Each drawing node's Line Style reaches what `scene.drawings` reports; a node left alone draws
/// Dashed When Hidden, as nodes made before the setting did, and text has no style.
#[test]
fn a_visual_script_s_line_styles_show_in_scene_drawings() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let mut previous = (node(&registry, &mut session, "draw"), "then");
    for (kind, style) in [("drawLine", None), ("drawWireBox", Some("Solid")), ("drawPoint", Some("Dashed")), ("drawText", None)] {
        let shape = node(&registry, &mut session, kind);
        if let Some(style) = style {
            registry.execute(&mut session, "graph.node.set", &json!({"node": shape, "name": "style", "value": style})).unwrap();
        }
        registry.execute(&mut session, "graph.link.add", &pins(previous.0, previous.1, shape, "run")).unwrap();
        previous = (shape, "then");
    }
    let text = previous.0;
    assert!(
        registry.execute(&mut session, "graph.node.set", &json!({"node": text, "name": "style", "value": "Solid"})).is_err(),
        "Draw Text has no line style"
    );
    let dir = std::env::temp_dir().join(format!("bayleaf-graph-draw-styles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "graph.save", &json!({"path": dir.join("styles.bscript")})).unwrap();
    create(&registry, &mut session, json!({"name": "Marker", "components": {"scripts": [{"module": "styles.bscript"}]}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("styles.bscene")})).unwrap();
    let drawings = registry.execute(&mut session, "scene.drawings", &json!({})).unwrap();
    assert_eq!(drawn_kinds(&drawings), ["line", "wireBox", "point", "text"], "{drawings}");
    let styles: Vec<&Value> = drawings["drawings"].as_array().unwrap().iter().map(|d| &d["style"]).collect();
    assert_eq!(styles, [&json!("dashedWhenHidden"), &json!("solid"), &json!("dashed"), &Value::Null]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_game_keeps_no_drawings_and_says_so_when_asked() {
    let (registry, mut session, _, dir) = scripted_scene("drawing-game", &drawing_wasm(0));
    session.set_script_drawings(false);
    assert!(session.draw_scripts(&[]).is_empty());
    assert!(registry.execute(&mut session, "scene.drawings", &json!({})).is_err(), "off is said, not an empty list");
    std::fs::remove_dir_all(&dir).ok();
}

/// A list of text with a text default on Add to List becomes a list of numbers: the default that
/// no longer fits goes in the same undo step, and the graph saves and opens again.
#[test]
fn a_retyped_list_node_drops_the_default_that_no_longer_fits_and_its_graph_opens_again() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    let dir = std::env::temp_dir().join(format!("bayleaf-graph-retyped-default-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run(&mut session, "graph.new", json!({"domain": "script"})).unwrap();
    run(&mut session, "graph.variable.add", json!({"name": "words", "type": "text", "shape": "list"})).unwrap();
    // Add to List, with a Get List of `words` linked in.
    let add = run(&mut session, "graph.node.fromFile", json!({"variable": "words", "position": [0, 0], "choice": 1})).unwrap()["node"].clone();
    run(&mut session, "graph.node.set", json!({"node": add, "name": "value", "value": "c"})).unwrap();
    let id = u32::try_from(add.as_u64().unwrap()).unwrap();
    let steps = session.history().len();
    run(&mut session, "graph.variable.set", json!({"name": "words", "type": "number"})).unwrap();
    assert_eq!(session.graph().unwrap().graph.value(id, "value"), None, "text does not fit a list of numbers, so the default goes");
    assert_eq!(session.history().len(), steps + 1, "in the same undo step");
    run(&mut session, "edit.undo", Value::Null).unwrap();
    assert_eq!(session.graph().unwrap().graph.value(id, "value"), Some(&json!("c")), "undo brings it back with the text");
    run(&mut session, "edit.redo", Value::Null).unwrap();

    let path = dir.join("words.bscript");
    run(&mut session, "graph.save", json!({"path": path})).unwrap();
    run(&mut session, "graph.close", Value::Null).unwrap();
    let opened = run(&mut session, "graph.open", json!({"path": path})).unwrap();
    assert!(opened.get("warnings").is_none(), "nothing had to be dropped: {opened}");
    assert_eq!(opened["dirty"], json!(false));
    std::fs::remove_dir_all(&dir).ok();
}

/// A file saved with a text default on a list of numbers' Add to List, as the editor wrote them
/// before such defaults went: it opens without the default, says so, and is unsaved.
#[test]
fn a_graph_file_with_a_default_of_another_type_opens_without_it_and_says_so() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-graph-unfit-default-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({
        "format": "bayleaf.graph",
        "version": bayleaf_graph::VERSION,
        "domain": "script",
        "nodes": [
            { "id": 1, "kind": "getList", "position": [-260, 0], "values": { "name": "words", "item": ["number", "text"] } },
            { "id": 2, "kind": "listAdd", "position": [0, 0], "values": { "item": ["number", "text"], "value": "c" } }
        ],
        "links": [{ "from": { "node": 1, "pin": "list" }, "to": { "node": 2, "pin": "list" } }],
        "variables": [{ "name": "words", "type": "number", "shape": "list", "start": [] }]
    });
    let path = dir.join("words.bscript");
    std::fs::write(&path, file.to_string()).unwrap();
    let opened = registry.execute(&mut session, "graph.open", &json!({"path": path})).unwrap();
    let warnings = opened["warnings"].as_array().cloned().unwrap_or_default();
    assert_eq!(warnings.len(), 1, "one value was dropped: {opened}");
    assert!(warnings[0].as_str().is_some_and(|w| w.contains("node 2")), "the warning names the node: {warnings:?}");
    assert_eq!(opened["dirty"], json!(true), "the graph differs from its file until saved");
    let graph = &session.graph().unwrap().graph;
    assert_eq!(graph.value(2, "value"), None);
    assert!(graph.link_into(2, "list").is_some(), "the rest is as the file says");
    std::fs::remove_dir_all(&dir).ok();
}

/// Better reflections by command alone, as an agent does it: Screen Reflections at a low Quality
/// in the post-processing asset the scene uses show a red cube in a mirror cube's face, and a Flat
/// Mirror added to a pool and set (an out-of-range value refused) shows a red block the camera
/// cannot see; each seen through `scene.render`.
#[test]
fn screen_reflections_and_flat_mirrors_are_set_and_seen_by_command_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-mirrors-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Mirrors");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    run(&mut session, "project.new", json!({"path": project}));
    run(&mut session, "scene.new", json!({}));
    let made = run(&mut session, "asset.create", json!({"kind": "postProcessing", "folder": project, "name": "mirrors"}));
    let path = made["path"].as_str().unwrap().to_owned();
    let mut post = run(&mut session, "post.get", json!({"path": path}))["post"].clone();
    post["reflections"] = json!({"enabled": true, "intensity": 1, "maxDistance": 20, "steps": 5});
    run(&mut session, "post.set", json!({"path": path, "post": post}));
    run(&mut session, "scene.settings.set", json!({"postProcessing": "mirrors.bpost"}));

    let transform = |position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]| json!({"position": position, "rotation": rotation, "scale": scale});
    let shape =
        |model: &str, color: [f32; 4], metallic: f32, roughness: f32| json!({"model": model, "color": color, "metallic": metallic, "roughness": roughness});
    let grey = shape("shapes/Plane.glb", [0.5, 0.5, 0.5, 1.0], 0.0, 0.9);
    create(&registry, &mut session, json!({"name": "Floor", "components": {"mesh": grey, "transform": transform([0.0; 3], [0.0; 3], [30.0, 1.0, 30.0])}}));
    // A still pool far behind, with a large red block high above it.
    let water = shape("shapes/Plane.glb", [1.0; 4], 1.0, 0.0);
    let pool = create(
        &registry,
        &mut session,
        json!({"name": "Pool", "components": {"mesh": water, "transform": transform([40.0, 0.1, 40.0], [0.0; 3], [10.0, 1.0, 10.0])}}),
    );
    let mirror = shape("shapes/Cube.glb", [1.0; 4], 1.0, 0.0);
    create(
        &registry,
        &mut session,
        json!({"name": "Mirror", "components": {"mesh": mirror, "transform": transform([0.0, 1.0, 0.0], [0.0, 45.0, 0.0], [2.0; 3])}}),
    );
    let red = shape("shapes/Cube.glb", [1.0, 0.0, 0.0, 1.0], 0.0, 0.9);
    create(&registry, &mut session, json!({"name": "Red", "components": {"mesh": red, "transform": transform([3.2, 0.75, 0.0], [0.0; 3], [1.5; 3])}}));
    let block = shape("shapes/Cube.glb", [1.0, 0.0, 0.0, 1.0], 0.0, 0.9);
    create(&registry, &mut session, json!({"name": "Block", "components": {"mesh": block, "transform": transform([40.0, 40.0, 40.0], [0.0; 3], [30.0; 3])}}));
    for (name, rotation) in [("Sun", [-35.0, -40.0, 0.0]), ("Up", [90.0, 0.0, 0.0])] {
        let light = json!({"color": [1, 1, 1], "intensity": 3, "shadows": false});
        create(&registry, &mut session, json!({"name": name, "components": {"directionalLight": light, "transform": transform([0.0; 3], rotation, [1.0; 3])}}));
    }
    let lens = json!({"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 200});
    let front = create(
        &registry,
        &mut session,
        json!({"name": "Front", "components": {"camera": lens, "transform": transform([0.0, 2.0, 9.0], [-7.6, -3.2, 0.0], [1.0; 3])}}),
    );
    let down = create(
        &registry,
        &mut session,
        json!({"name": "Down", "components": {"camera": lens, "transform": transform([40.0, 5.0, 40.0], [-90.0, 0.0, 0.0], [1.0; 3])}}),
    );

    let render = |session: &mut Session, name: &str, camera: &str| -> Option<bayleaf_render::assets::Image> {
        let png = base.join(name);
        registry.execute(session, "scene.render", &json!({"path": png, "width": 96, "height": 96, "camera": camera})).ok()?;
        bayleaf_render::assets::load_image(&png).ok()
    };
    let pixel = |image: &bayleaf_render::assets::Image, x: u32, y: u32| {
        let at = ((y * image.width + x) * 4) as usize;
        [image.rgba[at], image.rgba[at + 1], image.rgba[at + 2]]
    };
    let red = |p: [u8; 3]| u32::from(p[0]) > u32::from(p[1]) + 60 && u32::from(p[0]) > u32::from(p[2]) + 60;
    let reds = |image: &bayleaf_render::assets::Image| {
        (0..image.height).flat_map(|y| (0..image.width).map(move |x| (x, y))).filter(|&(x, y)| red(pixel(image, x, y))).count()
    };
    // Without the mirror's own pictures (Object Reflections), which would show the red cube too.
    let effects = |session: &mut Session, on: bool| {
        run(session, "project.settings.set", json!({"settings": {"graphics": {"effects": {"reflections": on}, "objectReflections": false}}}));
    };

    // Screen Reflections: the mirror cube's face toward the red cube shows it.
    effects(&mut session, false);
    let Some(plain) = render(&mut session, "plain.png", &front) else {
        assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "scene.render drew nothing");
        return; // no GPU here
    };
    effects(&mut session, true);
    let screen = render(&mut session, "screen.png", &front).unwrap();
    assert!(reds(&screen) > reds(&plain) + 20, "the mirror cube shows the red cube: {} red pixels, {} before", reds(&screen), reds(&plain));

    // A Flat Mirror on the pool: added and set by command, a bad value refused, and seen. Without
    // Scene Reflections, which would show the block too, only the Flat Mirror shows what is off
    // the picture.
    run(&mut session, "project.settings.set", json!({"settings": {"graphics": {"effects": {"reflections": true}, "sceneReflections": false}}}));
    let middle = |image: &bayleaf_render::assets::Image| pixel(image, image.width / 2, image.height / 2);
    let before = middle(&render(&mut session, "pool.png", &down).unwrap());
    assert!(!red(before), "screen reflections cannot show the block off the picture: {before:?}");
    run(&mut session, "scene.component.add", json!({"id": pool, "component": "flatMirror"}));
    let settings = json!({"resolutionScale": 0.5, "intensity": 1, "distortion": 0});
    run(&mut session, "scene.component.set", json!({"id": pool, "component": "flatMirror", "value": settings}));
    let mut bad = settings.clone();
    bad["resolutionScale"] = json!(2);
    assert!(registry.execute(&mut session, "scene.component.set", &json!({"id": pool, "component": "flatMirror", "value": bad})).is_err(), "out of range");
    let after = middle(&render(&mut session, "mirror.png", &down).unwrap());
    assert!(red(after), "the Flat Mirror pool shows the red block above the camera: {after:?}");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn graph_types_lists_a_type_s_own_nodes_and_node_add_makes_one_with_its_values() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
    let listed = registry.execute(&mut session, "graph.types", &json!({"type": "Character"})).unwrap();
    let character = &listed["types"][0];
    assert_eq!(character["valueType"], json!("component/Character"));
    let nodes = character["nodes"].as_array().unwrap();
    let labels: Vec<&str> = nodes.iter().filter_map(|n| n["label"].as_str()).collect();
    for own in ["Walk", "Jump", "On Ground", "Character Velocity", "Set Character Velocity", "Push Character", "Character Height"] {
        assert!(labels.contains(&own), "{own} is a Character's: {labels:?}");
    }
    assert!(!labels.iter().any(|l| l.starts_with("Set Character Height")), "physics fields are not set in play");
    assert!(registry.execute(&mut session, "graph.types", &json!({"type": "Nobody"})).is_err(), "a type that is not there is said");
    // Each listed node is made with its values and takes a Character where it says.
    let height = nodes.iter().find(|n| n["label"] == "Character Height").unwrap();
    let made = registry.execute(&mut session, "graph.node.add", &json!({"kind": height["kind"], "position": [0, 0], "values": height["values"]})).unwrap();
    let get =
        registry.execute(&mut session, "graph.node.add", &json!({"kind": "getComponent", "position": [0, 0], "values": {"component": "Character"}})).unwrap();
    registry
        .execute(
            &mut session,
            "graph.link.add",
            &json!({"from": {"node": get["node"], "pin": "component"}, "to": {"node": made["node"], "pin": height["input"]}}),
        )
        .unwrap();
    let point_light =
        registry.execute(&mut session, "graph.node.add", &json!({"kind": "getComponent", "position": [0, 0], "values": {"component": "Point Light"}})).unwrap();
    let refused = json!({"from": {"node": point_light["node"], "pin": "component"}, "to": {"node": made["node"], "pin": height["input"]}});
    assert!(registry.execute(&mut session, "graph.link.add", &refused).is_err(), "a Point Light is no Character");
}

/// `scene.render` with overlays draws a physics shape's lines over the picture: one in front of a
/// wall as it is, one behind the wall fainter, and says how many parts showed in each look.
#[test]
fn a_rendered_collider_behind_a_wall_is_drawn_fainter_than_one_in_front_of_it() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-hidden-overlays-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let transform = |position: [f32; 3], scale: [f32; 3]| json!({"position": position, "rotation": [0, 0, 0], "scale": scale});
    let wall = json!({"model": "shapes/Cube.glb", "color": [0.5, 0.5, 0.5, 1], "metallic": 0, "roughness": 0.8});
    create(&registry, &mut session, json!({"name": "Wall", "components": {"mesh": wall, "transform": transform([0.0; 3], [8.0, 8.0, 0.2])}}));
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    // In front of the wall, in the top half of the picture; behind it, in the bottom half.
    create(&registry, &mut session, json!({"name": "Front", "components": {"collider": collider, "transform": transform([0.0, 1.0, 1.5], [1.0; 3])}}));
    create(&registry, &mut session, json!({"name": "Behind", "components": {"collider": collider, "transform": transform([0.0, -1.2, -2.0], [1.0; 3])}}));
    let lens = json!({"projection": "perspective", "fov": 50, "size": 5, "near": 0.1, "far": 100});
    let camera = create(&registry, &mut session, json!({"name": "Camera", "components": {"camera": lens, "transform": transform([0.0, 0.0, 6.0], [1.0; 3])}}));
    let png = base.join("overlays.png");
    let params = json!({"path": png, "width": 160, "height": 160, "camera": camera, "overlays": true});
    let result = match registry.execute(&mut session, "scene.render", &params) {
        Ok(result) => result,
        Err(e) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => return eprintln!("no GPU, skipped: {e}"),
        Err(e) => panic!("{e}"),
    };
    assert!(result["overlays"]["seen"].as_u64().unwrap() > 0 && result["overlays"]["hidden"].as_u64().unwrap() > 0, "{result}");
    let image = bayleaf_render::assets::load_image(&png).unwrap();
    // How much greener than grey each half's lines are on average, and how many pixels they take:
    // the physics shapes' colour, which lines crossing each other strengthen at their corners.
    let green = |rows: std::ops::Range<u32>| {
        let greens: Vec<i32> = rows
            .flat_map(|y| (0..image.width).map(move |x| (y * image.width + x) as usize * 4))
            .map(|at| i32::from(image.rgba[at + 1]) - (i32::from(image.rgba[at]) + i32::from(image.rgba[at + 2])) / 2)
            .filter(|g| *g > 8)
            .collect();
        (greens.iter().sum::<i32>() / greens.len().max(1) as i32, greens.len())
    };
    let ((front, _), (behind, pixels)) = (green(0..image.height / 2), green(image.height / 2..image.height));
    assert!(pixels > 20, "the shape behind the wall still shows: {pixels} pixels");
    assert!(front > behind * 3 / 2, "the shape in front is drawn brighter than the one behind: {front} against {behind}");
    std::fs::remove_dir_all(&base).ok();
}
/// A script made by commands alone keeps a Character in a variable of any component, gets it
/// back with As Character and reads its height, then calls a function of the Boss's Health
/// through its component and logs what it gave back; in play mode all of it happens in one step.
#[test]
fn a_script_built_by_commands_casts_a_character_and_calls_another_script_s_function() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params).unwrap();
    let add = |session: &mut Session, kind: &str, values: Value| {
        run(session, "graph.node.add", json!({"kind": kind, "position": [0, 0], "values": values}))["node"].as_u64().unwrap()
    };
    let dir = std::env::temp_dir().join(format!("bayleaf-component-calls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run(&mut session, "scene.saveAs", json!({"path": dir.join("calls.bscene")}));

    // Health: hurt(amount) logs what it took and gives back what is left of 10.
    run(&mut session, "graph.new", json!({"domain": "script"}));
    run(&mut session, "graph.function.add", json!({"name": "hurt"}));
    let declared = json!({"name": "hurt", "inputs": [{"name": "amount", "type": "number"}], "outputs": [{"name": "left", "type": "number"}]});
    run(&mut session, "graph.function.set", declared);
    let begin = add(&mut session, "functionStart", json!({}));
    run(&mut session, "graph.node.set", json!({"node": begin, "name": "function", "value": "hurt"}));
    run(&mut session, "graph.node.set", json!({"node": begin, "name": "inputs", "value": ["amount:number"]}));
    let said = add(&mut session, "log", json!({"message": "hurt"}));
    run(&mut session, "graph.link.add", pins(begin, "then", said, "run"));
    run(&mut session, "graph.link.add", pins(begin, "amount", said, "value"));
    let left = add(&mut session, "subtract", json!({"a": 10}));
    run(&mut session, "graph.link.add", pins(begin, "amount", left, "b"));
    let give = add(&mut session, "functionReturn", json!({}));
    run(&mut session, "graph.node.set", json!({"node": give, "name": "function", "value": "hurt"}));
    run(&mut session, "graph.node.set", json!({"node": give, "name": "outputs", "value": ["left:number"]}));
    run(&mut session, "graph.link.add", pins(said, "then", give, "run"));
    run(&mut session, "graph.link.add", pins(left, "result", give, "left"));
    run(&mut session, "graph.save", json!({"path": dir.join("health.bscript")}));
    let listed = run(&mut session, "graph.functions", json!({"script": "Health"}));
    let hurt = &listed["functions"][0];
    assert_eq!((hurt["name"].as_str(), hurt["invoke"].as_bool()), (Some("hurt"), Some(true)), "{listed}");
    assert_eq!(hurt["outputs"], json!(["left:number"]), "{listed}");

    let character = json!({"height": 1.8, "radius": 0.4, "maxSlope": 45, "stepHeight": 0.3});
    let hero = create(&registry, &mut session, json!({"name": "Hero", "components": {"characterBody": character}}));
    let boss = create(&registry, &mut session, json!({"name": "Boss", "components": {"scripts": [{"module": "health.bscript"}]}}));
    let on_boss = run(&mut session, "graph.functions", json!({"object": boss}));
    assert!(on_boss["functions"].as_array().is_some_and(|f| f.iter().any(|f| f["name"] == "hurt")), "the Boss's scripts' functions: {on_boss}");

    // The caller: held = the Hero's Character; As Character; log its height; Health.hurt(3) on the Boss.
    run(&mut session, "graph.new", json!({"domain": "script"}));
    run(&mut session, "graph.variable.add", json!({"name": "held", "type": "component"}));
    let start = session.graph().unwrap().graph.nodes.iter().find(|n| n.kind == "start").map(|n| u64::from(n.id));
    let start = start.unwrap_or_else(|| add(&mut session, "start", json!({})));
    let find_hero = add(&mut session, "findNamed", json!({"name": "Hero"}));
    let get_character = add(&mut session, "getComponent", json!({"component": "Character"}));
    run(&mut session, "graph.link.add", pins(find_hero, "object", get_character, "target"));
    let keep = add(&mut session, "setVariable", json!({}));
    run(&mut session, "graph.node.set", json!({"node": keep, "name": "name", "value": "held"}));
    run(&mut session, "graph.link.add", pins(start, "then", keep, "run"));
    run(&mut session, "graph.link.add", pins(get_character, "component", keep, "value"));
    let held = add(&mut session, "variable", json!({}));
    run(&mut session, "graph.node.set", json!({"node": held, "name": "name", "value": "held"}));
    let cast = add(&mut session, "asComponent", json!({"type": "Character"}));
    run(&mut session, "graph.link.add", pins(held, "value", cast, "component"));
    // The Character's own nodes come from graph.types; a component of any type does not go in.
    let types = run(&mut session, "graph.types", json!({"type": "Character"}));
    let height = types["types"][0]["nodes"].as_array().unwrap().iter().find(|n| n["label"] == "Character Height").cloned().unwrap();
    let read = add(&mut session, height["kind"].as_str().unwrap(), height["values"].clone());
    let input = height["input"].as_str().unwrap();
    assert!(registry.execute(&mut session, "graph.link.add", &pins(held, "value", read, input)).is_err(), "any component needs As first");
    run(&mut session, "graph.link.add", pins(cast, "component", read, input));
    let told = add(&mut session, "log", json!({"message": "height"}));
    run(&mut session, "graph.link.add", pins(keep, "then", told, "run"));
    run(&mut session, "graph.link.add", pins(read, "value", told, "value"));

    let find_boss = add(&mut session, "findNamed", json!({"name": "Boss"}));
    let get_health = add(&mut session, "getComponent", json!({"component": "Health", "fields": []}));
    run(&mut session, "graph.link.add", pins(find_boss, "object", get_health, "target"));
    let call = add(&mut session, "callFunction", json!({}));
    run(&mut session, "graph.node.set", json!({"node": call, "name": "script", "value": "Health"}));
    let before = session.graph().cloned();
    let missing = json!({"node": call, "name": "function", "value": "heal"});
    assert!(registry.execute(&mut session, "graph.node.set", &missing).is_err(), "Health declares no heal");
    assert_eq!(session.graph().cloned(), before, "a refused function changes nothing");
    run(&mut session, "graph.node.set", json!({"node": call, "name": "function", "value": "hurt"}));
    run(&mut session, "graph.node.set", json!({"node": call, "name": "amount", "value": 3}));
    run(&mut session, "graph.link.add", pins(get_health, "component", call, "component"));
    assert!(registry.execute(&mut session, "graph.link.add", &pins(get_character, "component", call, "component")).is_err(), "a Character is no Health");
    run(&mut session, "graph.link.add", pins(told, "then", call, "run"));
    // What hurt gave back, logged right after the call, and whether it ran.
    let mut last = call;
    for (pin, message) in [("left", "boss left"), ("called", "boss called")] {
        let log = add(&mut session, "log", json!({"message": message}));
        run(&mut session, "graph.link.add", pins(call, pin, log, "value"));
        run(&mut session, "graph.link.add", pins(last, "then", log, "run"));
        last = log;
    }
    run(&mut session, "graph.save", json!({"path": dir.join("caller.bscript")}));
    run(&mut session, "scene.script.add", json!({"id": hero, "module": "caller.bscript"}));

    run(&mut session, "play.start", Value::Null);
    run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 1}));
    let console: Vec<String> = session.console().iter().map(|l| l.text.clone()).collect();
    let at = |text: &str| console.iter().position(|l| l.contains(text));
    assert!(at("height 1.8").is_some(), "the Character came back through As: {console:?}");
    assert!(at("hurt 3").is_some(), "the Boss's Health ran hurt with the input: {console:?}");
    // In the same step, after hurt ran: what it gave back, and that it ran.
    assert!(at("boss left 7").is_some_and(|left| at("hurt 3").is_some_and(|hurt| hurt < left)), "{console:?}");
    assert!(at("boss called true").is_some(), "{console:?}");
    assert!(!session.console().iter().any(|l| l.level == crate::Level::Error), "{console:?}");
    run(&mut session, "play.stop", Value::Null);
    std::fs::remove_dir_all(&dir).ok();
}

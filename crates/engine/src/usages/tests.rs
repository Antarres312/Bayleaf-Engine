//! Where a file is used: the index finds names in each kind of file, looks again cheaply, and
//! renaming or moving files mends what names them, or refuses before anything moves.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{UsageIndex, rewrite_json};
use crate::{CommandRegistry, Session};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new project in a folder of its own, open in a session.
fn project(name: &str) -> (CommandRegistry, Session, PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-usages-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    run(&registry, &mut session, "project.new", json!({"path": dir}));
    (registry, session, dir)
}

fn write(dir: &Path, path: &str, text: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

/// What `asset.usages` gives for `path`: each usage's file and where.
fn usages(registry: &CommandRegistry, session: &mut Session, path: &str) -> Vec<(String, String)> {
    let found = run(registry, session, "asset.usages", json!({"path": path}));
    found["usages"].as_array().unwrap().iter().map(|u| (u["file"].as_str().unwrap().to_owned(), u["where"].as_str().unwrap().to_owned())).collect()
}

fn index_of(dir: &Path) -> UsageIndex {
    let mut index = UsageIndex::default();
    index.refresh(dir, &|_| true);
    index
}

#[test]
fn scenes_and_prefabs_name_files_from_their_objects_components() {
    let (registry, mut session, dir) = project("scenes");
    write(
        &dir,
        "levels/one.bscene",
        r#"{"format": "bayleaf.scene", "version": 74, "settings": {"lighting": "light/day.blight"}, "objects": [
            {"id": "0123456789abcdef0123456789abcdef", "parent": null, "components": {"name": "Crate", "mesh": {"material": "art/wood.bmaterial"},
             "terrain": {"heights": "land/hills.bterrain"}, "textLabel": {"text": "Hi", "font": "fonts/title.ttf"},
             "scripts": [{"path": "scripts/spin.bscript", "properties": {"next": "levels/two.bscene"}}]}}]}"#,
    );
    write(
        &dir,
        "goblin.bprefab",
        r#"{"format": "bayleaf.prefab", "version": 74, "objects": [{"id": "fedcba9876543210fedcba9876543210", "parent": null, "components": {"name": "art/wood.bmaterial", "sprite": {"image": "art/goblin.png"}}}]}"#,
    );
    write(&dir, "archer.bprefab", r#"{"format": "bayleaf.prefab", "version": 74, "base": "goblin.bprefab"}"#);

    let found = run(&registry, &mut session, "asset.usages", json!({"path": "art/wood.bmaterial"}));
    let usage = &found["usages"][0];
    assert_eq!(
        (usage["file"].as_str(), usage["where"].as_str(), usage["kind"].as_str()),
        (Some("levels/one.bscene"), Some("Crate > mesh.material"), Some("Scene"))
    );
    assert_eq!(usage["object"], "0123456789abcdef0123456789abcdef", "the object naming it, to select: {found}");
    assert_eq!(found["usages"].as_array().map(Vec::len), Some(1), "an object's name is not a file: {found}");
    for (file, place) in [
        ("land/hills.bterrain", "Crate > terrain.heights"),
        ("fonts/title.ttf", "Crate > textLabel.font"),
        ("scripts/spin.bscript", "Crate > scripts[0].path"),
        ("levels/two.bscene", "Crate > scripts[0].properties.next"),
        ("light/day.blight", "settings.lighting"),
    ] {
        assert!(usages(&registry, &mut session, file).contains(&("levels/one.bscene".to_owned(), place.to_owned())), "{file} at {place}");
    }
    assert_eq!(usages(&registry, &mut session, "art/goblin.png"), [("goblin.bprefab".to_owned(), "art/wood.bmaterial > sprite.image".to_owned())]);
    assert_eq!(usages(&registry, &mut session, "goblin.bprefab"), [("archer.bprefab".to_owned(), "base".to_owned())], "a variant names its base");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn graphs_name_files_from_their_nodes() {
    let dir = std::env::temp_dir().join(format!("bayleaf-usages-graphs-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let node = |kind: &str, key: &str, file: &str| {
        format!(
            r#"{{"format": "bayleaf.graph", "version": 13, "domain": "x", "nodes": [{{"id": 7, "kind": "{kind}", "position": [0, 0], "values": {{"{key}": "{file}"}}}}]}}"#
        )
    };
    write(&dir, "rock.bmaterial", &node("texture", "image", "art/rock.png"));
    write(&dir, "door.bscript", &node("dataFile", "data", "data/door.bdata"));
    write(&dir, "walk.banim", &node("clip", "keyframes", "anim/walk.btimeline"));
    write(&dir, "guard.bbehaviour", &node("playSound", "sound", "sounds/alarm.wav"));
    let index = index_of(&dir);
    for (file, by) in [
        ("art/rock.png", "rock.bmaterial"),
        ("data/door.bdata", "door.bscript"),
        ("anim/walk.btimeline", "walk.banim"),
        ("sounds/alarm.wav", "guard.bbehaviour"),
    ] {
        let found = index.usages_of(file);
        assert_eq!(found.len(), 1, "{file}: {found:?}");
        assert_eq!(found[0].file, by);
        assert!(found[0].place.text.starts_with("node 7 ("), "{:?}", found[0].place);
        assert_eq!(found[0].place.node, Some(7), "the node naming it, to select");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn interfaces_data_tiles_timelines_and_input_maps_name_files_where_they_say() {
    let dir = std::env::temp_dir().join(format!("bayleaf-usages-assets-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    write(&dir, "hud.bui", r#"{"format": "bayleaf.layout", "version": 5, "styles": ["ui/look.bstyle"], "root": {"kind": "image", "image": "ui/heart.png"}}"#);
    write(&dir, "ui/look.bstyle", r#"{"format": "bayleaf.style", "version": 5, "rules": [{"kind": "label", "set": {"fontFamily": "fonts/round.otf"}}]}"#);
    write(&dir, "goblin.bdata", r#"{"format": "bayleaf.data", "version": 1, "shape": "shapes/enemy.bshape", "values": {"drop": "loot/coin.bprefab"}}"#);
    write(&dir, "tiles.btileset", r#"{"format": "bayleaf.tileset", "version": 5, "image": "art/tiles.png"}"#);
    write(&dir, "door.btimeline", r#"{"format": "bayleaf.timeline", "version": 4, "tracks": [{"kind": "sound", "keys": [{"sound": "sounds/creak.ogg"}]}]}"#);
    let index = index_of(&dir);
    for (file, by, place) in [
        ("ui/look.bstyle", "hud.bui", "styles[0]"),
        ("ui/heart.png", "hud.bui", "root.image"),
        ("fonts/round.otf", "ui/look.bstyle", "rules[0].set.fontFamily"),
        ("shapes/enemy.bshape", "goblin.bdata", "shape"),
        ("loot/coin.bprefab", "goblin.bdata", "values.drop"),
        ("art/tiles.png", "tiles.btileset", "image"),
        ("sounds/creak.ogg", "door.btimeline", "tracks[0].keys[0].sound"),
    ] {
        let found: Vec<(String, String)> = index.usages_of(file).into_iter().map(|u| (u.file, u.place.text)).collect();
        assert_eq!(found, [(by.to_owned(), place.to_owned())], "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn project_settings_name_fonts_stand_ins_input_maps_and_tagged_files() {
    let (registry, mut session, dir) = project("settings");
    write(&dir, "art/sign.png", "");
    write(&dir, "art/sign-pl.png", "");
    write(&dir, "fonts/game.ttf", "");
    write(&dir, "fonts/jp.otf", "");
    let mut settings = run(&registry, &mut session, "project.settings", json!({}))["settings"].clone();
    settings["text"] = json!({"languages": ["en", "pl", "ja"], "defaultLanguage": "en", "font": "fonts/game.ttf", "fonts": {"ja": "fonts/jp.otf"}});
    run(&registry, &mut session, "project.settings.set", json!({"settings": settings}));
    run(&registry, &mut session, "text.file.set", json!({"file": "art/sign.png", "language": "pl", "standIn": "art/sign-pl.png"}));
    run(&registry, &mut session, "pack.create", json!({"name": "Signs"}));
    run(&registry, &mut session, "pack.tag", json!({"files": ["art/sign.png"], "pack": "Signs"}));
    let project = usages(&registry, &mut session, "fonts/game.ttf");
    assert_eq!(project.len(), 1);
    assert!(project[0].0.ends_with(".bproject") && project[0].1 == "settings.text.font", "{project:?}");
    assert_eq!(usages(&registry, &mut session, "fonts/jp.otf")[0].1, "settings.text.fonts.ja");
    assert_eq!(usages(&registry, &mut session, "art/sign-pl.png")[0].1, "settings.text.files.art/sign.png.pl");
    let sign: Vec<String> = usages(&registry, &mut session, "art/sign.png").into_iter().map(|(_, place)| place).collect();
    assert!(sign.contains(&"settings.text.files".to_owned()) && sign.contains(&"packs.files".to_owned()), "a table by file names it by its key: {sign:?}");
    assert_eq!(usages(&registry, &mut session, "input/game.binput")[0].1, "settings.input.map");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn models_name_the_files_beside_them() {
    let dir = std::env::temp_dir().join(format!("bayleaf-usages-models-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    write(
        &dir,
        "models/crate.gltf",
        r#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "crate.bin", "byteLength": 1}], "images": [{"uri": "maps/wood%20grain.png"}, {"uri": "data:image/png;base64,AA"}]}"#,
    );
    write(&dir, "models/box.obj", "mtllib box.mtl\nv 0 0 0\n");
    write(&dir, "models/box.mtl", "newmtl a\nmap_Kd -s 1 1 1 maps/box.png\n");
    let index = index_of(&dir);
    let place = |file: &str| index.usages_of(file).into_iter().map(|u| (u.file, u.place.text)).collect::<Vec<_>>();
    assert_eq!(place("models/crate.bin"), [("models/crate.gltf".to_owned(), "buffers[0].uri".to_owned())]);
    assert_eq!(place("models/maps/wood grain.png"), [("models/crate.gltf".to_owned(), "images[0].uri".to_owned())]);
    assert_eq!(place("models/box.mtl"), [("models/box.obj".to_owned(), "line 1".to_owned())]);
    assert_eq!(place("models/maps/box.png"), [("models/box.mtl".to_owned(), "line 2".to_owned())]);
    assert_eq!(index.usages_of("models/maps").len(), 2, "a folder is used by what names the files in it");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn looking_again_reads_only_the_files_that_changed() {
    let dir = std::env::temp_dir().join(format!("bayleaf-usages-again-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    for n in 0..20 {
        write(&dir, &format!("m{n}.bmaterial"), r#"{"nodes": [{"id": 1, "kind": "texture", "values": {"image": "a.png"}}]}"#);
    }
    let mut index = index_of(&dir);
    let read_first = index.reads;
    assert_eq!(index.usages_of("a.png").len(), 20);
    index.refresh(&dir, &|_| true);
    assert_eq!(index.reads, read_first, "nothing changed, nothing read again");
    write(&dir, "m3.bmaterial", r#"{"nodes": [{"id": 1, "kind": "texture", "values": {"image": "b.png"}}]}"#);
    std::fs::remove_file(dir.join("m4.bmaterial")).unwrap();
    index.refresh(&dir, &|_| true);
    assert_eq!(index.reads, read_first + 1, "only the changed file is read again");
    assert_eq!(index.usages_of("a.png").len(), 18, "a changed file's names and a deleted file's are gone");
    assert_eq!(index.usages_of("b.png").len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unused_files_leave_out_scripts_game_text_and_the_builds_scenes() {
    let (registry, mut session, dir) = project("unused");
    write(&dir, "art/lonely.png", "");
    write(&dir, "art/used.png", "");
    write(&dir, "text/menu.btext", r#"{"format": "bayleaf.text", "version": 1, "texts": {}}"#);
    write(&dir, "scenes/extra.bscene", r#"{"format": "bayleaf.scene", "version": 74, "objects": []}"#);
    write(&dir, "materials/used.bmaterial", r#"{"nodes": [{"id": 1, "kind": "texture", "values": {"image": "art/used.png"}}]}"#);
    write(&dir, "README.md", "not a file the game names");
    let unused = |session: &mut Session| -> Vec<String> {
        let found = run(&registry, session, "asset.unused", json!({}));
        found["unused"].as_array().unwrap().iter().map(|u| u.as_str().unwrap().to_owned()).collect()
    };
    let found = unused(&mut session);
    assert!(found.contains(&"art/lonely.png".to_owned()) && found.contains(&"materials/used.bmaterial".to_owned()), "{found:?}");
    for kept in ["art/used.png", "scripts/spin.bscript", "text/menu.btext", "scenes/extra.bscene", "README.md", "scenes/main.bscene"] {
        assert!(!found.contains(&kept.to_owned()), "{kept} is not listed: {found:?}");
    }
    // A build naming its scenes leaves the others unused.
    let mut settings = run(&registry, &mut session, "project.settings", json!({}))["settings"].clone();
    settings["game"]["scenes"] = json!(["scenes/main.bscene"]);
    run(&registry, &mut session, "project.settings.set", json!({"settings": settings}));
    let found = unused(&mut session);
    assert!(found.contains(&"scenes/extra.bscene".to_owned()) && !found.contains(&"scenes/main.bscene".to_owned()), "{found:?}");
    let in_art = run(&registry, &mut session, "asset.unused", json!({"folder": "art"}));
    assert_eq!(in_art["unused"], json!(["art/lonely.png"]));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn usages_and_unused_stay_inside_the_read_roots() {
    let (registry, mut session, dir) = project("roots");
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&scenes), std::slice::from_ref(&scenes)).unwrap()));
    assert!(registry.execute(&mut session, "asset.usages", &json!({"path": dir.join("materials/ground.bmaterial")})).is_err(), "a file outside the read roots");
    assert!(registry.execute(&mut session, "asset.usages", &json!({"path": scenes.join("main.bscene")})).is_err(), "the project, which it reads, is outside");
    assert!(registry.execute(&mut session, "asset.unused", &json!({})).is_err());
    session.set_confinement(None);
    assert!(registry.execute(&mut session, "asset.unused", &json!({"folder": std::env::temp_dir()})).is_err(), "a folder outside the project");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn writing_strings_anew_keeps_the_rest_of_the_text_as_it_was() {
    let text = "{\r\n  \"name\": \"a.png\",\r\n  \"image\" :  \"a.png\",\r\n  \"list\": [ \"a.png\", 1, true ],\r\n  \"a.png\": {\"say\": \"\\\"quoted\\\" \\u00e9\"}\r\n}\r\n";
    let new = rewrite_json(text, |s, under| (s == "a.png" && under != Some("name")).then(|| "b/ä.png".to_owned())).unwrap();
    assert_eq!(
        new,
        text.replacen("\"image\" :  \"a.png\"", "\"image\" :  \"b/ä.png\"", 1).replacen("[ \"a.png\"", "[ \"b/ä.png\"", 1).replacen(
            "\"a.png\": {",
            "\"b/ä.png\": {",
            1
        )
    );
    assert_eq!(rewrite_json(text, |_, _| None), None, "nothing to change");
    assert_eq!(rewrite_json("{\"a\": \"unfinished", |_, _| Some(String::new())), None, "not JSON enough to read");
}

#[test]
fn renaming_a_prefab_mends_the_scenes_and_variants_naming_it() {
    let (registry, mut session, dir) = project("prefab");
    let made = run(&registry, &mut session, "scene.object.create", json!({"name": "Goblin"}));
    run(&registry, &mut session, "scene.prefab.create", json!({"id": made["id"], "path": dir.join("chars/goblin.bprefab")}));
    run(&registry, &mut session, "prefab.variant.create", json!({"base": "chars/goblin.bprefab", "path": dir.join("chars/archer.bprefab")}));
    run(&registry, &mut session, "scene.save", json!({}));
    write(&dir, "scenes/other.bscene", &read(&dir, "scenes/main.bscene"));
    let variant_before = read(&dir, "chars/archer.bprefab");

    let renamed = run(&registry, &mut session, "asset.rename", json!({"path": "chars/goblin.bprefab", "name": "Orc"}));
    let mut mended: Vec<&str> = renamed["mended"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    mended.sort_unstable();
    assert_eq!(mended, ["chars/archer.bprefab", "scenes/main.bscene", "scenes/other.bscene"], "{renamed}");
    for file in mended {
        let text = read(&dir, file);
        assert!(text.contains("\"chars/Orc.bprefab\"") && !text.contains("goblin.bprefab"), "{file}: {text}");
    }
    assert_eq!(read(&dir, "chars/archer.bprefab"), variant_before.replace("chars/goblin.bprefab", "chars/Orc.bprefab"), "only the name changes");
    // The open scene names it anew too, and the variant still reads.
    assert_eq!(
        session.scene().component(bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap(), "prefab").unwrap()["source"],
        "chars/Orc.bprefab"
    );
    assert!(!session.is_dirty(), "mending in memory changes nothing that is not saved");
    run(&registry, &mut session, "scene.prefab.place", json!({"path": "chars/archer.bprefab"}));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn moving_a_folder_mends_the_materials_graphs_and_interfaces_naming_its_files() {
    let (registry, mut session, dir) = project("folder");
    write(&dir, "art/stone.png", "");
    write(&dir, "art/ui/heart.png", "");
    let material = "{\n  \"format\": \"bayleaf.graph\",\n  \"version\": 13,\n  \"domain\": \"material\",\n  \"nodes\": [\n    { \"id\": 4, \"kind\": \"texture\", \"position\": [0.0, 0.0], \"values\": { \"image\": \"art/stone.png\" } }\n  ],\n  \"links\": []\n}\n";
    write(&dir, "materials/stone.bmaterial", material);
    write(&dir, "scripts/look.bscript", &material.replace("material\"", "script\"").replace("art/stone.png", "art/ui/heart.png"));
    write(&dir, "hud.bui", r#"{"format": "bayleaf.layout", "version": 5, "root": {"kind": "image", "image": "art/ui/heart.png"}}"#);
    write(&dir, "models/crate.gltf", r#"{"images": [{"uri": "../art/stone.png"}]}"#);
    run(&registry, &mut session, "graph.open", json!({"path": dir.join("materials/stone.bmaterial")}));
    run(&registry, &mut session, "asset.create", json!({"kind": "folder", "folder": "", "name": "media"}));

    let moved = run(&registry, &mut session, "asset.move", json!({"paths": ["art"], "folder": "media"}));
    let mut mended: Vec<&str> = moved["mended"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    mended.sort_unstable();
    assert_eq!(mended, ["hud.bui", "materials/stone.bmaterial", "scripts/look.bscript"], "{moved}");
    assert_eq!(read(&dir, "materials/stone.bmaterial"), material.replace("art/stone.png", "media/art/stone.png"), "the file's layout stays");
    assert!(read(&dir, "scripts/look.bscript").contains("\"media/art/ui/heart.png\""));
    assert!(read(&dir, "hud.bui").contains("\"media/art/ui/heart.png\""));
    let open = run(&registry, &mut session, "graph.get", json!({}));
    assert!(open.to_string().contains("media/art/stone.png") && !open["dirty"].as_bool().unwrap_or(false), "the open graph follows: {open}");
    assert!(dir.join("media/art/stone.png").is_file());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_names_its_moved_files_anew_beside_it_and_says_what_it_cannot() {
    let (registry, mut session, dir) = project("model");
    write(&dir, "models/crate.gltf", "{\"images\": [{\"uri\": \"crate.png\"}], \"buffers\": [{\"uri\": \"crate.bin\"}]}\n");
    write(&dir, "models/crate.png", "");
    write(&dir, "models/crate.bin", "");
    write(&dir, "models/box.obj", "mtllib box.mtl\r\nv 0 0 0\r\n");
    write(&dir, "models/box.mtl", "newmtl a\r\nmap_Kd box.png\r\n");
    write(&dir, "models/box.png", "");
    run(&registry, &mut session, "asset.create", json!({"kind": "folder", "folder": "models", "name": "maps"}));
    run(&registry, &mut session, "asset.create", json!({"kind": "folder", "folder": "", "name": "elsewhere"}));

    let moved = run(&registry, &mut session, "asset.move", json!({"paths": ["models/crate.png", "models/box.png"], "folder": "models/maps"}));
    assert!(read(&dir, "models/crate.gltf").contains("\"maps/crate.png\""), "{moved}");
    assert_eq!(read(&dir, "models/box.mtl"), "newmtl a\r\nmap_Kd maps/box.png\r\n", "its line endings stay");
    // A model's files may not be named from outside its folder: said, not written.
    let moved = run(&registry, &mut session, "asset.move", json!({"paths": ["models/crate.bin"], "folder": "elsewhere"}));
    assert_eq!(moved["notMended"][0]["file"], "models/crate.gltf", "{moved}");
    assert!(read(&dir, "models/crate.gltf").contains("\"crate.bin\""));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_naming_a_moved_one_outside_the_write_roots_refuses_the_move_before_anything_moves() {
    let (registry, mut session, dir) = project("refused");
    write(&dir, "art/stone.png", "");
    write(&dir, "materials/stone.bmaterial", r#"{"nodes": [{"id": 1, "kind": "texture", "values": {"image": "art/stone.png"}}]}"#);
    run(&registry, &mut session, "asset.create", json!({"kind": "folder", "folder": "art", "name": "old"}));
    let before = read(&dir, "materials/stone.bmaterial");
    let art = dir.join("art");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&art)).unwrap()));
    assert!(registry.execute(&mut session, "asset.move", &json!({"paths": [art.join("stone.png")], "folder": art.join("old")})).is_err());
    assert!(registry.execute(&mut session, "asset.rename", &json!({"path": art.join("stone.png"), "name": "rock"})).is_err());
    assert!(art.join("stone.png").is_file() && !art.join("old/stone.png").exists() && !art.join("rock.png").exists(), "nothing moved");
    assert_eq!(read(&dir, "materials/stone.bmaterial"), before, "nothing mended");
    // A file nothing outside the roots names still moves.
    write(&dir, "art/lonely.png", "");
    let moved = run(&registry, &mut session, "asset.move", json!({"paths": [art.join("lonely.png")], "folder": art.join("old")}));
    assert_eq!(moved["mended"], json!([]));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_mended_within_the_same_time_step_at_the_same_size_is_read_again() {
    let (registry, mut session, dir) = project("same-size");
    write(&dir, "art/aa.png", "");
    write(&dir, "materials/rock.bmaterial", r#"{"nodes": [{"id": 1, "kind": "texture", "values": {"image": "art/aa.png"}}]}"#);
    let material = dir.join("materials/rock.bmaterial");
    assert_eq!(usages(&registry, &mut session, "art/aa.png").len(), 1);
    let looked_at = std::fs::metadata(&material).unwrap().modified().unwrap();

    run(&registry, &mut session, "asset.rename", json!({"path": "art/aa.png", "name": "bb.png"}));
    // As if written within the same step of the file system's clock: the name is as long, so the
    // size is the same, and the time is put back.
    std::fs::File::options().write(true).open(&material).unwrap().set_modified(looked_at).unwrap();
    assert!(read(&dir, "materials/rock.bmaterial").contains("\"art/bb.png\""));
    assert_eq!(usages(&registry, &mut session, "art/bb.png").len(), 1, "the mended file is read again");
    assert!(usages(&registry, &mut session, "art/aa.png").is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

//! Fonts of a project: the commands, the settings that choose a font for each language, and what
//! an export takes along and warns of.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project in a fresh folder named after `name`.
fn project(registry: &CommandRegistry, session: &mut Session, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-fonts-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(session, "project.new", &json!({"path": dir})).unwrap();
    dir
}

/// A face from craft-fonts (`CRAFT_FONTS_DIR`), or `None` with a note when there is no checkout.
fn craft_face(relative: &str) -> Option<PathBuf> {
    let Some(dir) = std::env::var_os("CRAFT_FONTS_DIR").filter(|d| !d.is_empty()) else {
        eprintln!("skipped: set CRAFT_FONTS_DIR to a craft-fonts checkout to test with a real font");
        return None;
    };
    let path = PathBuf::from(dir).join("fonts").join(relative);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("skipped: {} is not in the craft-fonts checkout", path.display());
        None
    }
}

/// Copies `face` into the project as `relative`, its OS/2 fsType set to `fs_type` when given.
fn add_font(dir: &Path, face: &Path, relative: &str, fs_type: Option<u16>) {
    let mut bytes = std::fs::read(face).unwrap();
    if let Some(value) = fs_type {
        // The OS/2 table's place, from the table directory.
        let tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
        let record = (0..tables).map(|i| 12 + i * 16).find(|r| &bytes[*r..*r + 4] == b"OS/2").unwrap();
        let offset = u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
        bytes[offset + 8..offset + 10].copy_from_slice(&value.to_be_bytes());
    }
    let path = dir.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn font_commands_refuse_paths_outside_the_roots_and_files_that_are_not_fonts() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = project(&registry, &mut session, "confined");
    let outside = dir.parent().unwrap().join(format!("bayleaf-fonts-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("stolen.ttf"), b"not even a font").unwrap();
    std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let extra = |id: &str| match id {
        "asset.font.covers" => json!({"text": "a"}),
        "asset.importSettings.set" => json!({"settings": {"font": {}}}),
        _ => json!({}),
    };
    for id in ["asset.font.rebuild", "asset.font.covers", "asset.importSettings.set"] {
        for path in [outside.join("stolen.ttf"), PathBuf::from("..").join(outside.file_name().unwrap()).join("stolen.ttf")] {
            let mut params = extra(id);
            params["path"] = json!(path);
            let refused = registry.execute(&mut session, id, &params).unwrap_err();
            assert!(refused.to_string().contains("outside the allowed folders"), "{id} {}: {refused}", path.display());
        }
    }
    assert!(registry.execute(&mut session, "asset.font.rebuild", &json!({"path": "notes.txt"})).is_err(), "not a font");
    assert!(!dir.join(".build").join("fonts").exists(), "nothing was baked");
    let listed = registry.execute(&mut session, "asset.font.list", &Value::Null).unwrap();
    assert_eq!(listed["fonts"], json!([]), "a new project has no fonts");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&outside).ok();
}

#[test]
fn a_font_for_each_language_is_checked_and_chosen_by_the_language() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = project(&registry, &mut session, "settings");
    let set = |session: &mut Session, text: Value| registry.execute(session, "project.settings.set", &json!({"settings": {"text": text}}));
    let base = json!({"languages": ["en", "ja"], "defaultLanguage": "en"});
    let with = |extra: Value| {
        let mut text = base.clone();
        text.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        text
    };
    assert!(set(&mut session, with(json!({"fonts": {"ko": "fonts/kr.otf"}}))).is_err(), "a language the game does not have");
    assert!(set(&mut session, with(json!({"fonts": {"ja": "../fonts/jp.otf"}}))).is_err(), "outside the project");
    assert!(set(&mut session, with(json!({"font": "fonts/title.png"}))).is_err(), "not a font");
    set(&mut session, with(json!({"font": "fonts/title.ttf", "fonts": {"ja": "fonts/jp.otf"}}))).unwrap();
    let settings = crate::project_cmds::settings_of(&session).text;
    assert_eq!(settings.font_for("ja"), Some("fonts/jp.otf"));
    assert_eq!(settings.font_for("ja-JP"), Some("fonts/jp.otf"), "by its language part");
    assert_eq!(settings.font_for("en"), Some("fonts/title.ttf"), "else the game's font");
    let read = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(read["settings"]["text"]["fonts"]["ja"], "fonts/jp.otf", "{read}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_languages_font_follows_it_when_renamed_and_goes_with_it() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = project(&registry, &mut session, "font-set");
    registry.execute(&mut session, "text.language.add", &json!({"language": "ja"})).unwrap();
    let set = |session: &mut Session, params: Value| registry.execute(session, "text.font.set", &params);
    assert!(set(&mut session, json!({"language": "ko", "font": "fonts/kr.otf"})).is_err(), "a language the game does not have");
    assert!(set(&mut session, json!({"language": "ja", "font": "../jp.otf"})).is_err(), "outside the project");
    set(&mut session, json!({"font": "fonts/body.ttf"})).unwrap();
    set(&mut session, json!({"language": "ja", "font": "fonts\\jp.otf"})).unwrap();
    let text = || crate::project_cmds::settings_of(&session).text;
    assert_eq!(text().font_for("ja"), Some("fonts/jp.otf"), "kept with forward slashes");

    registry.execute(&mut session, "text.language.rename", &json!({"language": "ja", "to": "ja-JP"})).unwrap();
    let renamed = crate::project_cmds::settings_of(&session).text;
    assert_eq!(renamed.fonts.get("ja-JP").map(String::as_str), Some("fonts/jp.otf"), "the font moves with the language");
    assert!(!renamed.fonts.contains_key("ja"));

    set(&mut session, json!({"font": ""})).unwrap();
    assert_eq!(crate::project_cmds::settings_of(&session).text.font_for("en"), None, "an empty font clears the game's");
    registry.execute(&mut session, "text.language.remove", &json!({"language": "ja-JP"})).unwrap();
    assert!(crate::project_cmds::settings_of(&session).text.fonts.is_empty(), "the font goes with its language");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn atlases_go_beside_their_fonts_in_the_game() {
    let Some(face) = craft_face("source-sans-3/SourceSans3-Regular.ttf") else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-fonts-pack-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    add_font(&dir, &face, "fonts/Body.ttf", None);
    let mut packed = vec![("fonts/Body.ttf".to_owned(), std::fs::read(dir.join("fonts/Body.ttf")).unwrap()), ("a.png".to_owned(), vec![1])];
    crate::font_cmds::pack_atlases(&dir, &mut packed).unwrap();
    let names: Vec<&str> = packed.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"fonts/Body.ttf.batlas") && names.contains(&"fonts/Body.ttf.batlas.png"), "{names:?}");
    let (_, text) = packed.iter().find(|(n, _)| n == "fonts/Body.ttf.batlas").unwrap();
    let file = bayleaf_render::assets::font::AtlasFile::from_text(std::str::from_utf8(text).unwrap()).unwrap();
    assert!(file.glyphs.len() > 90, "the Latin letters, baked");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn fonts_are_listed_baked_and_checked_for_export() {
    let Some(latin) = craft_face("source-sans-3/SourceSans3-Regular.ttf") else { return };
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = project(&registry, &mut session, "export");
    add_font(&dir, &latin, "fonts/Body.ttf", None);
    add_font(&dir, &latin, "fonts/Locked.ttf", Some(0x0002));
    let listed = registry.execute(&mut session, "asset.font.list", &Value::Null).unwrap();
    let fonts = listed["fonts"].as_array().unwrap();
    assert_eq!(fonts.len(), 2, "{listed}");
    let locked = fonts.iter().find(|f| f["path"] == "fonts/Locked.ttf").unwrap();
    assert_eq!((locked["embedding"].as_str(), locked["allowed"].as_bool()), (Some("restricted"), Some(false)));
    assert!(fonts.iter().any(|f| f["path"] == "fonts/Body.ttf" && f["allowed"] == true && f["glyphs"].as_u64() > Some(100)));

    // The import settings choose what is baked; rebuilding writes the atlas into the cache.
    registry
        .execute(&mut session, "asset.importSettings.set", &json!({"path": "fonts/Body.ttf", "settings": {"font": {"ranges": ["digits"], "atlasSize": 256}}}))
        .unwrap();
    let baked = registry.execute(&mut session, "asset.font.rebuild", &json!({"path": "fonts/Body.ttf"})).unwrap();
    assert!(dir.join(baked["atlas"].as_str().unwrap()).is_file() && baked["size"] == 256, "{baked}");
    let digits = baked["glyphs"].as_u64().unwrap();
    registry
        .execute(&mut session, "asset.importSettings.set", &json!({"path": "fonts/Body.ttf", "settings": {"font": {"ranges": ["latin", "cyrillic"]}}}))
        .unwrap();
    let more = registry.execute(&mut session, "asset.font.rebuild", &json!({"path": "fonts/Body.ttf"})).unwrap();
    assert!(more["glyphs"].as_u64().unwrap() > digits, "more ranges, more glyphs: {more}");
    let covers = registry.execute(&mut session, "asset.font.covers", &json!({"path": "fonts/Body.ttf", "text": "Zażółć 日本"})).unwrap();
    assert_eq!(covers["missing"], json!(["日", "本"]), "a Latin face has no Japanese");

    // The export check: the locked font, and Japanese, which no font of the game has.
    let set = json!({"settings": {"text": {"languages": ["en", "ja"], "defaultLanguage": "en", "font": "fonts/Body.ttf"}}});
    registry.execute(&mut session, "project.settings.set", &set).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &Value::Null).unwrap();
    let messages: Vec<&str> = check["findings"].as_array().unwrap().iter().filter_map(|f| f["message"].as_str()).collect();
    assert!(messages.iter().any(|m| m.contains("Locked.ttf") && m.contains("does not let a game carry it")), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("draws ja") && m.contains("日")), "{messages:?}");
    assert!(!messages.iter().any(|m| m.contains("draws en")), "English is covered: {messages:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_labels_key_shows_its_text_in_the_default_language_outside_play_too() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = project(&registry, &mut session, "label-key");
    registry.execute(&mut session, "text.language.add", &json!({"language": "pl"})).unwrap();
    std::fs::create_dir_all(dir.join("text")).unwrap();
    registry.execute(&mut session, "asset.create", &json!({"kind": "gameText", "folder": "text", "name": "signs"})).unwrap();
    registry.execute(&mut session, "text.set", &json!({"path": "text/signs.btext", "key": "sign.welcome", "language": "en", "text": "Welcome"})).unwrap();
    registry.execute(&mut session, "text.set", &json!({"path": "text/signs.btext", "key": "sign.welcome", "language": "pl", "text": "Witaj"})).unwrap();
    let label = |key: &str, text: &str| bayleaf_scene::components::TextLabel { key: key.to_owned(), text: text.to_owned(), ..Default::default() };
    let shown = |session: &Session, key: &str, text: &str| crate::font_cmds::label_text(session, bayleaf_core::StableId::random().unwrap(), &label(key, text));
    assert_eq!(shown(&session, "sign.welcome", "Hello"), "Welcome", "the key's text, not the label's own, in the editor");
    assert_eq!(shown(&session, "no.such.key", "Hello"), "Hello", "a key no table gives keeps the label's own text");
    assert_eq!(shown(&session, "no.such.key", ""), "no.such.key", "and with none, the key");
    registry.execute(&mut session, "text.language.setDefault", &json!({"language": "pl"})).unwrap();
    assert_eq!(shown(&session, "sign.welcome", ""), "Witaj", "the default language's text");
    registry.execute(&mut session, "text.set", &json!({"path": "text/signs.btext", "key": "sign.welcome", "language": "pl", "text": "Dzień dobry"})).unwrap();
    assert_eq!(shown(&session, "sign.welcome", ""), "Dzień dobry", "a changed text shows at once");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_label_naming_no_font_draws_in_the_built_in_face_without_a_window_or_says_why_not() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = registry.execute(&mut session, "scene.object.create", &json!({"name": "Sign"})).unwrap()["id"].clone();
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "textLabel"})).unwrap();
    let render = |session: &mut Session, text: &str| {
        registry
            .execute(session, "scene.component.set", &json!({"id": id, "component": "textLabel", "value": {"text": text, "size": 1.0, "color": [1, 1, 1, 1]}}))
            .unwrap();
        registry.execute(session, "scene.render", &json!({"width": 64, "height": 64}))
    };
    let (blank, words) = match (render(&mut session, ""), render(&mut session, "WWW")) {
        (Ok(blank), Ok(words)) => (blank, words),
        (Err(e), _) | (_, Err(e)) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() => return eprintln!("no GPU, skipped: {e}"),
        (Err(e), _) | (_, Err(e)) => panic!("{e}"),
    };
    let warnings = words["warnings"].to_string();
    match crate::font_cmds::BUILTIN_FACE {
        Some(_) => {
            assert!(!warnings.contains("draws nothing"), "{warnings}");
            assert_ne!(blank["png"], words["png"], "the words show in the picture");
        }
        None => assert!(warnings.contains("draws nothing") && warnings.contains("CRAFT_FONTS_DIR"), "says why and how: {warnings}"),
    }
}

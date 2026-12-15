use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project in a folder of its own, open in a fresh session.
fn project(name: &str) -> (CommandRegistry, Session, std::path::PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-text-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty"})).unwrap();
    (registry, session, dir)
}

fn set_languages(registry: &CommandRegistry, session: &mut Session, languages: &[&str], default: &str) -> Result<Value, crate::CommandError> {
    let mut settings = registry.execute(session, "project.settings", &Value::Null).unwrap()["settings"].clone();
    settings["text"] = json!({"languages": languages, "defaultLanguage": default});
    registry.execute(session, "project.settings.set", &json!({ "settings": settings }))
}

#[test]
fn the_projects_languages_are_checked_and_kept() {
    let (registry, mut session, dir) = project("languages");
    let settings = registry.execute(&mut session, "project.settings", &Value::Null).unwrap();
    assert_eq!(settings["settings"]["text"]["defaultLanguage"], "en", "a project starts in English");
    assert!(set_languages(&registry, &mut session, &[], "en").is_err(), "no language");
    assert!(set_languages(&registry, &mut session, &["en", "pl"], "de").is_err(), "a default that is not one of them");
    assert!(set_languages(&registry, &mut session, &["en", "EN"], "en").is_err(), "one language twice");
    assert!(set_languages(&registry, &mut session, &["en", "polish"], "en").is_err(), "not a language code");
    set_languages(&registry, &mut session, &["pl", "en"], "pl").unwrap();
    let text = crate::project_cmds::settings_of(&session).text;
    assert_eq!((text.languages, text.default_language), (vec!["pl".to_owned(), "en".to_owned()], "pl".to_owned()));
    std::fs::remove_dir_all(&dir).ok();
}

/// A text table made with `asset.create` in the project's `text` folder.
fn new_table(registry: &CommandRegistry, session: &mut Session, dir: &std::path::Path) -> String {
    std::fs::create_dir_all(dir.join("text")).unwrap();
    registry.execute(session, "asset.create", &json!({"kind": "gameText", "folder": "text", "name": "menu"})).unwrap();
    "text/menu.btext".to_owned()
}

#[test]
fn text_commands_edit_keys_and_texts_in_the_projects_languages() {
    let (registry, mut session, dir) = project("edit");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let read = |session: &mut Session| registry.execute(session, "text.table.get", &json!({"path": path})).unwrap();
    assert_eq!(read(&mut session)["table"]["texts"]["menu.start"]["en"], "Start", "a new table starts with a key in the default language");
    assert_eq!(read(&mut session)["missing"], json!([{"language": "pl", "key": "menu.start"}]));
    registry.execute(&mut session, "text.set", &json!({"path": path, "key": "menu.start", "language": "PL", "text": "Rozpocznij"})).unwrap();
    assert_eq!(read(&mut session)["table"]["texts"]["menu.start"]["pl"], "Rozpocznij", "the project's spelling of the language");
    assert!(
        registry.execute(&mut session, "text.set", &json!({"path": path, "key": "menu.start", "language": "de", "text": "Start"})).is_err(),
        "a language the project does not have"
    );
    registry.execute(&mut session, "text.key.add", &json!({"path": path, "key": "menu.quit"})).unwrap();
    assert!(registry.execute(&mut session, "text.key.add", &json!({"path": path, "key": "menu.quit"})).is_err(), "a key twice");
    assert!(registry.execute(&mut session, "text.key.add", &json!({"path": path, "key": "menu quit"})).is_err(), "a space in a key");
    registry.execute(&mut session, "text.key.rename", &json!({"path": path, "key": "menu.start", "to": "menu.play"})).unwrap();
    assert!(registry.execute(&mut session, "text.key.rename", &json!({"path": path, "key": "menu.play", "to": "menu.quit"})).is_err(), "onto a key it has");
    assert_eq!(read(&mut session)["table"]["texts"]["menu.play"]["pl"], "Rozpocznij", "a renamed key keeps its texts");
    registry.execute(&mut session, "text.key.remove", &json!({"path": path, "key": "menu.quit"})).unwrap();
    assert!(read(&mut session)["table"]["texts"].get("menu.quit").is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn renaming_a_language_renames_it_in_every_table_and_removing_keeps_the_texts() {
    let (registry, mut session, dir) = project("rename");
    set_languages(&registry, &mut session, &["en", "pt"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    registry.execute(&mut session, "text.set", &json!({"path": path, "key": "menu.start", "language": "pt", "text": "Iniciar"})).unwrap();
    let renamed = registry.execute(&mut session, "text.language.rename", &json!({"language": "pt", "to": "pt-BR"})).unwrap();
    assert_eq!(renamed["languages"], json!(["en", "pt-BR"]));
    assert_eq!(renamed["tables"], json!([path]));
    let read = registry.execute(&mut session, "text.table.get", &json!({"path": path})).unwrap();
    assert_eq!(read["table"]["texts"]["menu.start"], json!({"en": "Start", "pt-BR": "Iniciar"}));
    assert!(registry.execute(&mut session, "text.language.remove", &json!({"language": "en"})).is_err(), "the default language stays");
    registry.execute(&mut session, "text.language.setDefault", &json!({"language": "pt-br"})).unwrap();
    let removed = registry.execute(&mut session, "text.language.remove", &json!({"language": "en"})).unwrap();
    assert_eq!((removed["languages"].clone(), removed["defaultLanguage"].clone()), (json!(["pt-BR"]), json!("pt-BR")));
    let read = registry.execute(&mut session, "text.table.get", &json!({"path": path})).unwrap();
    assert_eq!(read["table"]["texts"]["menu.start"]["en"], "Start", "a removed language's texts stay in the tables");
    registry.execute(&mut session, "text.language.add", &json!({"language": "de"})).unwrap();
    assert!(registry.execute(&mut session, "text.language.add", &json!({"language": "DE"})).is_err(), "a language twice");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tables_go_out_to_translators_and_come_back_inside_the_confinement() {
    let (registry, mut session, dir) = project("translators");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    for to in ["text/menu.csv", "text/menu.tsv"] {
        registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": {"texts": {"menu.start": {"en": "Start"}}}})).unwrap();
        let out = registry.execute(&mut session, "text.export", &json!({"path": path, "to": to})).unwrap();
        assert_eq!(out["keys"], 1, "{to}");
        let written = std::fs::read_to_string(dir.join(to)).unwrap();
        // A translator fills in the Polish column and adds a key.
        let separator = if to.ends_with("csv") { "," } else { "\t" };
        let translated = written.replace(&format!("menu.start{separator}Start{separator}"), &format!("menu.start{separator}Start{separator}Rozpocznij"))
            + &format!("menu.quit{separator}{separator}Wyjdź\r\n");
        std::fs::write(dir.join(to), translated).unwrap();
        let back = registry.execute(&mut session, "text.import", &json!({"path": path, "from": to})).unwrap();
        assert_eq!((back["keys"].clone(), back["added"].clone()), (json!(2), json!(1)), "{to}");
        let read = registry.execute(&mut session, "text.table.get", &json!({"path": path})).unwrap();
        assert_eq!(read["table"]["texts"]["menu.start"], json!({"en": "Start", "pl": "Rozpocznij"}), "{to}");
        assert_eq!(read["table"]["texts"]["menu.quit"], json!({"pl": "Wyjdź"}), "{to}: an empty cell changes nothing");
    }
    std::fs::write(dir.join("text/german.csv"), "key,de\nmenu.start,Starten\n").unwrap();
    assert!(
        registry.execute(&mut session, "text.import", &json!({"path": path, "from": "text/german.csv"})).is_err(),
        "a column the project has no language for"
    );

    let outside = std::env::temp_dir().join(format!("bayleaf-text-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("menu.csv"), "key,en\nmenu.start,Go\n").unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    assert!(registry.execute(&mut session, "text.export", &json!({"path": path, "to": outside.join("out.csv")})).is_err(), "writing outside is refused");
    assert!(!outside.join("out.csv").exists());
    assert!(registry.execute(&mut session, "text.import", &json!({"path": path, "from": outside.join("menu.csv")})).is_err(), "reading outside is refused");
    assert!(registry.execute(&mut session, "text.table.get", &json!({"path": outside.join("menu.btext")})).is_err(), "a table outside is refused");
    session.set_confinement(None);
    std::fs::remove_dir_all(&outside).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_check_lists_missing_texts_clashing_keys_and_placeholders_that_differ() {
    let (registry, mut session, dir) = project("check");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let table = json!({"texts": {
        "hud.score": {"en": "Score: {score}", "pl": "Wynik: {wynik}"},
        "menu.start": {"en": "Start", "pl": "Start"},
    }});
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": table})).unwrap();
    registry.execute(&mut session, "text.table.set", &json!({"path": "text/other.btext", "table": {"texts": {"menu.start": {"en": "Go"}}}})).unwrap();
    let check = registry.execute(&mut session, "text.check", &Value::Null).unwrap();
    assert_eq!((check["tables"].clone(), check["keys"].clone()), (json!(2), json!(2)));
    assert_eq!(check["missing"], json!([{"language": "pl", "key": "menu.start", "table": "text/other.btext"}]));
    assert_eq!(check["clashes"], json!([{"key": "menu.start", "tables": [path, "text/other.btext"]}]));
    assert_eq!(check["placeholders"], json!([{"key": "hud.score", "language": "pl", "table": path}]));
    // The export check warns of the same: the missing Polish text and the key two tables give.
    let report = crate::export::check(&session, crate::export::Platform::current(), crate::export::ScriptMode::default(), None).unwrap();
    let warnings: Vec<&str> = report.findings.iter().filter(|f| f.severity == crate::export::Severity::Warning).map(|f| f.message.as_str()).collect();
    assert!(warnings.iter().any(|w| w.contains("no pl text")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("menu.start")), "{warnings:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// An interface element bound to a game text shows it in the language the game plays in, and
/// follows a change while playing; the choice is kept for the next play.
#[test]
fn interfaces_follow_the_language_and_the_choice_is_kept_for_the_next_play() {
    let (registry, mut session, dir) = project("play");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    crate::game_text::write_language(&session, "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let table = json!({"texts": {"menu.start": {"en": "Start", "pl": "Rozpocznij"}, "hud.score": {"en": "Score: {score}"}}});
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": table})).unwrap();
    let mut layout = bayleaf_interface::Layout::starter();
    layout.root.children[1].bind = "text:menu.start".to_owned();
    layout.root.children[0].bind = "text:hud.score".to_owned();
    std::fs::write(dir.join("text/menu.bui"), layout.to_text()).unwrap();
    let id = registry.execute(&mut session, "scene.object.create", &json!({"name": "Menu"})).unwrap()["id"].as_str().unwrap().to_owned();
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "interface"})).unwrap();
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": id, "component": "interface", "value": {"layout": "text/menu.bui", "visible": true, "order": 0}}),
        )
        .unwrap();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "game.state.set", &json!({"name": "score", "value": 12})).unwrap();
    let shown = |session: &mut Session, name: &str| {
        let state = registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == name).unwrap()["text"].clone()
    };
    assert_eq!(shown(&mut session, "Start"), "Start");
    assert_eq!(shown(&mut session, "Title"), "Score: 12", "placeholders are filled from the game's values");
    assert!(registry.execute(&mut session, "play.language.set", &json!({"language": "de"})).is_err(), "a language the project does not offer");
    registry.execute(&mut session, "play.language.set", &json!({"language": "pl"})).unwrap();
    assert_eq!(shown(&mut session, "Start"), "Rozpocznij", "the interface follows the language at once");
    assert_eq!(shown(&mut session, "Title"), "Score: 12", "a key without Polish text shows the default language's");
    let lookup = registry.execute(&mut session, "text.lookup", &json!({"key": "hud.score", "values": {"score": 3}})).unwrap();
    assert_eq!((lookup["text"].clone(), lookup["language"].clone()), (json!("Score: 3"), json!("pl")));
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(registry.execute(&mut session, "play.language.get", &Value::Null).unwrap()["language"], "pl", "the next play starts in the player's choice");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_players_language_is_kept_between_plays_when_the_project_offers_it() {
    let (registry, mut session, dir) = project("kept");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    crate::game_text::write_language(&session, "pl").unwrap();
    assert_eq!(crate::game_text::starting_language(&session).0, "pl", "the earlier choice");
    set_languages(&registry, &mut session, &["en", "de"], "de").unwrap();
    let (language, problem) = crate::game_text::starting_language(&session);
    assert!(problem.is_none());
    assert!(["en", "de"].contains(&language.as_str()), "a language the project no longer offers is not used: {language}");
    std::fs::write(dir.join(crate::game_text::LANGUAGE_FILE), "{\"format\": \"bayleaf.language\", \"version\": 1, \"language\": \"<x>\"}").unwrap();
    assert!(crate::game_text::starting_language(&session).1.is_some(), "a file that does not read is said");
    std::fs::remove_dir_all(&dir).ok();
}

/// The player's language file is checked for its size before it is read.
#[test]
fn a_language_file_too_large_is_not_read() {
    let (registry, mut session, dir) = project("language-size");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    crate::game_text::write_language(&session, "pl").unwrap();
    // Larger than a language file, and not text past where one ends: reading it would fail otherwise.
    let file = dir.join(crate::game_text::LANGUAGE_FILE);
    std::fs::write(&file, [b" ".repeat(4096), vec![0xFF; 64]].concat()).unwrap();
    let (language, problem) = crate::game_text::starting_language(&session);
    assert!(problem.as_deref().is_some_and(|p| p.contains("larger")), "{problem:?}");
    assert!(["en", "pl"].contains(&language.as_str()));
    std::fs::remove_dir_all(&dir).ok();
}

/// An exported game takes the project's text tables along, so it shows its texts, not their keys;
/// and they stay in the base pack, as play reads them all when it starts.
#[test]
fn an_exported_game_takes_its_text_tables_along() {
    let (registry, mut session, dir) = project("export");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": {"texts": {"menu.start": {"en": "Start", "pl": "Rozpocznij"}}}})).unwrap();
    let out = dir.with_extension("out");
    std::fs::remove_dir_all(&out).ok();
    std::fs::create_dir_all(&out).unwrap();
    let player = out.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    let result = registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).unwrap();
    assert!(!result["skipped"].as_array().unwrap().iter().any(|s| s == path.as_str()), "{result}");

    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let packed = crate::pack::unpack(&std::fs::read(out.join(&name).join(crate::pack::PACK_FILE)).unwrap()).unwrap();
    assert!(packed.iter().any(|(p, _)| *p == path), "the table is in the game's pack");
    let program = out.join(&name).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let found = crate::export::packaged_game(&program, None).unwrap();
    let mut game = Session::default();
    registry.execute(&mut game, "project.open", &json!({"path": found})).unwrap();
    let lookup = registry.execute(&mut game, "text.lookup", &json!({"key": "menu.start", "language": "pl"})).unwrap();
    assert_eq!((lookup["text"].clone(), lookup["found"].clone()), (json!("Rozpocznij"), json!(true)), "the game shows its text");

    registry.execute(&mut session, "pack.create", &json!({"name": "Menus"})).unwrap();
    registry.execute(&mut session, "pack.tag", &json!({"files": [path], "pack": "Menus"})).unwrap();
    let of = registry.execute(&mut session, "pack.of", &json!({"path": path})).unwrap();
    assert_eq!(of["in"], json!([crate::packs::BASE]), "a table tagged with a pack stays in the base: {of}");
    std::fs::remove_dir_all(&out).ok();
    std::fs::remove_dir_all(&dir).ok();
}

/// A link to a folder (`to`) at `link`: a symbolic link, else on Windows a junction, which needs no
/// rights. False when the system makes neither.
pub(crate) fn link_folder(to: &std::path::Path, link: &std::path::Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(to, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_dir(to, link).is_ok()
        || std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(to).output().is_ok_and(|o| o.status.success());
    #[cfg(not(any(unix, windows)))]
    false
}

/// The walk over the project's text tables does not follow links to folders, which may lead back
/// up and round: each table is read once.
#[test]
fn text_tables_are_found_once_whatever_links_the_project_holds() {
    let (registry, mut session, dir) = project("links");
    let path = new_table(&registry, &mut session, &dir);
    let link = dir.join("text").join("up");
    if !link_folder(&dir, &link) {
        eprintln!("skipped: this system makes no links to folders");
        std::fs::remove_dir_all(&dir).ok();
        return;
    }
    let check = registry.execute(&mut session, "text.check", &Value::Null).unwrap();
    assert_eq!((check["tables"].clone(), check["clashes"].clone(), check["complete"].clone()), (json!(1), json!([]), json!(true)), "{check}");
    let (_, problems) = crate::game_text::load_all(&session);
    assert!(problems.is_empty(), "{problems:?}");
    let renamed = registry.execute(&mut session, "text.language.rename", &json!({"language": "en", "to": "en-GB"})).unwrap();
    assert_eq!(renamed["tables"], json!([path]));
    // The link goes before the folder, so nothing is removed through it.
    std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link)).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

/// A rename onto a code a table still holds texts in (a language removed earlier) would lose
/// them: it is refused, and nothing changes.
#[test]
fn a_language_rename_that_would_lose_texts_is_refused() {
    let (registry, mut session, dir) = project("rename-onto");
    set_languages(&registry, &mut session, &["en", "fr", "de"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let table = json!({"texts": {"greet": {"en": "Hello", "fr": "Bonjour", "de": "Hallo"}}});
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": table})).unwrap();
    registry.execute(&mut session, "text.language.remove", &json!({"language": "de"})).unwrap();
    let refused = registry.execute(&mut session, "text.language.rename", &json!({"language": "fr", "to": "de"}));
    assert!(refused.as_ref().is_err_and(|e| e.to_string().contains("greet")), "the key is named: {refused:?}");
    let read = registry.execute(&mut session, "text.table.get", &json!({"path": path})).unwrap();
    assert_eq!(read["table"], table, "the table is as it was");
    assert_eq!(read["languages"], json!(["en", "fr"]), "and the project too");
    std::fs::remove_dir_all(&dir).ok();
}

/// A rename changes every table and the project, or nothing: a table that does not read stops it,
/// and when the project cannot be written the tables written are put back.
#[test]
fn a_language_rename_changes_every_table_and_the_project_or_nothing() {
    let (registry, mut session, dir) = project("rename-all");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    registry.execute(&mut session, "text.set", &json!({"path": path, "key": "menu.start", "language": "pl", "text": "Rozpocznij"})).unwrap();
    let before = std::fs::read_to_string(dir.join(&path)).unwrap();
    let languages = |session: &Session| crate::project_cmds::settings_of(session).text.languages;

    std::fs::write(dir.join("text/broken.btext"), "{ not a table").unwrap();
    let refused = registry.execute(&mut session, "text.language.rename", &json!({"language": "pl", "to": "pl-PL"}));
    assert!(refused.as_ref().is_err_and(|e| e.to_string().contains("text/broken.btext")), "the table is named: {refused:?}");
    assert_eq!(languages(&session), ["en", "pl"]);
    assert_eq!(std::fs::read_to_string(dir.join(&path)).unwrap(), before);
    std::fs::remove_file(dir.join("text/broken.btext")).unwrap();

    // The tables may be written, the project file not.
    let text = dir.join("text");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&text)).unwrap()));
    assert!(registry.execute(&mut session, "text.language.rename", &json!({"language": "pl", "to": "pl-PL"})).is_err());
    session.set_confinement(None);
    assert_eq!(languages(&session), ["en", "pl"]);
    assert_eq!(std::fs::read_to_string(dir.join(&path)).unwrap(), before, "the table written is put back");
    std::fs::remove_dir_all(&dir).ok();
}

/// The language menu: a column bound to `language:menu` holds a button for each language, named
/// in its own language, and pressing one plays in it; counted text takes the language's form.
#[test]
fn the_language_menu_lists_the_languages_and_a_press_plays_in_one() {
    let (registry, mut session, dir) = project("menu");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    crate::game_text::write_language(&session, "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let table = json!({"texts": {"menu.start": {"en": "Start", "pl": "Rozpocznij"}, "lives.one": {"en": "{count} life", "pl": "{count} życie"},
        "lives.other": {"en": "{count} lives"}, "lives.few": {"pl": "{count} życia"}, "lives.many": {"pl": "{count} żyć"}}});
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": table})).unwrap();
    let count = |session: &mut Session, language: &str, n: i64| {
        registry.execute(session, "text.lookup", &json!({"key": "lives", "language": language, "count": n})).unwrap()["text"].clone()
    };
    assert_eq!(
        (count(&mut session, "en", 3), count(&mut session, "pl", 3), count(&mut session, "pl", 5)),
        (json!("3 lives"), json!("3 życia"), json!("5 żyć"))
    );

    let mut layout = bayleaf_interface::Layout::starter();
    layout.root.children[1].bind = "text:menu.start".to_owned();
    let mut menu = bayleaf_interface::Element::new(bayleaf_interface::Kind::Column);
    menu.bind = bayleaf_interface::LANGUAGE_MENU.to_owned();
    layout.root.children.push(menu);
    std::fs::write(dir.join("text/menu.bui"), layout.to_text()).unwrap();
    let id = registry.execute(&mut session, "scene.object.create", &json!({"name": "Menu"})).unwrap()["id"].as_str().unwrap().to_owned();
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "interface"})).unwrap();
    let interface = json!({"layout": "text/menu.bui", "visible": true, "order": 0});
    registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "interface", "value": interface})).unwrap();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    let state = registry.execute(&mut session, "play.ui.state", &json!({"id": id})).unwrap();
    let buttons: Vec<(Value, Value)> = state["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"].as_str().is_some_and(|n| n.starts_with("language:")))
        .map(|e| (e["name"].clone(), e["text"].clone()))
        .collect();
    assert_eq!(buttons, [(json!("language:en"), json!("English")), (json!("language:pl"), json!("Polski"))], "each in its own language");
    registry.execute(&mut session, "play.ui.press", &json!({"id": id, "element": "language:pl"})).unwrap();
    assert_eq!(registry.execute(&mut session, "play.language.get", &Value::Null).unwrap()["language"], "pl");
    let state = registry.execute(&mut session, "play.ui.state", &json!({"id": id})).unwrap();
    let start = state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Start").unwrap()["text"].clone();
    assert_eq!(start, "Rozpocznij", "the interface follows at once");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(crate::game_text::starting_language(&session).0, "pl", "and the choice is kept for the next play");
    std::fs::remove_dir_all(&dir).ok();
}

/// An element bound to a counted text and a game value (`text:<key>#<value>`) shows the form the
/// language uses for the value's number, and follows when the value or the language changes.
#[test]
fn an_element_bound_to_a_counted_text_follows_its_value_and_the_language() {
    let (registry, mut session, dir) = project("counted-bind");
    set_languages(&registry, &mut session, &["en", "pl"], "en").unwrap();
    crate::game_text::write_language(&session, "en").unwrap();
    let path = new_table(&registry, &mut session, &dir);
    let table = json!({"texts": {"coins.one": {"en": "{count} coin of {total}", "pl": "{count} moneta z {total}"},
        "coins.other": {"en": "{count} coins of {total}"}, "coins.few": {"pl": "{count} monety z {total}"}, "coins.many": {"pl": "{count} monet z {total}"}}});
    registry.execute(&mut session, "text.table.set", &json!({"path": path, "table": table})).unwrap();
    let mut layout = bayleaf_interface::Layout::starter();
    layout.root.children[0].bind = "text:coins#coins".to_owned();
    std::fs::write(dir.join("text/hud.bui"), layout.to_text()).unwrap();
    let id = registry.execute(&mut session, "scene.object.create", &json!({"name": "Hud"})).unwrap()["id"].as_str().unwrap().to_owned();
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "interface"})).unwrap();
    let interface = json!({"layout": "text/hud.bui", "visible": true, "order": 0});
    registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "interface", "value": interface})).unwrap();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "game.state.set", &json!({"name": "total", "value": 9})).unwrap();
    let shown = |session: &mut Session| {
        let state = registry.execute(session, "play.ui.state", &json!({"id": id})).unwrap();
        state["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Title").unwrap()["text"].clone()
    };
    assert_eq!(shown(&mut session), "0 coins of 9", "a value not set yet counts as 0");
    registry.execute(&mut session, "game.state.set", &json!({"name": "coins", "value": 1})).unwrap();
    assert_eq!(shown(&mut session), "1 coin of 9", "the value picks the form");
    registry.execute(&mut session, "play.language.set", &json!({"language": "pl"})).unwrap();
    assert_eq!(shown(&mut session), "1 moneta z 9", "and the language");
    for (coins, text) in [(3, "3 monety z 9"), (5, "5 monet z 9")] {
        registry.execute(&mut session, "game.state.set", &json!({"name": "coins", "value": coins})).unwrap();
        assert_eq!(shown(&mut session), text);
    }
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

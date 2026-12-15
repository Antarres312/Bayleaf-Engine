use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project in a folder of its own, open in a fresh session, in English and Polish, with a
/// picture and a sound and their Polish stand-ins.
fn project(name: &str) -> (CommandRegistry, Session, std::path::PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-language-files-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty"})).unwrap();
    registry.execute(&mut session, "text.language.add", &json!({"language": "pl"})).unwrap();
    std::fs::create_dir_all(dir.join("art/pl")).unwrap();
    std::fs::write(dir.join("art/sign.png"), png(2, 1)).unwrap();
    std::fs::write(dir.join("art/pl/sign.png"), png(1, 1)).unwrap();
    std::fs::write(dir.join("art/hello.wav"), b"RIFF english").unwrap();
    std::fs::write(dir.join("art/pl/hello.wav"), b"RIFF polski").unwrap();
    (registry, session, dir)
}

/// A PNG of our own, `width` by `height`.
fn png(width: u32, height: u32) -> Vec<u8> {
    bayleaf_render::assets::encode_png(width, height, &vec![200; (width * height * 4) as usize]).unwrap()
}

fn set(registry: &CommandRegistry, session: &mut Session, file: &str, language: &str, stand_in: &str) -> Result<Value, crate::CommandError> {
    registry.execute(session, "text.file.set", &json!({"file": file, "language": language, "standIn": stand_in}))
}

fn listed(registry: &CommandRegistry, session: &mut Session) -> Value {
    registry.execute(session, "text.file.list", &Value::Null).unwrap()["files"].clone()
}

#[test]
fn files_get_stand_ins_per_language_of_their_own_kind_inside_the_project() {
    let (registry, mut session, dir) = project("edit");
    let there = set(&registry, &mut session, "art/sign.png", "pl", "art/pl/sign.png").unwrap();
    assert_eq!(there["there"], true);
    let absolute = dir.join("art").join("pl").join("hello.wav");
    set(&registry, &mut session, "art/hello.wav", "PL", &absolute.to_string_lossy()).unwrap();
    let files = listed(&registry, &mut session);
    assert_eq!(files[0]["file"], "art/hello.wav");
    assert_eq!(files[0]["standIns"], json!({"pl": "art/pl/hello.wav"}), "the project's spelling, and a path inside it named from its folder");
    assert!(files[0].get("reads").is_none(), "nothing is read in its place outside play");

    assert!(set(&registry, &mut session, "art/sign.png", "pl", "art/pl/hello.wav").is_err(), "a sound for a picture");
    assert!(set(&registry, &mut session, "art/sign.png", "pl", "art/sign.png").is_err(), "the file itself");
    assert!(set(&registry, &mut session, "art/sign.png", "de", "art/pl/sign.png").is_err(), "a language the project lacks");
    assert!(set(&registry, &mut session, "notes.txt", "pl", "art/pl/sign.png").is_err(), "neither a picture nor a sound");
    assert!(set(&registry, &mut session, "../outside.png", "pl", "art/pl/sign.png").is_err(), "above the project");
    assert!(set(&registry, &mut session, "art/sign.png", "pl", "../outside.png").is_err(), "a stand-in above the project");
    let missing = set(&registry, &mut session, "art/sign.png", "en", "art/en/sign.png").unwrap();
    assert_eq!(missing["there"], false, "one not there yet is taken, and said");
    assert!(registry.execute(&mut session, "text.file.add", &json!({"file": "art/sign.png"})).is_err(), "listed already");
    registry.execute(&mut session, "text.file.add", &json!({"file": "art/other.png"})).unwrap();
    let files = listed(&registry, &mut session);
    let sign = files.as_array().unwrap().iter().find(|f| f["file"] == "art/sign.png").unwrap();
    assert_eq!(sign["notThere"], json!(["en"]));

    set(&registry, &mut session, "art/sign.png", "en", "").unwrap();
    registry.execute(&mut session, "text.file.remove", &json!({"file": "art/hello.wav"})).unwrap();
    let kept = crate::project_cmds::settings_of(&session).text.files;
    assert_eq!(kept.keys().collect::<Vec<_>>(), ["art/other.png", "art/sign.png"]);
    assert_eq!(kept["art/sign.png"].len(), 1, "an empty stand-in takes that language's away");

    registry.execute(&mut session, "text.language.rename", &json!({"language": "pl", "to": "pl-PL"})).unwrap();
    let kept = crate::project_cmds::settings_of(&session).text.files;
    assert_eq!(kept["art/sign.png"].keys().collect::<Vec<_>>(), ["pl-PL"], "a renamed language takes its stand-ins along");
    std::fs::remove_dir_all(&dir).ok();
}

/// A project file from before files per language (version 22) opens with none, and the first
/// change writes the version that has them.
#[test]
fn a_project_from_before_files_per_language_opens_and_gains_them() {
    let (registry, mut session, dir) = project("old");
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    project["version"] = json!(22);
    std::fs::write(&file, project.to_string()).unwrap();
    registry.execute(&mut session, "project.open", &json!({"path": file})).unwrap();
    assert_eq!(listed(&registry, &mut session), json!([]));
    set(&registry, &mut session, "art/sign.png", "pl", "art/pl/sign.png").unwrap();
    let project: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(project["version"].as_u64().unwrap() > 22, "{}", project["version"]);
    assert_eq!(project["settings"]["text"]["files"]["art/sign.png"]["pl"], "art/pl/sign.png");
    std::fs::remove_dir_all(&dir).ok();
}

/// Under confinement, a file or a stand-in outside the readable folders is refused, and the table
/// is not written.
#[test]
fn files_outside_the_readable_folders_are_refused() {
    let (registry, mut session, dir) = project("confined");
    std::fs::write(dir.join("loose.png"), png(1, 1)).unwrap();
    set(&registry, &mut session, "art/sign.png", "pl", "loose.png").unwrap();
    crate::game_text::write_language(&session, "en").unwrap();
    // Only the art may be read, and only a folder beside the project written.
    let (art, elsewhere) = (dir.join("art"), dir.with_extension("elsewhere"));
    std::fs::create_dir_all(&elsewhere).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&art), std::slice::from_ref(&elsewhere)).unwrap()));
    let refused = set(&registry, &mut session, "art/hello.wav", "pl", "loose.wav").unwrap_err().to_string();
    assert!(refused.contains("loose.wav") && refused.contains("read"), "a stand-in outside the readable folder: {refused}");
    let refused = set(&registry, &mut session, "loose.png", "pl", "art/pl/sign.png").unwrap_err().to_string();
    assert!(refused.contains("loose.png") && refused.contains("read"), "a file outside the readable folder: {refused}");
    assert!(registry.execute(&mut session, "text.file.add", &json!({"file": "loose.png"})).is_err());

    // A game played under confinement does not read a stand-in outside its folders.
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.language.set", &json!({"language": "pl"})).unwrap();
    assert_eq!(bayleaf_core::files::read(dir.join("art/sign.png")).unwrap(), png(2, 1), "the file itself, not the stand-in it may not read");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    session.set_confinement(None);
    assert_eq!(listed(&registry, &mut session).as_array().unwrap().len(), 1, "nothing more was written");
    std::fs::remove_dir_all(&elsewhere).ok();
    std::fs::remove_dir_all(&dir).ok();
}

/// While the game plays, a file reads as its stand-in in the game's language, follows a change of
/// language at once, and reads as itself again once play stops.
#[test]
fn while_playing_files_read_as_their_stand_ins_in_the_games_language() {
    let (registry, mut session, dir) = project("play");
    set(&registry, &mut session, "art/sign.png", "pl", "art/pl/sign.png").unwrap();
    set(&registry, &mut session, "art/hello.wav", "en", "art/pl/hello.wav").unwrap();
    crate::game_text::write_language(&session, "en").unwrap();
    let read = |path: &str| bayleaf_core::files::read(dir.join(path)).unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(read("art/sign.png"), png(2, 1), "no English stand-in: the file itself");
    assert_eq!(read("art/hello.wav"), b"RIFF polski", "an English stand-in, in English");
    registry.execute(&mut session, "play.language.set", &json!({"language": "pl"})).unwrap();
    assert_eq!(read("art/sign.png"), png(1, 1), "the Polish stand-in, at once");
    assert_eq!(read("art/hello.wav"), b"RIFF polski", "no Polish one: the default language's");
    let files = listed(&registry, &mut session);
    let sign = files.as_array().unwrap().iter().find(|f| f["file"] == "art/sign.png").unwrap();
    assert_eq!(sign["reads"], "art/pl/sign.png");
    set(&registry, &mut session, "art/sign.png", "pl", "").unwrap();
    assert_eq!(read("art/sign.png"), png(2, 1), "a change while playing applies at once");
    set(&registry, &mut session, "art/sign.png", "pl", "art/pl/sign.png").unwrap();
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(read("art/sign.png"), png(2, 1), "stopped: the file itself");
    assert_eq!(read("art/hello.wav"), b"RIFF english");
    std::fs::remove_dir_all(&dir).ok();
}

/// The export check says which stand-ins the game would lack, and an exported game takes the
/// stand-ins along and reads them in their language.
#[test]
fn an_exported_game_takes_the_stand_ins_along_and_the_check_says_which_it_lacks() {
    let (registry, mut session, dir) = project("export");
    set(&registry, &mut session, "art/sign.png", "pl", "art/pl/sign.png").unwrap();
    set(&registry, &mut session, "art/hello.wav", "pl", "art/pl/gone.wav").unwrap();
    std::fs::create_dir_all(dir.join(".drafts")).unwrap();
    std::fs::write(dir.join(".drafts/sign.png"), png(3, 1)).unwrap();
    set(&registry, &mut session, "art/sign.png", "en", ".drafts/sign.png").unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({})).unwrap();
    let messages: Vec<String> = check["findings"].as_array().unwrap().iter().map(|f| f["message"].as_str().unwrap().to_owned()).collect();
    assert!(messages.iter().any(|m| m.contains("art/pl/gone.wav") && m.contains("not there")), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains(".drafts/sign.png") && m.contains("leaves behind")), "{messages:?}");
    assert!(!messages.iter().any(|m| m.contains("art/pl/sign.png")), "a stand-in that goes along is not named: {messages:?}");
    set(&registry, &mut session, "art/sign.png", "en", "").unwrap();

    let out = dir.with_extension("out");
    std::fs::remove_dir_all(&out).ok();
    std::fs::create_dir_all(&out).unwrap();
    let player = out.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let packed = crate::pack::unpack(&std::fs::read(out.join(&name).join(crate::pack::PACK_FILE)).unwrap()).unwrap();
    assert!(packed.iter().any(|(p, _)| p == "art/pl/sign.png"), "the stand-in is in the game's pack");

    let program = out.join(&name).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let found = crate::export::packaged_game(&program, None).unwrap();
    let mut game = Session::default();
    registry.execute(&mut game, "project.open", &json!({"path": found})).unwrap();
    let game_dir = game.project_dir().unwrap().to_path_buf();
    registry.execute(&mut game, "play.start", &Value::Null).unwrap();
    registry.execute(&mut game, "play.language.set", &json!({"language": "pl"})).unwrap();
    assert_eq!(bayleaf_core::files::read(game_dir.join("art/sign.png")).unwrap(), png(1, 1), "the game reads the Polish picture");
    registry.execute(&mut game, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&out).ok();
    std::fs::remove_dir_all(&dir).ok();
}

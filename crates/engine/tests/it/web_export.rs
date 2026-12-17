//! Web games with the example plugin: isolated, its WebAssembly goes in the game's pack and runs
//! from it; built in, a real build of the game's own web player (`BAYLEAF_WEB_BUILD=1`, many
//! minutes; `BAYLEAF_EDITORS_DIR` names where it is kept and `BAYLEAF_EDITOR_BUILD_JOBS` how many
//! jobs cargo runs).

use std::path::Path;

use bayleaf_engine::plugins::rebuild::{self, Tools};
use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{SPIN, built_wasm, object, one_at_a_time, run, spinner_folder};

/// A web player's files where the export takes them from (this test does not run it in a browser).
fn stand_in_player(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(bayleaf_engine::web_export::PLAYER_SCRIPT), "// loader").unwrap();
    std::fs::write(folder.join(bayleaf_engine::web_export::PLAYER_MODULE), b"\0asm\x01\0\0\0").unwrap();
}

#[test]
fn an_isolated_plugin_goes_in_a_web_games_pack_and_runs_from_it() {
    // Plugins' node compile steps are kept for the whole process, so plugin tests take turns.
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-web-isolated-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Spinners");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_wasm(&project) else { return };
    run(&registry, &mut session, "project.plugin.add", json!({"path": spinner_folder(), "on": true}));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Fast", "components": {SPIN: {"speed": 90}}}));
    run(&registry, &mut session, "scene.save", Value::Null);
    let player = base.join("web-player");
    stand_in_player(&player);

    // Isolated, it needs no build: the check says it goes in the pack.
    let report = run(&registry, &mut session, "project.export.check", json!({"platform": "web", "mode": "interpreted", "player": player}));
    assert_eq!(report["ready"], true, "{report}");
    assert_eq!(report["webPlayer"]["isolated"], json!(["example.spinner"]), "{report}");
    assert!(report.to_string().contains("runs isolated in the web game"), "{report}");
    let done = run(&registry, &mut session, "project.export", json!({"folder": base.join("out"), "platform": "web", "mode": "interpreted", "player": player}));
    assert_eq!(done["plugins"]["isolated"], json!(["example.spinner"]), "{done}");
    let site = base.join("out").join("Spinners");
    let notice = std::fs::read_to_string(site.join(bayleaf_engine::plugins::notice::NOTICE_FILE)).unwrap();
    assert!(notice.contains("Spinner (example.spinner)"), "the game says which plugins it holds and their licences: {notice}");
    let pack = std::fs::read(site.join(bayleaf_engine::web_export::PACK_FILE)).unwrap();
    let files = bayleaf_engine::pack::unpack(&pack).unwrap();
    for held in [".build/plugins/example.spinner.wasm", ".build/plugins/example.spinner/plugin.json"] {
        assert!(files.iter().any(|(p, _)| p == held), "{held} is in the pack");
    }

    // The game, read from its pack in memory as the web player reads it: the plugin runs isolated
    // from there and turns its object.
    let root = base.join("mounted");
    bayleaf_engine::pack::mount(&root, &pack).unwrap();
    assert!(!root.exists(), "nothing of the game is on the disk");
    let mut game = Session::default();
    run(&registry, &mut game, "project.open", json!({"path": root}));
    let listed = run(&registry, &mut game, "project.plugins", json!({}));
    assert_eq!((listed["plugins"][0]["running"].clone(), listed["plugins"][0]["mode"].clone()), (json!(true), json!("isolated")), "{listed}");
    run(&registry, &mut game, "play.start", Value::Null);
    run(&registry, &mut game, "play.step", json!({"seconds": 0.05, "steps": 10}));
    let spin = game.scene().component(object(&game, "Fast"), SPIN).unwrap();
    assert!(spin["turned"].as_f64().is_some_and(|t| t > 20.0), "its system ran each step: {spin}");
    assert!(!game.console().iter().any(|l| l.level == bayleaf_engine::Level::Error), "{:?}", game.console());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_web_game_builds_its_own_player_with_the_example_plugin_built_in() {
    if std::env::var("BAYLEAF_WEB_BUILD").ok().as_deref() != Some("1") {
        eprintln!("skipped: set BAYLEAF_WEB_BUILD=1 for a real build of a web player with the example plugin (many minutes)");
        return;
    }
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-web-build-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Spinners");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let jobs = std::env::var("BAYLEAF_EDITOR_BUILD_JOBS").ok().and_then(|j| j.parse().ok());
    rebuild::set_tools(&mut session, Tools { jobs, ..Tools::default() });
    run(&registry, &mut session, "project.plugin.add", json!({"path": spinner_folder(), "on": true, "mode": "builtin", "trust": true}));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Fast", "components": {SPIN: {"speed": 90}}}));
    run(&registry, &mut session, "scene.save", Value::Null);

    let before = run(&registry, &mut session, "project.export.check", json!({"platform": "web", "mode": "interpreted"}));
    assert_eq!(before["ready"], true, "{before}");
    let started = std::time::Instant::now();
    let done = run(&registry, &mut session, "project.export", json!({"folder": base.join("out"), "platform": "web", "mode": "interpreted", "build": true}));
    eprintln!("the web player with the example plugin was built in {:.0} s: {}", started.elapsed().as_secs_f64(), done["plugins"]);
    let player = std::path::PathBuf::from(done["plugins"]["player"]["folder"].as_str().unwrap());
    let site = base.join("out").join("Spinners");
    let module = std::fs::read(site.join(bayleaf_engine::web_export::PLAYER_MODULE)).unwrap();
    assert!(module.starts_with(b"\0asm") && module.len() > 1 << 20, "a whole web player: {} bytes", module.len());
    let script = std::fs::read_to_string(site.join(bayleaf_engine::web_export::PLAYER_SCRIPT)).unwrap();
    assert!(!script.contains("'bayleaf_plugin'") && !script.contains("\"bayleaf_plugin\""), "the plugin is built in, not a sandbox's guest");
    assert!(site.join(bayleaf_engine::plugins::notice::NOTICE_FILE).is_file());
    eprintln!("the game is in {} (its web player kept in {})", site.display(), player.display());

    // Kept: exported again, nothing is built.
    let again = run(&registry, &mut session, "project.export", json!({"folder": base.join("again"), "platform": "web", "mode": "interpreted"}));
    assert_eq!(again["plugins"]["player"]["kept"], true, "{again}");
}

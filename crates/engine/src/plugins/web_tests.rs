//! Web games with built-in plugins: the export says a web player of the game's own is needed and
//! why, builds it only when asked, keeps it, and names a plugin that does not build; with a
//! stand-in for cargo. The isolated way, and a real build (`BAYLEAF_WEB_BUILD=1`), are in `tests/it`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use crate::plugins::rebuild::{Cargo, Tools, set_tools};
use crate::{CommandRegistry, Session};

/// Cargo's stand-in for web players: says a few lines, then writes a player (or fails, naming the
/// plugin's crate), counting its builds.
#[derive(Default)]
struct WebCargo {
    builds: AtomicUsize,
    fails: AtomicBool,
}

impl Cargo for WebCargo {
    fn found(&self) -> Result<(), String> {
        Ok(())
    }

    fn build(&self, _folder: &Path, _jobs: usize, _said: &mut dyn FnMut(&str), _stop: &AtomicBool) -> Result<(), String> {
        Err("no editor builds here".to_owned())
    }

    fn build_web(&self, folder: &Path, out: &Path, _jobs: usize, said: &mut dyn FnMut(&str), _stop: &AtomicBool) -> Result<(), String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        assert!(folder.join("player").join("src").join("lib.rs").is_file(), "the workspace is written before cargo runs");
        said("   Compiling spinner v0.1.0");
        said("    Building [=====>      ] 3/10: spinner");
        if self.fails.load(Ordering::SeqCst) {
            said("error[E0425]: cannot find value `speed` in this scope");
            said("error: could not compile `spinner` (lib) due to 1 previous error");
            return Err("the web player did not build".to_owned());
        }
        std::fs::create_dir_all(out).unwrap();
        std::fs::write(out.join(crate::web_export::PLAYER_SCRIPT), "// loader").unwrap();
        std::fs::write(out.join(crate::web_export::PLAYER_MODULE), b"\0asm\x01\0\0\0").unwrap();
        Ok(())
    }
}

/// A project whose example plugin (its manifest, and a crate beside it) runs built in, trusted;
/// its web players are kept in the base folder. Returns the base folder too.
fn project(name: &str, cargo: Arc<WebCargo>) -> (CommandRegistry, Session, PathBuf, PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-web-plugins-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("Spin Game");
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    set_tools(&mut session, Tools { cargo, editors: Some(base.join("editors")), jobs: Some(1), engine: None });
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    std::fs::copy(example, folder.join("plugin.json")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    std::fs::write(folder.join("src").join("lib.rs"), "// The spinner.\n").unwrap();
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    written["plugins"] = json!([{"id": "example.spinner", "path": "plugins/spinner", "on": true, "mode": "builtin", "trusted": true}]);
    std::fs::write(&file, serde_json::to_string_pretty(&written).unwrap()).unwrap();
    crate::plugins::load(&mut session);
    (registry, session, dir, base)
}

fn check(registry: &CommandRegistry, session: &mut Session) -> Value {
    registry.execute(session, "project.export.check", &json!({"platform": "web", "mode": "interpreted"})).unwrap()
}

fn errors(report: &Value) -> Vec<String> {
    report["findings"].as_array().unwrap().iter().filter(|f| f["severity"] == "error").map(|f| f["message"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_web_game_with_built_in_plugins_builds_its_own_player_only_when_asked_and_keeps_it() {
    let cargo = Arc::new(WebCargo::default());
    let (registry, mut session, dir, base) = project("own-player", Arc::clone(&cargo));

    // The check says a web player with the plugin is needed and why; no prebuilt one is asked for.
    let before = check(&registry, &mut session);
    assert_eq!(errors(&before), Vec::<String>::new(), "{before}");
    let need = &before["webPlayer"];
    assert_eq!((need["needed"].clone(), need["built"].clone(), need["builtin"].clone()), (json!(true), json!(false), json!(["example.spinner"])), "{need}");
    assert!(need["reasons"][0].as_str().is_some_and(|r| r.contains("Spinner")), "{need}");

    // Never built unasked: the export is refused, saying how to ask, and writes nothing.
    let out = base.join("out");
    let refused = registry.execute(&mut session, "project.export", &json!({"folder": out, "platform": "web", "mode": "interpreted"}));
    assert!(refused.is_err_and(|e| e.to_string().contains("build: true")));
    assert!(!out.exists() && cargo.builds.load(Ordering::SeqCst) == 0);

    // Asked, it builds the game's web player, telling how far cargo is, then writes the game.
    let job = crate::export::prepare(&session, &json!({"folder": out, "platform": "web", "mode": "interpreted", "build": true})).unwrap();
    let mut building = Vec::new();
    let finished = crate::export::run(
        &job,
        &mut |now| {
            if now.step == crate::export::Step::Building {
                building.push((now.done, now.total, now.doing.clone()));
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(building.iter().any(|(done, total, doing)| *done == 3 && *total == 10 && doing == "spinner"), "{building:?}");
    let done = finished.result;
    assert_eq!(done["plugins"]["builtin"], json!(["example.spinner"]), "{done}");
    assert_eq!((done["plugins"]["player"]["built"].clone(), done["plugins"]["player"]["kept"].clone()), (json!(true), json!(false)), "{done}");
    let site = out.join("Spin Game");
    assert_eq!(std::fs::read(site.join(crate::web_export::PLAYER_MODULE)).unwrap(), b"\0asm\x01\0\0\0", "the game takes its own player");
    let notice = std::fs::read_to_string(site.join(crate::plugins::notice::NOTICE_FILE)).unwrap();
    assert!(notice.contains("Spinner (example.spinner) 0.1.0") && notice.contains("MIT"), "{notice}");

    // The player's crate registers the plugin before the web player starts, built in also for WebAssembly.
    let folder = PathBuf::from(need["folder"].as_str().unwrap());
    let lib = std::fs::read_to_string(folder.join("player").join("src").join("lib.rs")).unwrap();
    let start = lib.find("bayleaf_player::web::start()").unwrap();
    assert!(lib.find("plugin_0::bayleaf_plugin()").is_some_and(|at| at < start) && lib.contains("wasm_bindgen(start)"), "{lib}");
    let manifest = std::fs::read_to_string(folder.join("player").join("Cargo.toml")).unwrap();
    for part in ["crate-type = [\"cdylib\"]", "\"wrapped\"", "features = [\"builtin\"]", "wasm-bindgen = \"=", "package = \"spinner\""] {
        assert!(manifest.contains(part), "{part}: {manifest}");
    }
    assert!(folder.join("Cargo.lock").is_file(), "built with the engine's versions");

    // The game's project file runs it built in, and names no folder of this computer.
    let pack = crate::pack::unpack(&std::fs::read(site.join(crate::web_export::PACK_FILE)).unwrap()).unwrap();
    let (_, project_file) = pack.iter().find(|(p, _)| p.ends_with(".bproject")).unwrap();
    let game: Value = serde_json::from_slice(project_file).unwrap();
    assert_eq!((game["plugins"][0]["mode"].clone(), game["plugins"][0]["path"].clone()), (json!("builtin"), json!(".build/plugins/example.spinner")), "{game}");

    // Kept: the next export uses it with no build, until the plugin's source changes.
    assert_eq!(check(&registry, &mut session)["webPlayer"]["built"], true);
    let again = registry.execute(&mut session, "project.export", &json!({"folder": base.join("again"), "platform": "web", "mode": "interpreted"})).unwrap();
    assert_eq!(again["plugins"]["player"]["kept"], true, "{again}");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 1);
    std::fs::write(dir.join("plugins").join("spinner").join("src").join("lib.rs"), "// The spinner, changed.\n").unwrap();
    let changed = check(&registry, &mut session);
    assert!(changed["webPlayer"]["reasons"].to_string().contains("source changed"), "{changed}");

    // A plugin that does not build is named, with cargo's lines.
    cargo.fails.store(true, Ordering::SeqCst);
    let failed =
        registry.execute(&mut session, "project.export", &json!({"folder": base.join("failed"), "platform": "web", "mode": "interpreted", "build": true}));
    let said = failed.unwrap_err().to_string();
    assert!(said.contains("the plugin example.spinner failed") && said.contains("cannot find value"), "{said}");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_web_game_refuses_plugins_it_cannot_give_what_they_ask() {
    let (registry, mut session, dir, base) = project("refused", Arc::new(WebCargo::default()));
    // A plugin granted the network reaches it only from its commands in the editor: the game takes
    // it, saying that its systems do not reach the network there.
    let manifest = dir.join("plugins").join("spinner").join("plugin.json");
    let mut asked: Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    asked["reach"]["network"] = json!(true);
    std::fs::write(&manifest, asked.to_string()).unwrap();
    let file = crate::project_cmds::project_file_in(&dir).unwrap();
    let mut written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    written["plugins"][0]["granted"] = json!({"network": true, "hosts": ["api.example.com"]});
    std::fs::write(&file, serde_json::to_string_pretty(&written).unwrap()).unwrap();
    crate::plugins::load(&mut session);
    let report = check(&registry, &mut session);
    assert!(!errors(&report).iter().any(|e| e.contains("network")), "{report}");
    let said = report["findings"].as_array().unwrap().iter().filter_map(|f| f["message"].as_str()).any(|m| m.contains("network") && m.contains("systems"));
    assert!(said, "{report}");
    // An isolated plugin not built yet is refused with the reason, not shipped without its code.
    written["plugins"][0]["mode"] = json!("isolated");
    std::fs::write(&file, serde_json::to_string_pretty(&written).unwrap()).unwrap();
    asked["reach"]["network"] = json!(false);
    std::fs::write(&manifest, asked.to_string()).unwrap();
    crate::plugins::load(&mut session);
    let report = check(&registry, &mut session);
    assert!(errors(&report).iter().any(|e| e.contains("Spinner") && e.contains("not built yet")), "{report}");
    std::fs::remove_dir_all(&base).ok();
}

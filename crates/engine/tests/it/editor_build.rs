//! A real build of the editor with the example plugin compiled in (`project.plugins.rebuild`). It
//! takes many minutes the first time, so it runs only when `BAYLEAF_EDITOR_BUILD=1` asks for it;
//! `BAYLEAF_EDITORS_DIR` names where the editor is kept (else `~/.bayleaf/editors`) and
//! `BAYLEAF_EDITOR_BUILD_JOBS` how many jobs cargo runs (else half the processors).

use bayleaf_engine::plugins::rebuild::{self, Tools};
use bayleaf_engine::{CommandRegistry, Session};
use serde_json::json;

use super::{run, spinner_folder};

#[test]
fn the_editor_builds_itself_with_the_example_plugin_and_keeps_the_build() {
    if std::env::var("BAYLEAF_EDITOR_BUILD").ok().as_deref() != Some("1") {
        eprintln!("skipped: set BAYLEAF_EDITOR_BUILD=1 for a real build of the editor with the example plugin (many minutes)");
        return;
    }
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-editor-build-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Spinners");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let jobs = std::env::var("BAYLEAF_EDITOR_BUILD_JOBS").ok().and_then(|j| j.parse().ok());
    rebuild::set_tools(&mut session, Tools { jobs, ..Tools::default() });
    run(&registry, &mut session, "project.plugin.add", json!({"path": spinner_folder(), "on": true, "mode": "builtin", "trust": true}));
    let before = run(&registry, &mut session, "project.plugins.editorStatus", json!({}));
    assert_eq!(before["needed"], true, "{before}");

    let started = std::time::Instant::now();
    let done = run(&registry, &mut session, "project.plugins.rebuild", json!({"wait": true}));
    eprintln!("the editor with the example plugin was built in {:.0} s ({})", started.elapsed().as_secs_f64(), done["build"]["kept"]);
    assert_eq!(done["build"]["state"], "built", "{done}");
    assert_eq!(done["restartNeeded"], true, "a restart is needed for the plugin to run: {done}");
    let program = std::path::PathBuf::from(done["program"].as_str().unwrap());
    assert!(program.is_file(), "{}", program.display());

    // The built editor starts (it notes its plugins and registers them) and says its version.
    let said = std::process::Command::new(&program).arg("--version").output().unwrap();
    assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    assert!(String::from_utf8_lossy(&said.stdout).contains("bayleaf"), "{}", String::from_utf8_lossy(&said.stdout));
    assert!(!bayleaf_engine::plugins::builtin::marker_of(&program).exists(), "a start that ends well leaves no mark of a broken one");

    // Kept: asked again, nothing is built.
    let again = run(&registry, &mut session, "project.plugins.rebuild", json!({"wait": true}));
    assert_eq!(again["build"]["kept"], true, "{again}");
    std::fs::remove_dir_all(&base).ok();
}

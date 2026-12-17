//! The editor rebuilding itself with a project's built-in plugins: the question it asks first, the
//! progress with Cancel, the restart, and a failure that names the plugin; and the question a web
//! export asks before it builds the game's web player with them. Cargo is a stand-in.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bayleaf_engine::plugins::rebuild::{self, Cargo, Tools};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::harness;
use crate::Editor;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    Built,
    Fails,
    Waits,
}

/// Cargo's stand-in: says `lines`, then ends as `ends`, counting its builds.
struct FakeCargo {
    lines: Vec<&'static str>,
    ends: Ends,
    builds: AtomicUsize,
}

impl Cargo for FakeCargo {
    fn found(&self) -> Result<(), String> {
        Ok(())
    }

    fn build(&self, folder: &Path, _jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        for line in &self.lines {
            said(line);
        }
        match self.ends {
            Ends::Built => {
                let program = rebuild::program_in(folder);
                std::fs::create_dir_all(program.parent().unwrap()).unwrap();
                std::fs::write(&program, b"editor").unwrap();
                Ok(())
            }
            Ends::Fails => Err("the editor did not build".to_owned()),
            Ends::Waits => {
                let since = std::time::Instant::now();
                while !stop.load(Ordering::Relaxed) && since.elapsed().as_secs() < 30 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err("cancelled".to_owned())
            }
        }
    }

    fn build_web(&self, _folder: &Path, out: &Path, _jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        for line in &self.lines {
            said(line);
        }
        match self.ends {
            Ends::Built => {
                std::fs::create_dir_all(out).unwrap();
                std::fs::write(out.join(bayleaf_engine::web_export::PLAYER_SCRIPT), "// loader").unwrap();
                std::fs::write(out.join(bayleaf_engine::web_export::PLAYER_MODULE), b"\0asm\x01\0\0\0").unwrap();
                Ok(())
            }
            Ends::Fails => Err("the web player did not build".to_owned()),
            Ends::Waits => {
                let since = std::time::Instant::now();
                while !stop.load(Ordering::Relaxed) && since.elapsed().as_secs() < 30 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err("cancelled".to_owned())
            }
        }
    }
}

/// An editor with a project whose example plugin runs built in (chosen and trusted), and cargo's
/// stand-in. Returns the project's base folder, to remove afterwards.
fn editor_with_plugin(name: &str, cargo: Arc<FakeCargo>) -> (Harness<'static, Editor>, PathBuf) {
    let mut harness = harness();
    let base = std::env::temp_dir().join(format!("bayleaf-ui-rebuild-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("Game");
    let editor = harness.state_mut();
    editor.dispatch("project.new", &json!({ "path": dir, "start": "empty" }), None).unwrap();
    rebuild::set_tools(&mut editor.session, Tools { cargo, editors: Some(base.join("editors")), jobs: Some(1), engine: None });
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    std::fs::copy(example, folder.join("plugin.json")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    std::fs::write(folder.join("src").join("lib.rs"), "// The spinner.\n").unwrap();
    let added = editor.dispatch("project.plugin.add", &json!({"path": "plugins/spinner", "on": true, "mode": "builtin", "trust": true}), None);
    assert!(added.is_some(), "{}", editor.status);
    harness.run_steps(2);
    (harness, base)
}

/// Runs frames until `done` holds, at most a while.
fn run_until(harness: &mut Harness<'static, Editor>, done: impl Fn(&Harness<'static, Editor>) -> bool) {
    let since = std::time::Instant::now();
    while !done(harness) && since.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        harness.run_steps(1);
    }
    // A window that just opened takes its place in the next frame.
    harness.run_steps(2);
}

#[test]
fn the_editor_asks_before_it_rebuilds_and_shows_the_progress_with_cancel() {
    let cargo = Arc::new(FakeCargo { lines: vec!["    Building [=====>    ] 3/10: spinner"], ends: Ends::Waits, builds: AtomicUsize::new(0) });
    let (mut harness, base) = editor_with_plugin("ask", Arc::clone(&cargo));
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_some(), "it asks when the project needs another build");
    assert!(harness.query_by_label("Spinner runs built in, and this editor does not have it built in.").is_some(), "and says why");
    assert!(harness.query_by_label_contains("Until then, Spinner does not run").is_some(), "and what runs meanwhile");
    assert!(harness.get_by_label("Rebuild Now").is_focused(), "the keyboard is in the question");
    harness.check_accessibility();
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0, "nothing is built before the person says yes");

    harness.get_by_label("Rebuild Now").click();
    harness.run_steps(2);
    run_until(&mut harness, |h| h.query_by_label_contains("3 of 10 parts").is_some());
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_none(), "the question closed");
    assert!(harness.query_by_label("Rebuilding the editor").is_some(), "the progress shows while the editor stays in use");
    assert!(harness.query_by_label_contains("Building the editor: 3 of 10 parts").is_some(), "how far it is, from cargo's output");
    harness.check_accessibility();

    harness.get_by_label("Hide").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Rebuilding the editor").is_none(), "hidden, the status bar shows it");
    assert!(harness.query_by_label_contains("Building the editor: 3 of 10 parts").is_some());
    harness.get_by_label("Show Rebuild").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Rebuilding the editor").is_some(), "shown again from the status bar");

    harness.state_mut().dispatch("project.plugins.rebuildCancel", &json!({}), None).unwrap();
    harness.run_steps(2);
    assert_eq!(harness.state().status, "The editor's rebuild was cancelled");
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_none(), "a cancel is not asked about again at once");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn later_keeps_the_editor_as_it_is_and_the_plugins_section_asks_again() {
    let cargo = Arc::new(FakeCargo { lines: Vec::new(), ends: Ends::Built, builds: AtomicUsize::new(0) });
    let (mut harness, base) = editor_with_plugin("later", Arc::clone(&cargo));
    harness.get_by_label("Later").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_none());
    harness.state_mut().show_panel(crate::Panel::ProjectSettings);
    harness.run_steps(2);
    harness.get_by_label("Modules").click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("The editor needs a rebuild to run this project's built-in plugins.").is_some(), "the section says it");
    assert!(harness.query_by_label_contains("Not running: it is not built into this editor").is_some(), "the plugin says it does not run meanwhile");
    harness.get_by_label("Rebuild Now…").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_some(), "asked again");
    harness.check_accessibility();
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_built_editor_asks_to_restart_and_unsaved_changes_are_asked_about_first() {
    let cargo = Arc::new(FakeCargo { lines: Vec::new(), ends: Ends::Built, builds: AtomicUsize::new(0) });
    let (mut harness, base) = editor_with_plugin("restart", Arc::clone(&cargo));
    harness.state_mut().allow_restart();
    harness.get_by_label("Rebuild Now").click();
    harness.run_steps(2);
    run_until(&mut harness, |h| h.query_by_label("Restart in the editor this project needs?").is_some());
    assert!(harness.query_by_label("Restart in the editor this project needs?").is_some(), "built, it asks to restart");
    assert!(harness.get_by_label("Restart Now").is_focused());
    harness.check_accessibility();
    // Unsaved changes: asked about before the editor ends.
    harness.state_mut().dispatch("scene.object.create", &json!({"name": "Unsaved"}), None).unwrap();
    harness.get_by_label("Restart Now").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Save changes before restarting?").is_some(), "unsaved changes are not dropped unasked");
    assert!(harness.state().restart_pending().is_none(), "nothing starts before the answer");
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    assert!(harness.state().restarting.is_none(), "cancelled, the editor stays");
    assert_eq!(harness.state().status, "Restart cancelled");
    harness.get_by_label("Later").click();
    harness.run_steps(2);
    // Without changes it ends at once, for the build it names.
    harness.state_mut().dispatch("scene.save", &json!({}), None);
    harness.state_mut().dispatch("project.plugins.restart", &json!({}), None).unwrap();
    harness.run_steps(2);
    let pending = harness.state().restart_pending().cloned();
    assert!(pending.as_ref().is_some_and(|r| r.program.is_file() && !r.safe), "{pending:?}");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_failed_rebuild_names_the_plugin_and_offers_to_run_it_isolated() {
    let lines = vec![
        "error[E0425]: cannot find value `speed` in this scope",
        " --> src/lib.rs:3:5",
        "error: could not compile `spinner` (lib) due to 1 previous error",
    ];
    let cargo = Arc::new(FakeCargo { lines, ends: Ends::Fails, builds: AtomicUsize::new(0) });
    let (mut harness, base) = editor_with_plugin("fails", cargo);
    harness.get_by_label("Rebuild Now").click();
    harness.run_steps(2);
    run_until(&mut harness, |h| h.query_by_label("The editor did not build").is_some());
    assert!(harness.query_by_label_contains("The plugin Spinner did not compile: cannot find value").is_some(), "which plugin, and why");
    assert!(harness.get_by_label("Run Spinner Isolated").is_focused());
    harness.get_by_label("Show Details").click();
    // The dialog grows by the log, and takes its new place in the frame after.
    harness.run_steps(3);
    assert!(harness.query_by_label("The build's last lines").is_some(), "cargo's last lines on request");
    assert!(harness.query_by_label("Hide Details").is_some());
    harness.check_accessibility();
    harness.get_by_label("Run Spinner Isolated").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("The editor did not build").is_none());
    let listed = harness.state_mut().dispatch("project.plugins", &json!({}), None).unwrap();
    assert_eq!(listed["plugins"][0]["mode"], "isolated", "{listed}");
    assert!(harness.query_by_label("Rebuild the editor with this project's plugins?").is_none(), "isolated, nothing needs a rebuild");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_web_export_asks_before_it_builds_the_games_web_player_with_its_plugins() {
    let cargo = Arc::new(FakeCargo { lines: vec!["    Building [=====>    ] 3/10: spinner"], ends: Ends::Waits, builds: AtomicUsize::new(0) });
    let (mut harness, base) = editor_with_plugin("web", Arc::clone(&cargo));
    harness.get_by_label("Later").click();
    harness.run_steps(2);
    harness.get_by_label("File").click();
    harness.run();
    harness.query_all_by_label_contains("Export Game…").next().expect("File > Export Game").click();
    harness.run_steps(3);
    harness.get_by_role_and_label(egui::accesskit::Role::RadioButton, "Web").click();
    harness.run_steps(3);
    harness.get_by_label("Folder").click();
    harness.run_steps(2);
    harness.get_by_label("Folder").type_text(&base.join("out").display().to_string());
    harness.run_steps(3);

    // Export asks first, saying why; nothing builds before the person says yes.
    let title = "Build the game's web player with its plugins?";
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Export").click();
    harness.run_steps(3);
    assert!(harness.query_by_label(title).is_some(), "Export asks before a long build");
    assert!(harness.query_by_label_contains("No web player is built with Spinner yet").is_some(), "and says why");
    assert!(harness.get_by_label("Build Now").is_focused(), "the keyboard is in the question");
    harness.check_accessibility();
    harness.get_by_label("Later").click();
    harness.run_steps(2);
    assert!(harness.query_by_label(title).is_none() && harness.state().exports.running.is_none(), "Later exports nothing");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0);

    // Build Now builds it, showing how far, and Cancel stops it.
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Export").click();
    harness.run_steps(3);
    harness.get_by_label("Build Now").click();
    harness.run_steps(2);
    run_until(&mut harness, |h| h.query_by_label_contains("3 of 10 parts").is_some());
    assert!(harness.query_by_label_contains("Building the game's player: 3 of 10 parts").is_some(), "how far it is, from cargo's output");
    assert!(harness.query_by_label_contains("web player builds with its plugins").is_some(), "what it builds");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 1);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Cancel").click();
    run_until(&mut harness, |h| h.state().exports.running.is_none());
    assert!(!base.join("out").join("Game").exists(), "a stopped export writes nothing");
    std::fs::remove_dir_all(&base).ok();
}

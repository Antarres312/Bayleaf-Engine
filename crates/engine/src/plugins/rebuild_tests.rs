//! When the editor needs a rebuild for a project's built-in plugins, and how the rebuild goes,
//! with a stand-in for cargo. A real build is in `tests/it` (`BAYLEAF_EDITOR_BUILD=1`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::{BuildState, Cargo, Tools, Wanted, Why, reasons};
use crate::plugins::build::Source;
use crate::plugins::builtin::Stamp;
use crate::{CommandRegistry, Session};

/// How the stand-in's build ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    Built,
    Fails,
    /// Runs until it is asked to stop.
    Waits,
}

/// Cargo's stand-in: says `lines`, then ends as `ends`, counting its builds.
struct FakeCargo {
    found: Result<(), String>,
    lines: Vec<&'static str>,
    ends: Ends,
    builds: AtomicUsize,
}

impl FakeCargo {
    fn new(lines: Vec<&'static str>, ends: Ends) -> Arc<Self> {
        Arc::new(Self { found: Ok(()), lines, ends, builds: AtomicUsize::new(0) })
    }
}

impl Cargo for FakeCargo {
    fn found(&self) -> Result<(), String> {
        self.found.clone()
    }

    fn build(&self, folder: &Path, _jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        assert!(folder.join("editor").join("src").join("main.rs").is_file(), "the workspace is written before cargo runs");
        for line in &self.lines {
            said(line);
        }
        match self.ends {
            Ends::Built => {
                let program = super::program_in(folder);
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
                Err("the build was cancelled".to_owned())
            }
        }
    }

    fn build_web(&self, _folder: &Path, _out: &Path, _jobs: usize, _said: &mut dyn FnMut(&str), _stop: &AtomicBool) -> Result<(), String> {
        Err("the editor's rebuild does not build web players".to_owned())
    }
}

/// A project with the example plugin's manifest and a crate beside it, turned on to run built
/// in and trusted, rebuilt with `cargo`; its editors are kept in the project's base folder.
fn project(name: &str, cargo: Arc<FakeCargo>) -> (CommandRegistry, Session, PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-rebuild-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("Game");
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty"})).unwrap();
    super::set_tools(&mut session, Tools { cargo, editors: Some(base.join("editors")), jobs: Some(1), engine: None });
    let folder = dir.join("plugins").join("spinner");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner/plugin.json");
    std::fs::copy(example, folder.join("plugin.json")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    std::fs::write(folder.join("src").join("lib.rs"), "// The spinner.\n").unwrap();
    registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner"})).unwrap();
    // Built in as the person chose it; the licence check reads the crate (no dependencies).
    write_entry(&dir, json!({"id": "example.spinner", "path": "plugins/spinner", "on": true, "mode": "builtin", "trusted": true}));
    crate::plugins::load(&mut session);
    (registry, session, dir)
}

/// Writes the project's plugin entry as the person's choices left it.
fn write_entry(dir: &Path, entry: Value) {
    let file = crate::project_cmds::project_file_in(dir).unwrap();
    let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    project["plugins"] = json!([entry]);
    std::fs::write(&file, serde_json::to_string_pretty(&project).unwrap()).unwrap();
}

fn status(registry: &CommandRegistry, session: &mut Session) -> Value {
    registry.execute(session, "project.plugins.editorStatus", &json!({})).unwrap()
}

/// Waits (at most a while) for the rebuild to end.
fn ended(session: &mut Session) -> BuildState {
    let since = std::time::Instant::now();
    while super::building(session) && since.elapsed().as_secs() < 30 {
        super::poll(session);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    super::state(session)
}

fn cleanup(dir: &Path) {
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

fn wanted(id: &str, version: &str, fingerprint: &str) -> Wanted {
    Wanted {
        source: Source { id: id.to_owned(), folder: PathBuf::from(format!("/plugins/{id}")), version: version.to_owned() },
        name: id.to_owned(),
        fingerprint: fingerprint.to_owned(),
    }
}

fn stamp(id: &str, version: &str, fingerprint: &str) -> Stamp {
    Stamp { id: id.to_owned(), version: version.to_owned(), fingerprint: fingerprint.to_owned() }
}

#[test]
fn an_editor_needs_a_rebuild_exactly_when_its_built_in_plugins_differ_from_the_projects() {
    let whys = |w: &[Wanted], h: &[Stamp], safe: bool| reasons(w, h, safe).iter().map(|r| (r.plugin.clone(), r.why)).collect::<Vec<_>>();
    let spinner = wanted("a.spinner", "1.0.0", "f1");
    assert!(whys(std::slice::from_ref(&spinner), &[stamp("a.spinner", "1.0.0", "f1")], false).is_empty(), "the same plugins: no rebuild");
    assert!(whys(&[], &[], false).is_empty(), "no plugins in the editor without plugins");
    assert_eq!(whys(std::slice::from_ref(&spinner), &[], false), [("a.spinner".to_owned(), Why::NotBuiltIn)], "turned on, or opened in the plain editor");
    assert_eq!(whys(&[], &[stamp("a.spinner", "1.0.0", "f1")], false), [("a.spinner".to_owned(), Why::NotUsed)], "turned off or made isolated");
    assert_eq!(whys(std::slice::from_ref(&spinner), &[stamp("a.spinner", "0.9.0", "f1")], false)[0].1, Why::OtherVersion);
    assert_eq!(whys(std::slice::from_ref(&spinner), &[stamp("a.spinner", "1.0.0", "f0")], false)[0].1, Why::Changed, "its source changed");
    assert!(whys(&[wanted("a.spinner", "1.0.0", "")], &[stamp("a.spinner", "1.0.0", "f0")], false).is_empty(), "an unread source is not taken for a change");
    assert_eq!(
        whys(std::slice::from_ref(&spinner), &[stamp("a.spinner", "1.0.0", "f1")], true),
        [(String::new(), Why::SafeStart)],
        "a safe start asks to start as usual"
    );
    assert!(whys(&[], &[stamp("a.spinner", "1.0.0", "f1")], true).iter().all(|(_, why)| *why == Why::NotUsed), "nothing to run: no safe-start reason");
}

#[test]
fn a_plugins_fingerprint_follows_its_source_not_its_build_output() {
    let base = std::env::temp_dir().join(format!("bayleaf-rebuild-fingerprint-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(base.join("src")).unwrap();
    std::fs::write(base.join("src").join("lib.rs"), "fn a() {}").unwrap();
    let before = super::fingerprint(&base);
    std::fs::create_dir_all(base.join("target").join("release")).unwrap();
    std::fs::write(base.join("target").join("release").join("out.rlib"), "built").unwrap();
    std::fs::create_dir_all(base.join(".git")).unwrap();
    std::fs::write(base.join(".git").join("HEAD"), "ref").unwrap();
    assert_eq!(super::fingerprint(&base), before, "build output and hidden folders do not count");
    std::fs::write(base.join("src").join("lib.rs"), "fn b() {}").unwrap();
    assert_ne!(super::fingerprint(&base), before, "a changed source does");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn opening_a_project_with_built_in_plugins_says_why_a_rebuild_is_needed_and_builds_nothing_unasked() {
    let cargo = FakeCargo::new(Vec::new(), Ends::Built);
    let (registry, mut session, dir) = project("ask", Arc::clone(&cargo));
    registry.execute(&mut session, "project.plugins", &json!({})).unwrap();
    let said = status(&registry, &mut session);
    assert_eq!(said["needed"], true, "{said}");
    assert_eq!(said["reasons"][0]["why"], "notBuiltIn", "{said}");
    assert_eq!(said["reasons"][0]["name"], "Spinner", "named as the person knows it: {said}");
    assert_eq!(said["built"], false);
    assert_eq!(said["canBuild"], true);
    assert_eq!(said["restartNeeded"], false);
    assert!(said["next"].as_str().unwrap().contains("project.plugins.rebuild"), "it says what to do next: {said}");
    let listed = registry.execute(&mut session, "project.plugins", &json!({})).unwrap();
    assert!(listed["plugins"][0]["failure"].as_str().unwrap().contains("rebuilt"), "meanwhile it does not run, and says so: {listed}");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0, "nothing is built without a yes");
    cleanup(&dir);
}

#[test]
fn a_rebuild_is_kept_per_set_used_again_and_built_again_when_a_plugins_source_changes() {
    let cargo = FakeCargo::new(vec!["   Compiling spinner v0.1.0", "    Building [=====>    ] 3/10: spinner"], Ends::Built);
    let (registry, mut session, dir) = project("cache", Arc::clone(&cargo));
    let done = registry.execute(&mut session, "project.plugins.rebuild", &json!({"wait": true})).unwrap();
    assert_eq!(done["build"]["state"], "built", "{done}");
    assert_eq!(done["build"]["kept"], false);
    assert_eq!(done["built"], true, "{done}");
    assert_eq!(done["restartNeeded"], true, "the plugins run only after a restart, which the result says: {done}");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 1);
    let program = PathBuf::from(done["program"].as_str().unwrap());
    assert!(program.starts_with(dir.parent().unwrap().join("editors")), "kept in the editors' folder: {}", program.display());
    let main = std::fs::read_to_string(program.parent().unwrap().parent().unwrap().parent().unwrap().join("editor").join("src").join("main.rs")).unwrap();
    assert!(main.contains("starting(") && main.contains("example.spinner"), "the build notes what it has built in: {main}");

    let again = registry.execute(&mut session, "project.plugins.rebuild", &json!({"wait": true})).unwrap();
    assert_eq!(again["build"]["kept"], true, "{again}");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 1, "a set built before is used again with no build");

    std::fs::write(dir.join("plugins").join("spinner").join("src").join("lib.rs"), "// Spins faster.\n").unwrap();
    let changed = status(&registry, &mut session);
    assert_eq!(changed["built"], false, "a changed source makes the kept editor out of date: {changed}");
    registry.execute(&mut session, "project.plugins.rebuild", &json!({"wait": true})).unwrap();
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 2, "built again");
    cleanup(&dir);
}

#[test]
fn a_failed_rebuild_says_which_plugin_and_why() {
    let cargo = FakeCargo::new(
        vec![
            "   Compiling spinner v0.1.0 (C:/Game/plugins/spinner)",
            "error[E0425]: cannot find value `speed` in this scope",
            " --> src/lib.rs:3:5",
            "error: could not compile `spinner` (lib) due to 1 previous error",
        ],
        Ends::Fails,
    );
    let (registry, mut session, dir) = project("fails", cargo);
    let error = registry.execute(&mut session, "project.plugins.rebuild", &json!({"wait": true})).unwrap_err().to_string();
    assert!(error.contains("example.spinner") && error.contains("cannot find value"), "{error}");
    let said = status(&registry, &mut session);
    assert_eq!(said["build"]["state"], "failed", "{said}");
    assert_eq!(said["build"]["plugin"], "example.spinner");
    assert_eq!(said["build"]["name"], "Spinner");
    assert!(said["build"]["log"].as_str().unwrap().contains("src/lib.rs"), "cargo's last lines are kept: {said}");
    assert_eq!(said["built"], false, "nothing half built is taken for built");
    // Run isolated instead: no rebuild is needed any more.
    registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "mode": "isolated"})).unwrap();
    assert_eq!(status(&registry, &mut session)["needed"], false);
    cleanup(&dir);
}

#[test]
fn a_rebuild_shows_its_progress_and_cancelling_stops_it() {
    let cargo = FakeCargo::new(vec!["    Building [=====>    ] 3/10: spinner, serde"], Ends::Waits);
    let (registry, mut session, dir) = project("cancel", cargo);
    let started = registry.execute(&mut session, "project.plugins.rebuild", &json!({})).unwrap();
    assert_eq!(started["build"]["state"], "building", "it runs on while the editor is used: {started}");
    let since = std::time::Instant::now();
    while status(&registry, &mut session)["build"]["done"] != 3 && since.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let running = status(&registry, &mut session);
    assert_eq!((running["build"]["done"].as_u64(), running["build"]["total"].as_u64()), (Some(3), Some(10)), "{running}");
    assert_eq!(running["build"]["doing"], "spinner, serde");
    assert!(registry.execute(&mut session, "project.plugins.rebuild", &json!({})).is_err(), "one rebuild at a time");
    let cancelled = registry.execute(&mut session, "project.plugins.rebuildCancel", &json!({})).unwrap();
    assert_eq!(cancelled["build"]["state"], "cancelled", "{cancelled}");
    assert_eq!(cancelled["built"], false);
    assert!(registry.execute(&mut session, "project.plugins.rebuildCancel", &json!({})).is_err(), "nothing left to cancel");
    assert!(matches!(ended(&mut session), BuildState::Cancelled { .. }));
    cleanup(&dir);
}

#[test]
fn without_rust_built_in_is_not_offered_and_the_reason_is_given() {
    let cargo =
        Arc::new(FakeCargo { found: Err("Rust (cargo) is not installed here".to_owned()), lines: Vec::new(), ends: Ends::Built, builds: AtomicUsize::new(0) });
    let (registry, mut session, dir) = project("no-rust", Arc::clone(&cargo));
    let said = status(&registry, &mut session);
    assert_eq!(said["canBuild"], false, "{said}");
    assert!(said["cannotBuild"].as_str().unwrap().contains("Rust"), "{said}");
    assert!(said["next"].as_str().unwrap().contains("isolated"), "it says what can be done instead: {said}");
    let error = registry.execute(&mut session, "project.plugins.rebuild", &json!({})).unwrap_err().to_string();
    assert!(error.contains("Rust"), "{error}");
    // Choosing built in again is refused with the reason; isolated still is offered.
    registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "mode": "isolated"})).unwrap();
    let error = registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "mode": "builtin"})).unwrap_err().to_string();
    assert!(error.contains("Rust") && error.contains("isolated"), "{error}");
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0);
    cleanup(&dir);
}

#[test]
fn only_the_editor_restarts_and_only_when_asked_into_a_build_that_exists() {
    let cargo = FakeCargo::new(Vec::new(), Ends::Built);
    let (registry, mut session, dir) = project("restart", cargo);
    let error = registry.execute(&mut session, "project.plugins.restart", &json!({})).unwrap_err().to_string();
    assert!(error.contains("not built yet"), "{error}");
    registry.execute(&mut session, "project.plugins.rebuild", &json!({"wait": true})).unwrap();
    assert!(super::take_restart(&mut session).is_none(), "building never restarts by itself");
    let error = registry.execute(&mut session, "project.plugins.restart", &json!({})).unwrap_err().to_string();
    assert!(error.contains("only the editor restarts itself") && error.contains("bayleaf"), "the command line is told what to start: {error}");
    super::allow_restart(&mut session);
    let asked = registry.execute(&mut session, "project.plugins.restart", &json!({"safe": true})).unwrap();
    assert_eq!(asked["restarting"], true, "{asked}");
    let restart = super::take_restart(&mut session).unwrap();
    assert!(restart.safe);
    assert!(restart.program.is_file());
    assert!(restart.open.as_ref().is_some_and(|open| open.starts_with(&dir)), "the same project opens: {restart:?}");
    assert!(super::take_restart(&mut session).is_none(), "asked once, taken once");
    // The project no longer runs it built in: nothing needs a restart.
    registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "on": false})).unwrap();
    assert!(registry.execute(&mut session, "project.plugins.restart", &json!({})).is_err());
    cleanup(&dir);
}

#[test]
fn rebuild_commands_refuse_hostile_params_without_building() {
    let cargo = FakeCargo::new(Vec::new(), Ends::Built);
    let (registry, mut session, dir) = project("hostile", Arc::clone(&cargo));
    for (id, bad) in [
        ("project.plugins.rebuild", json!({"wait": "yes"})),
        ("project.plugins.rebuild", json!({"folder": "../../etc"})),
        ("project.plugins.restart", json!({"safe": 1})),
        ("project.plugins.restart", json!({"program": "C:/Windows/notepad.exe"})),
        ("project.plugins.editorStatus", json!({"anything": true})),
        ("project.plugins.rebuildCancel", json!({"now": true})),
    ] {
        assert!(registry.execute(&mut session, id, &bad).is_err(), "{id} took {bad}");
    }
    assert_eq!(cargo.builds.load(Ordering::SeqCst), 0);
    assert!(super::take_restart(&mut session).is_none());
    cleanup(&dir);
}

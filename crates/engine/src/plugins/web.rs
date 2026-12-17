//! Web games with plugins (`docs/plugins.md`, "Exported games"). A web game runs each plugin the
//! way the project runs it in the editor:
//!
//! - *Isolated*: its WebAssembly and its manifest go in the game's pack, and the web player loads
//!   it in the same sandbox (wasmi) the editor does. The prebuilt web player does this; nothing is
//!   built.
//! - *Built in*: the game takes a web player of its own with the plugins compiled in: a small crate
//!   around `bayleaf_player::web::start` that registers them first ([`prepare_player`]), built for
//!   WebAssembly with cargo and prepared with wasm-bindgen. Each set of built-in plugins, with the
//!   modules the game uses, gets its own, kept in `<editors>/web/<set>` (`build::editors_dir`) and
//!   used again while the plugins' source is unchanged. The first build takes many minutes, so the
//!   export builds it only when asked (`build: true`, Build Now in the editor), and says beforehand
//!   that a build is needed and why ([`need`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::rebuild::{self, Cargo, Wanted};
use super::{Mode, build};
use crate::confine::Access;
use crate::export::Severity;
use crate::native_export::Progress;
use crate::{CommandError, Session};

/// The package of a game's web player with plugins built in.
pub const PACKAGE: &str = "bayleaf-web-player-with-plugins";
/// The name wasm-bindgen gives the player's files, as the page loads them
/// (`crate::web_export::PLAYER_SCRIPT` and `PLAYER_MODULE`).
pub const PLAYER_NAME: &str = "bayleaf_player";
/// The folder the built player is in, inside the folder its set is kept in.
pub const PLAYER_FOLDER: &str = crate::web_export::PLAYER_FOLDER;
/// The file in a kept web player's folder that says what it was built with.
const STAMP_FILE: &str = rebuild::STAMP_FILE;

/// Where a web game's pack holds the plugin `id` it runs isolated: its manifest in this folder, from
/// the game's folder; its WebAssembly beside it, where `super::wasm_path` looks.
pub fn game_path(id: &str) -> String {
    format!("{}/{id}", super::BUILD_FOLDER)
}

/// What a game's web player with plugins was built with: each plugin's id, version and source
/// fingerprint, and the player's features (the modules the game uses).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    plugins: Vec<(String, String, String)>,
    features: Vec<String>,
}

fn stamp_of(wanted: &[Wanted], features: &[&str]) -> Stamp {
    let mut plugins: Vec<(String, String, String)> = wanted.iter().map(|w| (w.source.id.clone(), w.source.version.clone(), w.fingerprint.clone())).collect();
    plugins.sort();
    Stamp { plugins, features: features.iter().map(|f| (*f).to_owned()).collect() }
}

/// What a web game needs for the open project's plugins.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebNeed {
    /// The plugins on and run isolated (ids): their WebAssembly goes in the game's pack.
    pub isolated: Vec<String>,
    /// The plugins on and run built in (ids), and their names: the game takes a web player of
    /// its own with them compiled in.
    pub builtin: Vec<String>,
    pub names: Vec<String>,
    /// That web player is built and up to date: the export uses it as it is.
    pub built: bool,
    /// It has to be built first (many minutes the first time), and why.
    pub needed: bool,
    pub reasons: Vec<String>,
    /// The set's name, the folder it is kept in, and the player in it.
    pub set: Option<String>,
    pub folder: Option<PathBuf>,
    pub player: Option<PathBuf>,
    /// Why it cannot be built here, when it cannot (no Rust, no wasm-bindgen, no engine source).
    pub cannot_build: Option<String>,
}

/// The wasm-bindgen version the engine's `Cargo.lock` holds: the one its web player is built with.
fn bindgen_version(engine: &Path) -> Option<String> {
    let lock = std::fs::read_to_string(engine.join("Cargo.lock")).ok()?;
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == "name = \"wasm-bindgen\"" {
            return lines.next()?.strip_prefix("version = \"")?.strip_suffix('"').map(str::to_owned);
        }
    }
    None
}

/// The player's cargo features for the game's modules.
fn features(session: &Session) -> Vec<&'static str> {
    crate::native_export::player_features(&crate::modules::used(session))
}

/// The plugins the project runs isolated, on.
fn isolated(session: &Session) -> Vec<&super::Loaded> {
    session.plugins.list().iter().filter(|p| p.entry.on && p.entry.mode == Mode::Isolated).collect()
}

/// Whether a web player was built in `folder` with `stamp`, and if not, why.
fn up_to_date(folder: &Path, stamp: &Stamp, wanted: &[Wanted]) -> Result<(), Vec<String>> {
    let player = folder.join(PLAYER_FOLDER);
    let read = std::fs::read_to_string(folder.join(STAMP_FILE)).ok().and_then(|text| serde_json::from_str::<Stamp>(&text).ok());
    let names = wanted.iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join(", ");
    let Some(read) = read.filter(|_| crate::web_export::has_player(&player)) else {
        return Err(vec![format!("No web player is built with {names} yet.")]);
    };
    if &read == stamp {
        return Ok(());
    }
    let mut why: Vec<String> = wanted
        .iter()
        .filter(|w| !read.plugins.iter().any(|(id, version, fingerprint)| *id == w.source.id && *version == w.source.version && *fingerprint == w.fingerprint))
        .map(|w| format!("{}'s source changed since the game's web player was built with it.", w.name))
        .collect();
    if why.is_empty() {
        why.push(format!("The game's web player with {names} was built for other modules."));
    }
    Err(why)
}

/// What a web game of the open project needs for its plugins: the isolated ones go in its pack;
/// the built-in ones need a web player built with them, kept per set, which may be built already.
pub fn need(session: &Session) -> WebNeed {
    let mut need = WebNeed { isolated: isolated(session).iter().map(|p| p.entry.id.clone()).collect(), ..WebNeed::default() };
    let wanted = rebuild::wanted(session);
    if wanted.is_empty() {
        return need;
    }
    need.builtin = wanted.iter().map(|w| w.source.id.clone()).collect();
    need.names = wanted.iter().map(|w| w.name.clone()).collect();
    let features = features(session);
    let sources: Vec<build::Source> = wanted.iter().map(|w| w.source.clone()).collect();
    let named = format!("{}\nweb {}", build::set_name(&sources), features.join(","));
    let set = format!("{:016x}", rebuild::fnv(rebuild::FNV_START, named.as_bytes()));
    let tools = &session.plugins.rebuild.tools;
    match tools.editors.clone().or_else(build::editors_dir) {
        Some(dir) => {
            let folder = dir.join("web").join(&set);
            match up_to_date(&folder, &stamp_of(&wanted, &features), &wanted) {
                Ok(()) => need.built = true,
                Err(why) => need.reasons = why,
            }
            need.player = Some(folder.join(PLAYER_FOLDER));
            need.folder = Some(folder);
        }
        None => need.cannot_build = Some("there is no home folder to keep web players in".to_owned()),
    }
    need.set = Some(set);
    need.needed = !need.built;
    if need.needed && need.cannot_build.is_none() {
        let engine = tools.engine.clone().or_else(crate::native_export::engine_source);
        need.cannot_build = match engine.as_deref().map(|e| (e, bindgen_version(e))) {
            None => Some("the engine's source is not found (set BAYLEAF_SOURCE_DIR to it), and building plugins into a web game needs it".to_owned()),
            Some((engine, None)) => Some(format!("{} names no wasm-bindgen version", engine.join("Cargo.lock").display())),
            Some((_, Some(bindgen))) => tools.cargo.web_found(&bindgen).err(),
        };
    }
    need
}

/// What exporting the game for the web finds of its plugins.
pub(crate) fn findings(session: &Session, need: &WebNeed) -> Vec<(Severity, String)> {
    let mut found = Vec::new();
    for plugin in session.plugins.list().iter().filter(|p| p.entry.on) {
        let Ok(manifest) = &plugin.manifest else { continue };
        let name = plugin.name();
        if manifest.reach.network {
            found.push((
                Severity::Error,
                format!(
                    "The plugin {name} asks to reach the network, which no part of the engine can give plugins yet, in the editor or in a game; a web game with it is refused rather than shipped without what it asks. Turn it off to export for the web."
                ),
            ));
        }
        if let Some(off) = manifest.needs.iter().find(|m| !crate::modules::is_on(session, m)) {
            found.push((
                Severity::Error,
                format!("The plugin {name} needs the {} module, which this project has turned off.", crate::modules::names(&[off.as_str()])),
            ));
            continue;
        }
        match plugin.entry.mode {
            Mode::Isolated => match plugin.failure() {
                Some(why) => found
                    .push((Severity::Error, format!("The plugin {name} runs isolated, and the web game takes its WebAssembly, which does not load: {why}"))),
                None => found.push((
                    Severity::Note,
                    format!(
                        "The plugin {name} runs isolated in the web game, as in the editor: its WebAssembly goes in game.pack and runs in the same sandbox."
                    ),
                )),
            },
            Mode::Builtin if !plugin.entry.trusted => found.push((
                Severity::Error,
                format!("The plugin {name} is chosen to run built in, and it was not trusted: trust it or run it isolated to export for the web."),
            )),
            Mode::Builtin => {}
        }
    }
    if !need.builtin.is_empty() {
        let names = need.names.join(", ");
        if need.built {
            let folder = need.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
            found.push((Severity::Note, format!("The game takes its own web player with {names} built in, which is built (kept in {folder}).")));
        } else if let Some(why) = &need.cannot_build {
            found.push((
                Severity::Error,
                format!(
                    "The plugins {names} run built in, so the web game needs a web player built with them, and it cannot be built here: {why}. Run them isolated (project.plugin.set mode: isolated) to export for the web."
                ),
            ));
        } else {
            found.push((
                Severity::Warning,
                format!(
                    "The plugins {names} run built in, so the web game needs a web player built with them: {} The export builds it when asked (Build Now, or build: true); the first build takes many minutes.",
                    need.reasons.join(" ")
                ),
            ));
        }
    }
    if !need.builtin.is_empty() || !need.isolated.is_empty() {
        found.push((Severity::Note, "NOTICE.txt beside index.html lists the plugins with their licences and the crates they are built from.".to_owned()));
    }
    found
}

/// An isolated plugin's files for a web game's pack.
#[derive(Clone, Debug)]
pub(crate) struct Packed {
    pub id: String,
    pub manifest: PathBuf,
    pub wasm: PathBuf,
}

/// A game's web player with plugins built in, to build (or use as it is kept).
#[derive(Clone)]
pub(crate) struct PlayerBuild {
    cargo: Arc<dyn Cargo>,
    engine: PathBuf,
    sources: Vec<build::Source>,
    /// Each plugin's package name and id, for saying which failed.
    packages: Vec<(String, String)>,
    features: Vec<&'static str>,
    folder: PathBuf,
    stamp: Stamp,
    jobs: usize,
    /// It is to be built now; else it is built already.
    pub now: bool,
}

impl std::fmt::Debug for PlayerBuild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerBuild").field("folder", &self.folder).field("sources", &self.sources).field("now", &self.now).finish_non_exhaustive()
    }
}

impl PlayerBuild {
    /// The plugins built into it (ids).
    pub fn ids(&self) -> Vec<String> {
        self.sources.iter().map(|s| s.id.clone()).collect()
    }

    /// The folder the player is (or will be) in.
    pub fn player(&self) -> PathBuf {
        self.folder.join(PLAYER_FOLDER)
    }
}

/// What a web export does with the project's plugins.
#[derive(Clone, Debug, Default)]
pub(crate) struct WebPlan {
    pub isolated: Vec<Packed>,
    pub build: Option<PlayerBuild>,
    /// Every plugin the game holds, for its notice.
    pub notice: Vec<build::Source>,
}

/// Settles what a web export does with the project's plugins, checking what it reads and writes:
/// refused when the built-in plugins need their web player built and `build` does not ask for it,
/// or when it cannot be built here.
pub(crate) fn plan(session: &Session, build_now: bool) -> Result<WebPlan, CommandError> {
    let need = need(session);
    let mut plan = WebPlan::default();
    let project = session.project_dir().map(Path::to_path_buf).unwrap_or_default();
    for plugin in isolated(session) {
        let Ok(manifest) = &plugin.manifest else { continue };
        let manifest_path = session.allowed(&plugin.folder.join("plugin.json"), Access::Read)?;
        let wasm = session.allowed(&super::wasm_path(&project, &plugin.entry.id), Access::Read)?;
        plan.isolated.push(Packed { id: plugin.entry.id.clone(), manifest: manifest_path, wasm });
        plan.notice.push(build::Source { id: plugin.entry.id.clone(), folder: plugin.folder.clone(), version: manifest.version.clone() });
    }
    if need.builtin.is_empty() {
        return Ok(plan);
    }
    let names = need.names.join(", ");
    if need.needed {
        if let Some(why) = &need.cannot_build {
            return Err(CommandError::Failed(format!(
                "the plugins {names} run built in, so the web game needs a web player built with them, which cannot be built here: {why}; run them isolated (project.plugin.set mode: isolated) to export for the web"
            )));
        }
        if !build_now {
            return Err(CommandError::Failed(format!(
                "the plugins {names} run built in, so the web game needs a web player built with them, which is not built yet ({}); the first build takes many minutes, so ask the person first, then export again with build: true",
                need.reasons.join(" ")
            )));
        }
    }
    let wanted = rebuild::wanted(session);
    let mut packages = Vec::new();
    for plugin in &wanted {
        let folder = session.allowed(&plugin.source.folder, Access::Read)?;
        let (package, _) = build::package(&folder).map_err(CommandError::Failed)?;
        packages.push((package, plugin.source.id.clone()));
    }
    let tools = &session.plugins.rebuild.tools;
    let engine =
        tools.engine.clone().or_else(crate::native_export::engine_source).ok_or_else(|| CommandError::Said(crate::msg!("the engine's source is not found")))?;
    let folder = need.folder.clone().ok_or_else(|| CommandError::Failed("there is no folder to keep the game's web player in".to_owned()))?;
    let folder = session.allowed(&folder, if need.needed { Access::Write } else { Access::Read })?;
    let features = features(session);
    plan.build = Some(PlayerBuild {
        cargo: Arc::clone(&tools.cargo),
        engine,
        sources: wanted.iter().map(|w| w.source.clone()).collect(),
        packages,
        stamp: stamp_of(&wanted, &features),
        features,
        folder,
        jobs: tools.jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1))),
        now: need.needed,
    });
    plan.notice.extend(wanted.iter().map(|w| w.source.clone()));
    Ok(plan)
}

/// The isolated plugins' files for the game's pack: each manifest at [`game_path`], its
/// WebAssembly where `super::wasm_path` looks.
pub(crate) fn pack_files(plan: &WebPlan) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for plugin in &plan.isolated {
        let read = |path: &Path| std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()));
        out.push((format!("{}/plugin.json", game_path(&plugin.id)), read(&plugin.manifest)?));
        out.push((format!("{}/{}.wasm", super::BUILD_FOLDER, plugin.id), read(&plugin.wasm)?));
    }
    Ok(out)
}

/// Writes the workspace that builds a game's web player with `plugins` in, in `folder`: a library
/// for WebAssembly around `bayleaf_player::web::start` (the player's `wrapped` feature, with the
/// player features `features`), whose start registers the plugins first.
pub fn prepare_player(engine: &Path, plugins: &[build::Source], features: &[&str], folder: &Path) -> Result<(), String> {
    let fail = |what: &Path, e: std::io::Error| format!("cannot write {}: {e}", what.display());
    std::fs::create_dir_all(folder.join("player").join("src")).map_err(|e| fail(folder, e))?;
    build::write_workspace(engine, folder, "player", "Builds a game's web player with its plugins in")?;
    let bindgen = bindgen_version(engine).ok_or_else(|| format!("{} names no wasm-bindgen version", engine.join("Cargo.lock").display()))?;
    let path = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let mut wanted = vec!["\"wrapped\"".to_owned()];
    wanted.extend(features.iter().map(|f| format!("\"{f}\"")));
    let manifest = format!(
        "[package]\nname = \"{PACKAGE}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[lib]\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n\n[dependencies]\nbayleaf-player = {{ path = \"{}\", default-features = false, features = [{}] }}\nbayleaf-engine = {{ path = \"{}\", default-features = false }}\n# Built in also for WebAssembly: the plugins give `bayleaf_plugin()` here.\nbayleaf-plugin-api = {{ path = \"{}\", features = [\"builtin\"] }}\n# The version of the wasm-bindgen that prepares the player.\nwasm-bindgen = \"={bindgen}\"\n{}",
        path(engine.join("apps").join("bayleaf-player")),
        wanted.join(", "),
        path(engine.join("crates").join("engine")),
        path(engine.join("crates").join("plugin-api")),
        build::dependency_lines(plugins)?
    );
    let player = folder.join("player").join("Cargo.toml");
    std::fs::write(&player, manifest).map_err(|e| fail(&player, e))?;
    let lib = format!(
        "//! A game's web player with its plugins built in. Written by Bayleaf's export; do not edit.\n\n/// Runs when the page has loaded the module: registers the plugins, then starts the web player.\n#[wasm_bindgen::prelude::wasm_bindgen(start)]\npub fn start() {{\n{}    bayleaf_player::web::start();\n}}\n",
        build::registration(plugins)
    );
    let lib_path = folder.join("player").join("src").join("lib.rs");
    std::fs::write(&lib_path, lib).map_err(|e| fail(&lib_path, e))
}

/// What a build of the game's web player answers when it was stopped.
pub(crate) const STOPPED: &str = "the build was stopped";

/// Builds the game's web player `build` settled, telling `report` how far cargo is, and notes what
/// it was built with, so the next export with the same plugins uses it as it is. A failure names
/// the plugin whose crate did not compile, when cargo says, with cargo's last lines after the
/// first line.
pub(crate) fn build_player(build: &PlayerBuild, report: &mut dyn FnMut(&Progress), stop: &AtomicBool) -> Result<(), String> {
    let folder = build.folder.as_path();
    prepare_player(&build.engine, &build.sources, &build.features, folder)?;
    // A stamp from before no longer holds while this builds.
    let _ = std::fs::remove_file(folder.join(STAMP_FILE));
    let mut heard = rebuild::Heard::default();
    let out = build.player();
    let result = build.cargo.build_web(
        folder,
        &out,
        build.jobs,
        &mut |line| {
            if let Some(now) = heard.line(line) {
                report(&now);
            }
        },
        stop,
    );
    if stop.load(Ordering::Relaxed) {
        return Err(STOPPED.to_owned());
    }
    match result {
        Ok(()) if crate::web_export::has_player(&out) => {
            let text = serde_json::to_string_pretty(&build.stamp).map_err(|e| e.to_string())?;
            std::fs::write(folder.join(STAMP_FILE), text).map_err(|e| format!("cannot write {}: {e}", folder.join(STAMP_FILE).display()))
        }
        Ok(()) => Err(format!("the game's web player was built, but it is not in {}\n{}", out.display(), heard.log())),
        Err(why) => {
            let failed = heard.failed.iter().find_map(|package| build.packages.iter().find(|(p, _)| p == package).map(|(_, id)| id.clone()));
            let why = heard.first_error.clone().unwrap_or(why);
            Err(match failed {
                Some(plugin) => format!("the game's web player did not build: the plugin {plugin} failed: {why}\n{}", heard.log()),
                None => format!("the game's web player did not build: {why}\n{}", heard.log()),
            })
        }
    }
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;

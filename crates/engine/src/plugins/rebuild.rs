//! The editor building itself with a project's built-in plugins, and restarting in that build
//! (`docs/plugins.md`, decisions 6, 7 and 9).
//!
//! [`need`] says whether the editor running is the one the open project needs: one with exactly
//! the plugins the project runs built in, at their versions, as their source is now, started as
//! usual. When it is not, the editor asks the person first and never rebuilds unasked. A yes
//! starts [`start`]: cargo builds an editor with those plugins on a thread of its own, in a folder
//! kept per set of plugins (`build::editors_dir`), its progress read from cargo's output, until it
//! is done, fails (saying which plugin and why when cargo says so) or is cancelled. A set built
//! before, and still up to date, is used again without a build. Restarting is a command of its
//! own (`project.plugins.restart`): the editor program ends, asking about unsaved changes first,
//! and starts that build with the same project open. Without Rust (cargo) nothing is built, and
//! the reason is said.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bayleaf_core::time::Instant;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Mode, build, builtin};
use crate::confine::Access;
use crate::native_export::Progress;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session};

/// The variable a plugin-less editor sets for the editors it restarts in, naming itself, so one of
/// them can go back to it when a project needs no built-in plugins.
pub const PLAIN_EDITOR_VAR: &str = "BAYLEAF_PLAIN_EDITOR";
/// The file in an editor's folder that says what it was last built with.
pub const STAMP_FILE: &str = "bayleaf-build.json";
/// Most bytes of a plugin's source read for its fingerprint; past that, files count by size and time.
const FINGERPRINT_BYTES: u64 = 32 << 20;
/// Most files of a plugin's folder looked at for its fingerprint.
const FINGERPRINT_FILES: usize = 20_000;
/// Lines of cargo's output kept to say why a build failed.
const KEPT_LINES: usize = 60;
/// How often a waiting command and a build look whether they are done or asked to stop.
const POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// What runs Rust's cargo for a rebuild, and for a game's web player with plugins built in
/// (`super::web`): [`SystemCargo`], or a stand-in in tests.
pub trait Cargo: Send + Sync {
    /// Whether cargo runs here; why not when it does not.
    fn found(&self) -> Result<(), String>;
    /// Builds the editor workspace in `folder` with `jobs` jobs, telling `said` each line cargo
    /// writes (its progress line too), until it is done or `stop` is set. An error says why.
    fn build(&self, folder: &Path, jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String>;
    /// Whether a game's web player can be built here: cargo, the WebAssembly target and
    /// wasm-bindgen at `bindgen` (the version the engine's `Cargo.lock` holds); why not when not.
    fn web_found(&self, bindgen: &str) -> Result<(), String> {
        let _ = bindgen;
        self.found()
    }
    /// Builds the web player workspace in `folder` (`super::web::prepare_player`) for WebAssembly
    /// as [`Cargo::build`] builds the editor's, then has wasm-bindgen write the player (its module
    /// and the script that loads it) into `out`.
    fn build_web(&self, folder: &Path, out: &Path, jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String>;
}

/// The cargo installed on this computer (`CARGO`, else `cargo` on the path).
pub struct SystemCargo;

impl Cargo for SystemCargo {
    fn found(&self) -> Result<(), String> {
        if crate::native_export::cargo_found() {
            Ok(())
        } else {
            Err("Rust (cargo) is not installed here, and building plugins into the editor needs it (https://rustup.rs)".to_owned())
        }
    }

    fn build(&self, folder: &Path, jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        let mut cargo = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo
            .args(["build", "--release", "--manifest-path"])
            .arg(folder.join("Cargo.toml"))
            .args(["-p", "bayleaf-editor-with-plugins", "-j", &jobs.max(1).to_string()])
            .env("CARGO_TARGET_DIR", folder.join("target"));
        run_cargo(cargo, said, stop).map_err(|e| e.unwrap_or_else(|| "the editor did not build".to_owned()))
    }

    fn web_found(&self, bindgen: &str) -> Result<(), String> {
        if !crate::native_export::cargo_found() {
            return Err("Rust (cargo) is not installed here, and building plugins into a web game needs it (https://rustup.rs)".to_owned());
        }
        let install = format!("cargo install wasm-bindgen-cli --version {bindgen} --locked");
        match std::process::Command::new("wasm-bindgen").arg("--version").output() {
            Ok(out) if String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1) == Some(bindgen) => Ok(()),
            Ok(out) => Err(format!("wasm-bindgen {bindgen} is needed, and {} is installed: run {install}", String::from_utf8_lossy(&out.stdout).trim())),
            Err(_) => Err(format!("wasm-bindgen is not installed, and building plugins into a web game needs it: run {install}")),
        }
    }

    fn build_web(&self, folder: &Path, out: &Path, jobs: usize, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        let target = build::WASM_TARGET;
        let mut cargo = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo
            .args(["build", "--release", "--target", target, "--manifest-path"])
            .arg(folder.join("Cargo.toml"))
            .args(["-p", super::web::PACKAGE, "-j", &jobs.max(1).to_string()])
            .env("CARGO_TARGET_DIR", folder.join("target"))
            // Only its own settings: no `.cargo/config.toml` of wherever this program runs.
            .current_dir(folder)
            // Random numbers through the browser's, as the web player takes them (the engine's
            // `.cargo/config.toml`, which a workspace elsewhere does not read).
            .env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", "--cfg getrandom_backend=\"wasm_js\"");
        run_cargo(cargo, said, stop)
            .map_err(|e| e.unwrap_or_else(|| format!("the web player did not build (it needs the WebAssembly target: rustup target add {target})")))?;
        let module = folder.join("target").join(target).join("release").join(format!("{}.wasm", super::web::PACKAGE.replace('-', "_")));
        if out.exists() {
            std::fs::remove_dir_all(out).map_err(|e| format!("cannot clear {}: {e}", out.display()))?;
        }
        let bindgen = std::process::Command::new("wasm-bindgen")
            .args(["--target", "web", "--no-typescript", "--out-name", super::web::PLAYER_NAME, "--out-dir"])
            .arg(out)
            .arg(&module)
            .output()
            .map_err(|e| format!("wasm-bindgen does not run: {e}"))?;
        if bindgen.status.success() {
            return Ok(());
        }
        for line in String::from_utf8_lossy(&bindgen.stderr).lines() {
            said(line);
        }
        Err(format!("wasm-bindgen could not prepare {}", module.display()))
    }
}

/// Runs `cargo` (a build), telling `said` each line it writes (its progress line too), until it is
/// done or `stop` is set. An error says why when it is not cargo's own failure (`None`).
fn run_cargo(mut cargo: std::process::Command, said: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), Option<String>> {
    use std::io::Read;
    let mut child = cargo
        // Cargo's progress line also when its output is not a terminal, wide enough to read.
        .env("CARGO_TERM_PROGRESS_WHEN", "always")
        .env("CARGO_TERM_PROGRESS_WIDTH", "200")
        .env("CARGO_TERM_COLOR", "never")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| Some(format!("building plugins in needs Rust (cargo): {e}")))?;
    // Cargo's output is read on a thread of its own, so a stop is seen while cargo says nothing.
    let (tell, heard) = mpsc::channel::<String>();
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let (mut line, mut chunk) = (Vec::new(), [0u8; 4096]);
            while let Ok(read) = stderr.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                for &byte in &chunk[..read] {
                    // The progress line is redrawn after a carriage return; others end with a newline.
                    if byte != b'\r' && byte != b'\n' {
                        line.push(byte);
                        continue;
                    }
                    let text = String::from_utf8_lossy(&line).into_owned();
                    line.clear();
                    if !text.trim().is_empty() && tell.send(text).is_err() {
                        return;
                    }
                }
            }
        });
    }
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            child.kill().ok();
            child.wait().ok();
            return Err(Some("the build was cancelled".to_owned()));
        }
        match heard.recv_timeout(POLL) {
            Ok(text) => said(&text),
            Err(mpsc::RecvTimeoutError::Disconnected) => break child.wait(),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait().transpose() {
                    while let Ok(text) = heard.recv_timeout(POLL) {
                        said(&text);
                    }
                    break status;
                }
            }
        }
    };
    let status = status.map_err(|e| Some(format!("the build did not finish: {e}")))?;
    if status.success() { Ok(()) } else { Err(None) }
}

/// What a rebuild runs with: cargo, where editors are kept, how many jobs cargo runs, and where
/// the engine's source is. The defaults are this computer's; tests give stand-ins.
#[derive(Clone)]
pub struct Tools {
    pub cargo: Arc<dyn Cargo>,
    /// Where editors are kept; `None` for `build::editors_dir`.
    pub editors: Option<PathBuf>,
    /// Cargo's jobs; `None` for half the processors, so the computer stays usable meanwhile.
    pub jobs: Option<usize>,
    /// The engine's source; `None` for `native_export::engine_source`.
    pub engine: Option<PathBuf>,
}

impl Default for Tools {
    fn default() -> Self {
        Self { cargo: Arc::new(SystemCargo), editors: None, jobs: None, engine: None }
    }
}

/// Why the editor running is not the one the project needs, for one plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The project runs it built in, and this editor does not have it.
    NotBuiltIn,
    /// This editor has it built in, and the project does not run it built in (off, isolated or
    /// not in the project).
    NotUsed,
    /// This editor has another version of it built in.
    OtherVersion,
    /// Its source changed since this editor was built.
    Changed,
    /// This editor started safely, without its built-in plugins.
    SafeStart,
}

/// One reason a rebuild (or a restart) is needed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reason {
    /// The plugin's id; empty for a safe start.
    pub plugin: String,
    /// Its name, from its manifest, else its id.
    pub name: String,
    pub why: Why,
    /// The reason in words.
    pub text: String,
}

/// A plugin the project runs built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub source: build::Source,
    pub name: String,
    /// Its source's fingerprint now; empty when it could not be read.
    pub fingerprint: String,
}

/// Whether the editor running is the one the open project needs, and how to get that one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    /// The editor running is not the one the project needs.
    pub needed: bool,
    pub reasons: Vec<Reason>,
    /// The plugins the project runs built in (ids), and their names.
    pub plugins: Vec<String>,
    pub names: Vec<String>,
    /// The set's name, and the folder its editor is kept in; none when the project needs the
    /// editor without plugins.
    pub set: Option<String>,
    pub folder: Option<PathBuf>,
    /// The program to restart in, when it is known.
    pub program: Option<PathBuf>,
    /// That program is built and up to date: restarting needs no build.
    pub built: bool,
    /// Why it cannot be built here, when it cannot (no Rust, no engine source, no home folder).
    pub cannot_build: Option<String>,
    /// That program's last start did not finish: a built-in plugin may break it.
    pub crashed: bool,
    /// This editor started safely, without its built-in plugins.
    pub safe_start: bool,
    /// Tells this need from others: the editor asks once for each.
    pub key: String,
}

/// How the last rebuild went, or how far the one running is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum BuildState {
    /// No rebuild since the editor started.
    #[default]
    Idle,
    /// Cargo runs: the parts done and in all (0 until cargo has counted them) and what it builds.
    Building { done: usize, total: usize, doing: String, seconds: f64, plugins: Vec<String> },
    /// The editor is built (`kept`: it was built before and is used again).
    Built { program: PathBuf, seconds: f64, kept: bool },
    /// It did not build: the plugin whose crate failed, when cargo said, and why.
    Failed { plugin: Option<String>, name: Option<String>, why: String, log: String, seconds: f64 },
    /// It was cancelled before it was done.
    Cancelled { seconds: f64 },
}

/// How a build's thread ended.
enum Ended {
    Built(PathBuf),
    Failed { plugin: Option<String>, why: String, log: String },
    Cancelled,
}

/// A rebuild running on a thread of its own.
struct Running {
    started: Instant,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    answer: mpsc::Receiver<Ended>,
    plugins: Vec<String>,
    /// The plugins' names by id, for saying which failed.
    names: Vec<(String, String)>,
}

/// The program to start instead of this one, asked for by `project.plugins.restart`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restart {
    pub program: PathBuf,
    /// The scene or project file it opens.
    pub open: Option<PathBuf>,
    /// It starts safely, without its built-in plugins.
    pub safe: bool,
}

/// The session's rebuild: its tools, the one running or how the last went, and a restart asked for.
#[derive(Default)]
pub struct Rebuild {
    pub(crate) tools: Tools,
    running: Option<Running>,
    last: BuildState,
    /// The program running the session restarts itself (the editor); the command line does not.
    restarts: bool,
    restart: Option<Restart>,
}

/// Gives the session's rebuilds other tools: a stand-in cargo, another folder for editors.
pub fn set_tools(session: &mut Session, tools: Tools) {
    session.plugins.rebuild.tools = tools;
}

/// Says that the program running `session` restarts itself when `project.plugins.restart` asks
/// (the editor does; [`take_restart`] gives it what to start).
pub fn allow_restart(session: &mut Session) {
    session.plugins.rebuild.restarts = true;
}

/// The restart `project.plugins.restart` asked for, once.
pub fn take_restart(session: &mut Session) -> Option<Restart> {
    session.plugins.rebuild.restart.take()
}

/// FNV-1a over `bytes`, from `hash`: stable across builds and systems.
pub(super) fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

pub(super) const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// The fingerprint of a plugin's source: its files' paths and bytes, leaving out build output
/// (`target`), its `Cargo.lock` and hidden folders. It changes when the source does, so the editor can tell when
/// an editor built with the plugin is out of date.
pub fn fingerprint(folder: &Path) -> String {
    let mut files = Vec::new();
    gather(folder, "", &mut files, 0);
    files.sort();
    let mut hash = FNV_START;
    let mut read = 0u64;
    for relative in &files {
        let path = folder.join(relative);
        hash = fnv(fnv(hash, relative.as_bytes()), &[0]);
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if read + meta.len() <= FINGERPRINT_BYTES
            && let Ok(bytes) = std::fs::read(&path)
        {
            read += meta.len();
            hash = fnv(hash, &bytes);
            continue;
        }
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        hash = fnv(fnv(hash, &meta.len().to_le_bytes()), &modified.to_le_bytes());
    }
    format!("{hash:016x}")
}

/// The files under `dir` (`relative` from the plugin's folder), with `/` between folders.
fn gather(dir: &Path, relative: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 16 || out.len() >= FINGERPRINT_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Its own lock file plays no part where it is built in (the build's workspace has one), and
        // cargo writes it when it only reads the crate (`cargo metadata`, for its licences).
        if name.starts_with('.') || (depth == 0 && (name == "target" || name == "Cargo.lock")) {
            continue;
        }
        let inside = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => gather(&entry.path(), &inside, out, depth + 1),
            Ok(kind) if kind.is_file() && out.len() < FINGERPRINT_FILES => out.push(inside),
            _ => {}
        }
    }
}

/// Why the editor with `has` compiled in (started safely when `safe`) is not the one for the
/// plugins in `wanted`: none when it is.
pub fn reasons(wanted: &[Wanted], has: &[builtin::Stamp], safe: bool) -> Vec<Reason> {
    let mut out = Vec::new();
    for plugin in wanted {
        let id = &plugin.source.id;
        let reason = |why: Why, text: String| Reason { plugin: id.clone(), name: plugin.name.clone(), why, text };
        match has.iter().find(|h| &h.id == id) {
            None => out.push(reason(Why::NotBuiltIn, format!("{} runs built in, and this editor does not have it built in.", plugin.name))),
            Some(stamp) if stamp.version != plugin.source.version => out.push(reason(
                Why::OtherVersion,
                format!("This editor has {} {} built in; the project's is {}.", plugin.name, stamp.version, plugin.source.version),
            )),
            Some(stamp) if !plugin.fingerprint.is_empty() && !stamp.fingerprint.is_empty() && stamp.fingerprint != plugin.fingerprint => {
                out.push(reason(Why::Changed, format!("{}'s source changed since this editor was built; this editor runs its old code.", plugin.name)));
            }
            Some(_) => {}
        }
    }
    for stamp in has.iter().filter(|h| !wanted.iter().any(|w| w.source.id == h.id)) {
        out.push(Reason {
            plugin: stamp.id.clone(),
            name: stamp.id.clone(),
            why: Why::NotUsed,
            text: format!("This editor has {} built in, and the project does not run it built in.", stamp.id),
        });
    }
    if safe && !wanted.is_empty() && out.is_empty() {
        out.push(Reason {
            plugin: String::new(),
            name: String::new(),
            why: Why::SafeStart,
            text: "This editor started safely, without its built-in plugins.".to_owned(),
        });
    }
    out
}

/// The plugins the open project runs built in: on, chosen to run built in, trusted, readable,
/// and with the modules they need on.
pub fn wanted(session: &Session) -> Vec<Wanted> {
    session
        .plugins
        .list()
        .iter()
        // The engine's own modules that run as plugins are compiled into every build of it.
        .filter(|p| p.entry.on && p.entry.mode == Mode::Builtin && p.entry.trusted && p.listed())
        .filter_map(|p| {
            let manifest = p.manifest.as_ref().ok()?;
            if manifest.needs.iter().any(|m| !crate::modules::is_on(session, m)) {
                return None;
            }
            let fingerprint = session.allowed(&p.folder, Access::Read).map(|folder| fingerprint(&folder)).unwrap_or_default();
            let source = build::Source { id: p.entry.id.clone(), folder: p.folder.clone(), version: manifest.version.clone() };
            Some(Wanted { source, name: manifest.name.clone(), fingerprint })
        })
        .collect()
}

/// The editor without plugins: this one when it has none, else the one that started the editors
/// since ([`PLAIN_EDITOR_VAR`]), when it is known.
fn plain_editor() -> Option<PathBuf> {
    if builtin::compiled().is_empty() {
        return std::env::current_exe().ok();
    }
    std::env::var_os(PLAIN_EDITOR_VAR).map(PathBuf::from).filter(|p| p.is_file())
}

/// The program of the editor kept in `folder`.
pub fn program_in(folder: &Path) -> PathBuf {
    folder.join("target").join("release").join(format!("bayleaf{}", std::env::consts::EXE_SUFFIX))
}

/// What a kept editor's stamp says it was built with, sorted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StampFile {
    plugins: Vec<(String, String, String)>,
}

fn stamp_of(wanted: &[Wanted]) -> StampFile {
    let mut plugins: Vec<(String, String, String)> = wanted.iter().map(|w| (w.source.id.clone(), w.source.version.clone(), w.fingerprint.clone())).collect();
    plugins.sort();
    StampFile { plugins }
}

/// Whether the editor kept in `folder` is built and was built with `wanted` as they are now.
fn up_to_date(folder: &Path, wanted: &[Wanted]) -> bool {
    let read = std::fs::read_to_string(folder.join(STAMP_FILE)).ok().and_then(|text| serde_json::from_str::<StampFile>(&text).ok());
    program_in(folder).is_file() && read.is_some_and(|stamp| stamp == stamp_of(wanted))
}

/// Whether the editor running is the one the open project needs, and how to get that one.
pub fn need(session: &Session) -> Need {
    let safe = builtin::safe_start();
    let mut need = Need { safe_start: safe, ..Need::default() };
    if session.project_dir().is_none() {
        return need;
    }
    let wanted = wanted(session);
    let has = builtin::compiled();
    need.reasons = reasons(&wanted, &has, safe);
    for reason in &mut need.reasons {
        if let Some(plugin) = session.plugins.get(&reason.plugin).filter(|_| reason.why == Why::NotUsed) {
            reason.name = plugin.name().to_owned();
            reason.text = format!("This editor has {} built in, and the project does not run it built in.", plugin.name());
        }
    }
    need.needed = !need.reasons.is_empty();
    need.plugins = wanted.iter().map(|w| w.source.id.clone()).collect();
    need.names = wanted.iter().map(|w| w.name.clone()).collect();
    let tools = &session.plugins.rebuild.tools;
    let only_safe = need.reasons.iter().all(|r| r.why == Why::SafeStart);
    if need.needed && only_safe {
        // This editor is the one; it only has to start as usual.
        need.program = std::env::current_exe().ok();
        need.built = true;
        need.crashed = builtin::crashed_last_start();
    } else if wanted.is_empty() {
        need.program = plain_editor();
        need.built = need.program.is_some();
    } else {
        let sources: Vec<build::Source> = wanted.iter().map(|w| w.source.clone()).collect();
        let set = build::set_name(&sources);
        match tools.editors.clone().or_else(build::editors_dir) {
            Some(dir) => {
                let folder = dir.join(&set);
                let program = program_in(&folder);
                need.built = up_to_date(&folder, &wanted);
                need.crashed = builtin::marker_of(&program).is_file();
                need.program = Some(program);
                need.folder = Some(folder);
            }
            None => need.cannot_build = Some("there is no home folder to keep editors in".to_owned()),
        }
        need.set = Some(set);
    }
    if need.cannot_build.is_none() {
        need.cannot_build = match tools.cargo.found() {
            Err(why) => Some(why),
            Ok(()) if tools.engine.is_none() && crate::native_export::engine_source().is_none() => {
                Some("the engine's source is not found (set BAYLEAF_SOURCE_DIR to it), and building the editor needs it".to_owned())
            }
            Ok(()) => None,
        };
    }
    let mut key = fnv(FNV_START, session.project_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default().as_bytes());
    for reason in &need.reasons {
        key = fnv(fnv(key, reason.plugin.as_bytes()), format!("{:?}", reason.why).as_bytes());
    }
    for plugin in &wanted {
        key = fnv(fnv(key, plugin.source.id.as_bytes()), plugin.fingerprint.as_bytes());
    }
    need.key = format!("{key:016x}");
    need
}

/// Takes the running rebuild's answer once it came, saying how it went in the console. True when
/// it changed.
pub fn poll(session: &mut Session) -> bool {
    let Some(running) = &session.plugins.rebuild.running else { return false };
    let seconds = running.started.elapsed().as_secs_f64();
    let ended = match running.answer.try_recv() {
        Ok(ended) => ended,
        Err(mpsc::TryRecvError::Empty) => return false,
        Err(mpsc::TryRecvError::Disconnected) => Ended::Failed { plugin: None, why: "the build stopped without an answer".to_owned(), log: String::new() },
    };
    let names = running.names.clone();
    session.plugins.rebuild.running = None;
    let name_of = |id: &str| names.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone());
    let (last, level, said) = match ended {
        Ended::Built(program) => (
            BuildState::Built { program, seconds, kept: false },
            Level::Info,
            crate::msg!("The editor with the project's plugins is built; restart in it to use them (Project Settings > Modules > Plugins)."),
        ),
        Ended::Cancelled => (BuildState::Cancelled { seconds }, Level::Info, crate::msg!("The editor's rebuild was cancelled.")),
        Ended::Failed { plugin, why, log } => {
            let name = plugin.as_deref().and_then(name_of);
            let said = match &name {
                Some(name) => crate::msg!("The editor did not build: the plugin {name} failed: {why}", name = name, why = why),
                None => crate::msg!("The editor did not build: {why}", why = why),
            };
            (BuildState::Failed { plugin, name, why, log, seconds }, Level::Error, said)
        }
    };
    session.plugins.rebuild.last = last;
    session.say(level, said);
    true
}

/// How the last rebuild went, or how far the one running is.
pub fn state(session: &Session) -> BuildState {
    match &session.plugins.rebuild.running {
        Some(running) => {
            let progress = running.progress.lock().map(|p| p.clone()).unwrap_or_default();
            BuildState::Building {
                done: progress.done,
                total: progress.total,
                doing: progress.doing,
                seconds: running.started.elapsed().as_secs_f64(),
                plugins: running.plugins.clone(),
            }
        }
        None => session.plugins.rebuild.last.clone(),
    }
}

/// Whether a rebuild is running.
pub fn building(session: &Session) -> bool {
    session.plugins.rebuild.running.is_some()
}

/// Why built in cannot be chosen for a plugin here, when it cannot: no Rust (cargo) to build the
/// editor with it, and this editor does not have it built in already.
pub fn builtin_unavailable(session: &Session, id: &str) -> Option<String> {
    if builtin::compiled().iter().any(|s| s.id == id) {
        return None;
    }
    session.plugins.rebuild.tools.cargo.found().err()
}

/// Starts building the editor the project needs, when it needs one and it is not built yet.
/// Returns what it did, as `project.plugins.editorStatus` says it.
pub fn start(session: &mut Session) -> Result<Value, CommandError> {
    poll(session);
    if building(session) {
        return Err(CommandError::Failed("the editor is being built already; project.plugins.editorStatus says how far".to_owned()));
    }
    let need = need(session);
    if !need.needed {
        return Ok(status(session, Some("This editor already is the one the project needs; nothing to build.")));
    }
    if need.built {
        session.plugins.rebuild.last = BuildState::Built { program: need.program.clone().unwrap_or_default(), seconds: 0.0, kept: true };
        return Ok(status(session, Some("The editor the project needs is built already; restart in it (project.plugins.restart).")));
    }
    if need.set.is_none() {
        return Err(CommandError::Failed(
            "the project needs the editor without plugins, and this one does not know where it is: start it yourself with the project".to_owned(),
        ));
    }
    if let Some(why) = &need.cannot_build {
        return Err(CommandError::Failed(format!("the editor cannot be built with the project's plugins: {why}")));
    }
    let Some(folder) = need.folder.clone() else {
        return Err(CommandError::Failed("there is no folder to build the editor in".to_owned()));
    };
    let wanted = wanted(session);
    let mut packages = Vec::new();
    for plugin in &wanted {
        let folder = session.allowed(&plugin.source.folder, Access::Read)?;
        let (package, _) = build::package(&folder).map_err(CommandError::Failed)?;
        packages.push((package, plugin.source.id.clone()));
    }
    let folder = session.allowed(&folder, Access::Write)?;
    let tools = session.plugins.rebuild.tools.clone();
    let engine =
        tools.engine.clone().or_else(crate::native_export::engine_source).ok_or_else(|| CommandError::Said(crate::msg!("the engine's source is not found")))?;
    let jobs = tools.jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)));
    let progress = Arc::new(Mutex::new(Progress::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, answer) = mpsc::channel();
    let (told, stopping) = (Arc::clone(&progress), Arc::clone(&stop));
    let job = Job { jobs, engine, sources: wanted.iter().map(|w| w.source.clone()).collect(), packages, folder, stamp: stamp_of(&wanted) };
    let cargo = Arc::clone(&tools.cargo);
    std::thread::spawn(move || {
        let ended = run(&*cargo, &job, &told, &stopping);
        let _ = tell.send(ended);
    });
    session.plugins.rebuild.running = Some(Running {
        started: Instant::now(),
        progress,
        stop,
        answer,
        plugins: need.plugins.clone(),
        names: wanted.iter().map(|w| (w.source.id.clone(), w.name.clone())).collect(),
    });
    session.say(Level::Info, crate::msg!("Building the editor with the plugins {plugins}…", plugins = need.names.join(", ")));
    Ok(status(session, None))
}

/// One editor to build.
struct Job {
    jobs: usize,
    engine: PathBuf,
    sources: Vec<build::Source>,
    /// Each plugin's package name and id, for saying which failed.
    packages: Vec<(String, String)>,
    folder: PathBuf,
    stamp: StampFile,
}

/// Builds an editor: writes its workspace, runs cargo, and notes what it was built with.
fn run(cargo: &dyn Cargo, job: &Job, progress: &Mutex<Progress>, stop: &AtomicBool) -> Ended {
    let Job { jobs, engine, sources, packages, folder, stamp } = job;
    let (jobs, folder) = (*jobs, folder.as_path());
    let program = match build::prepare_editor(engine, sources, folder) {
        Ok(program) => program,
        Err(why) => return Ended::Failed { plugin: None, why, log: String::new() },
    };
    // A stamp from before no longer holds while this builds.
    let _ = std::fs::remove_file(folder.join(STAMP_FILE));
    let mut heard = Heard::default();
    let result = cargo.build(
        folder,
        jobs,
        &mut |line| {
            if let Some(now) = heard.line(line)
                && let Ok(mut shared) = progress.lock()
            {
                *shared = now;
            }
        },
        stop,
    );
    if stop.load(Ordering::Relaxed) {
        return Ended::Cancelled;
    }
    match result {
        Ok(()) if program.is_file() => match serde_json::to_string_pretty(stamp)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(folder.join(STAMP_FILE), text).map_err(|e| format!("cannot write {}: {e}", folder.join(STAMP_FILE).display())))
        {
            Ok(()) => Ended::Built(program),
            Err(why) => Ended::Failed { plugin: None, why, log: String::new() },
        },
        Ok(()) => Ended::Failed { plugin: None, why: format!("cargo finished, but the editor's program is not at {}", program.display()), log: heard.log() },
        Err(why) => {
            let plugin = heard.failed.iter().find_map(|package| packages.iter().find(|(p, _)| p == package).map(|(_, id)| id.clone()));
            Ended::Failed { plugin, why: heard.first_error.clone().unwrap_or(why), log: heard.log() }
        }
    }
}

/// What cargo's output has said so far.
#[derive(Default)]
pub(super) struct Heard {
    progress: Progress,
    kept: VecDeque<String>,
    /// The packages cargo could not compile.
    pub(super) failed: Vec<String>,
    pub(super) first_error: Option<String>,
}

impl Heard {
    /// Takes one line of cargo's output; the progress when it changed.
    pub(super) fn line(&mut self, line: &str) -> Option<Progress> {
        if let Some((done, total, doing)) = crate::native_export::progress_line(line) {
            self.progress = Progress { done, total, doing };
            return Some(self.progress.clone());
        }
        let text = line.trim();
        self.kept.push_back(line.to_owned());
        if self.kept.len() > KEPT_LINES {
            self.kept.pop_front();
        }
        if let Some(rest) = text.strip_prefix("error: could not compile `") {
            if let Some((package, _)) = rest.split_once('`') {
                self.failed.push(package.to_owned());
            }
        } else if text.starts_with("error") && self.first_error.is_none() {
            let message = text.split_once(": ").map_or(text, |(_, m)| m);
            self.first_error = Some(message.to_owned());
        } else if let Some(name) = text.strip_prefix("Compiling ") {
            self.progress.doing = name.to_owned();
            return Some(self.progress.clone());
        }
        None
    }

    pub(super) fn log(&self) -> String {
        Vec::from(self.kept.clone()).join("\n")
    }
}

/// Stops the running rebuild. False when none runs.
pub fn cancel(session: &mut Session) -> bool {
    match &session.plugins.rebuild.running {
        Some(running) => {
            running.stop.store(true, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// Waits for the running rebuild to end.
fn wait(session: &mut Session) {
    while building(session) {
        if !poll(session) {
            std::thread::sleep(POLL);
        }
    }
}

/// What to do next, in words, for the person or agent reading the status.
fn next(need: &Need, state: &BuildState, restarts: bool) -> String {
    if matches!(state, BuildState::Building { .. }) {
        return "The editor is being built; project.plugins.rebuildCancel stops it.".to_owned();
    }
    if !need.needed {
        return "Nothing to do: this editor is the one the project needs.".to_owned();
    }
    let restart = if restarts {
        "restart in it with project.plugins.restart (the editor asks about unsaved changes first)"
    } else {
        "start that program with the project (only the editor restarts itself)"
    };
    if need.built {
        return format!("The editor the project needs is built: {restart}.");
    }
    if need.set.is_none() {
        return "The project needs the editor without plugins: start it with the project.".to_owned();
    }
    if let Some(why) = &need.cannot_build {
        return format!(
            "The editor cannot be built with the project's plugins here ({why}): until it can, run the plugins isolated (project.plugin.set mode: isolated) or turn them off."
        );
    }
    format!("Rebuild the editor with project.plugins.rebuild (ask the person first: the first build takes many minutes), then {restart}.")
}

/// What `project.plugins.editorStatus` answers.
fn status(session: &mut Session, note: Option<&str>) -> Value {
    poll(session);
    let need = need(session);
    let state = state(session);
    let restarts = session.plugins.rebuild.restarts;
    let restart_needed = need.needed && need.built;
    json!({
        "needed": need.needed,
        "reasons": need.reasons,
        "plugins": need.plugins,
        "set": need.set,
        "folder": need.folder,
        "program": need.program,
        "built": need.built,
        "canBuild": need.cannot_build.is_none(),
        "cannotBuild": need.cannot_build,
        "crashed": need.crashed,
        "safeStart": need.safe_start,
        "build": state,
        "restartNeeded": restart_needed,
        "restarts": restarts,
        "next": next(&need, &state, restarts),
        "note": note,
    })
}

/// The params of a command that takes none.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

fn with_project(session: &Session) -> Result<(), crate::Message> {
    if session.project_dir().is_none() { Err(crate::msg!("open a project first; plugins are a project's")) } else { Ok(()) }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.plugins.editorStatus",
            label: "Editor Build Status",
            menu: "",
            shortcut: "",
            params: "none; returns {needed (the editor running is not the one the project's built-in plugins need), reasons: [{plugin, name, why (notBuiltIn, notUsed, otherVersion, changed, safeStart), text}], plugins, set, folder, program, built (that editor is built and up to date: only a restart is needed), canBuild, cannotBuild (why not, e.g. no Rust), crashed (its last start did not finish), safeStart, build: {state: idle|building|built|failed|cancelled, done, total, doing, seconds, plugin, name, why, log, program, kept}, restartNeeded, restarts (this program restarts itself), next (what to do next)}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: |session, params| {
                let NoParams {} = crate::parse(params)?;
                super::follow(session);
                Ok(status(session, None))
            },
        },
        CommandSpec {
            id: "project.plugins.rebuild",
            label: "Rebuild Editor with Plugins",
            menu: "",
            shortcut: "",
            params: "{wait?: bool}: builds the editor the project's built-in plugins need (kept per set of plugins in ~/.bayleaf/editors, or BAYLEAF_EDITORS_DIR; one built before and up to date is used again with no build), on a thread of its own; wait: true returns only when it is done (for the command line). Needs Rust (cargo) and the engine's source; the first build takes many minutes, so ask the person first. Never restarts: returns project.plugins.editorStatus's answer, whose restartNeeded says a restart (project.plugins.restart) is needed for the plugins to run",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: with_project,
            run: |session, params| {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct P {
                    #[serde(default)]
                    wait: bool,
                }
                let p: P = crate::parse(params)?;
                super::follow(session);
                let started = start(session)?;
                if !p.wait || !building(session) {
                    return Ok(started);
                }
                wait(session);
                match state(session) {
                    BuildState::Failed { plugin, why, .. } => Err(CommandError::Failed(match plugin {
                        Some(plugin) => {
                            format!("the editor did not build: the plugin {plugin} failed: {why}; run it isolated or turn it off (project.plugin.set)")
                        }
                        None => format!("the editor did not build: {why}"),
                    })),
                    BuildState::Cancelled { .. } => Err(CommandError::Failed("the editor's rebuild was cancelled".to_owned())),
                    _ => Ok(status(session, None)),
                }
            },
        },
        CommandSpec {
            id: "project.plugins.rebuildCancel",
            label: "Cancel Editor Rebuild",
            menu: "",
            shortcut: "",
            params: "none: stops the editor's rebuild that is running; the editor keeps running as it is",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: with_project,
            run: |session, params| {
                let NoParams {} = crate::parse(params)?;
                if !cancel(session) {
                    return Err(CommandError::Failed("no rebuild of the editor is running".to_owned()));
                }
                wait(session);
                Ok(status(session, None))
            },
        },
        CommandSpec {
            id: "project.plugins.restart",
            label: "Restart in Editor Build",
            menu: "",
            shortcut: "",
            params: "{safe?: bool}: ends the editor (asking about unsaved changes first) and starts the editor build the project needs with the same scene or project open; safe: true starts it without its built-in plugins. Only the editor restarts itself; refused when that build is not built yet (project.plugins.rebuild) or nothing needs a restart",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: with_project,
            run: restart,
        },
    ]
}

fn restart(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        safe: bool,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    if session.is_playing() {
        return Err(CommandError::Said(crate::msg!("stop play mode first")));
    }
    let need = need(session);
    let program = match (&need.program, need.built) {
        (Some(program), true) if need.needed || p.safe => program.clone(),
        _ if !need.needed && !p.safe => {
            return Err(CommandError::Failed("nothing needs a restart: this editor is the one the project needs".to_owned()));
        }
        (None, _) => return Err(CommandError::Failed("the editor the project needs is not known here: start it yourself with the project".to_owned())),
        (Some(_), _) => return Err(CommandError::Failed("the editor the project needs is not built yet: build it first (project.plugins.rebuild)".to_owned())),
    };
    let open = session.scene_path().map(Path::to_path_buf).or_else(|| session.project_dir().and_then(crate::project_cmds::project_file_in));
    if !session.plugins.rebuild.restarts {
        return Err(CommandError::Failed(format!(
            "only the editor restarts itself: start {}{} yourself",
            program.display(),
            open.as_ref().map(|o| format!(" {}", o.display())).unwrap_or_default()
        )));
    }
    let restart = Restart { program, open, safe: p.safe };
    session.plugins.rebuild.restart = Some(restart.clone());
    Ok(
        json!({"restarting": true, "program": restart.program, "open": restart.open, "safe": restart.safe, "note": "The editor ends, asking about unsaved changes first, and starts again in that build with this project open."}),
    )
}

#[cfg(test)]
#[path = "rebuild_tests.rs"]
mod tests;

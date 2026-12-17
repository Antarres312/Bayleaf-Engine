//! Native mode for exported games: the game's Rust scripts are built into its own player, so they
//! run as machine code with no sandbox. The export writes a small Cargo workspace (a player crate
//! that calls `bayleaf_player::run` with the scripts, and copies of the project's script crates)
//! and builds it with the engine's source, so this needs that source and Rust (cargo).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item, Table, value};

/// The engine's source folder (with `apps/bayleaf-player`): `BAYLEAF_SOURCE_DIR`, else the one this
/// program was built from.
pub fn engine_source() -> Option<PathBuf> {
    let has_player = |dir: &Path| dir.join("apps").join("bayleaf-player").join("Cargo.toml").is_file();
    if let Some(dir) = std::env::var_os("BAYLEAF_SOURCE_DIR").map(PathBuf::from).filter(|d| has_player(d)) {
        return Some(dir);
    }
    // No canonical form: Cargo does not take `\\?\` paths.
    let built_with = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?.to_path_buf();
    has_player(&built_with).then_some(built_with)
}

/// Whether Rust (cargo) runs here; asked once.
pub fn cargo_found() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| Command::new(cargo()).arg("--version").output().is_ok_and(|o| o.status.success()))
}

fn cargo() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// A Rust script built into the game: the module it stands for, relative to the project
/// (`scripts/mover.wasm`), and its crate's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeSource {
    pub module: String,
    pub crate_dir: PathBuf,
}

/// The Rust scripts among the game's `files` (relative to `project`): each `.wasm` module with its
/// crate beside it (`scripts/mover.wasm` and `scripts/mover/Cargo.toml`).
pub fn sources(project: &Path, files: &[PathBuf]) -> Vec<NativeSource> {
    files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "wasm"))
        .filter_map(|f| {
            let crate_dir = project.join(f).with_extension("");
            crate_dir.join("Cargo.toml").is_file().then(|| NativeSource { module: f.to_string_lossy().replace('\\', "/"), crate_dir })
        })
        .collect()
}

/// A native player ready to build: its Cargo workspace, and where the built program goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBuild {
    /// The generated workspace (its build output goes in `target` inside it, kept for next time).
    pub folder: PathBuf,
    /// The game's program, written when the build succeeds.
    pub program: PathBuf,
}

/// The player crate's binary.
const BINARY: &str = "game";

/// What a native player has built in: the game's Rust scripts and its plugins (`crate::plugins`).
#[derive(Clone, Copy, Debug, Default)]
pub struct BuiltIn<'a> {
    pub scripts: &'a [NativeSource],
    pub plugins: &'a [crate::plugins::build::Source],
}

/// Writes the workspace that builds `program` with `code` built in (the scripts and plugins), and the game's pack `game`
/// in it, in `folder` (made if needed; its earlier build output is kept, so building again is quicker).
pub fn prepare(engine: &Path, project: &Path, code: BuiltIn<'_>, modules: &[&str], folder: &Path, program: &Path, game: &[u8]) -> Result<NativeBuild, String> {
    let BuiltIn { scripts, plugins } = code;
    let fail = |what: &Path, e: std::io::Error| format!("cannot write {}: {e}", what.display());
    std::fs::create_dir_all(folder.join("player").join("src")).map_err(|e| fail(folder, e))?;
    let copies = folder.join("scripts");
    if copies.exists() {
        std::fs::remove_dir_all(&copies).map_err(|e| fail(&copies, e))?;
    }
    let mut names = Vec::new();
    for script in scripts {
        let name = package_name(&script.crate_dir)?;
        if names.contains(&name) {
            return Err(format!("two Rust scripts are both named {name}; rename one of their crates"));
        }
        copy_crate(&script.crate_dir, &copies.join(&name))?;
        names.push(name);
    }
    let root = folder.join("Cargo.toml");
    std::fs::write(&root, workspace_manifest(engine, project, &names)?).map_err(|e| fail(&root, e))?;
    // The engine's versions of every dependency, so the player builds as the engine does.
    let lock = engine.join("Cargo.lock");
    if lock.is_file() {
        std::fs::copy(&lock, folder.join("Cargo.lock")).map_err(|e| fail(&folder.join("Cargo.lock"), e))?;
    }
    let player = folder.join("player").join("Cargo.toml");
    let mut manifest = player_manifest(engine, &names, modules);
    if !plugins.is_empty() {
        // The game's plugins, built in and registered before it starts.
        let path = engine.join("crates").join("engine").to_string_lossy().replace('\\', "/");
        manifest.push_str(&format!("bayleaf-engine = {{ path = \"{path}\", default-features = false }}\n"));
        manifest.push_str(&crate::plugins::build::dependency_lines(plugins)?);
    }
    std::fs::write(&player, manifest).map_err(|e| fail(&player, e))?;
    let main = folder.join("player").join("src").join("main.rs");
    std::fs::write(&main, player_main(scripts, &names, plugins)).map_err(|e| fail(&main, e))?;
    // The game's files, built into the program (main.rs includes them).
    let pack = folder.join(crate::pack::PACK_FILE);
    std::fs::write(&pack, game).map_err(|e| fail(&pack, e))?;
    Ok(NativeBuild { folder: folder.to_path_buf(), program: program.to_path_buf() })
}

/// How far a native build has got: the parts of the build done and in all (0 until cargo has
/// counted them), and what it works on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub doing: String,
}

/// Lines of cargo's output kept to say why a build failed.
const KEPT_LINES: usize = 40;

/// Builds the player and writes it as the game's program. Runs cargo: minutes the first time.
pub fn build(plan: &NativeBuild) -> Result<(), String> {
    build_reporting(plan, &mut |_| {})
}

/// [`build`], telling `report` how far it has got as cargo goes.
pub fn build_reporting(plan: &NativeBuild, report: &mut dyn FnMut(&Progress)) -> Result<(), String> {
    let built = compile(plan, report, &std::sync::atomic::AtomicBool::new(false))?;
    std::fs::copy(&built, &plan.program).map_err(|e| format!("cannot write {}: {e}", plan.program.display()))?;
    Ok(())
}

/// What cargo's output says, as it comes.
enum Heard {
    Progress(Progress),
    /// A line kept to say why a build failed.
    Line(String),
}

/// How often a build looks whether it was asked to stop.
const STOP_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// Builds the player, telling `report` how far it has got, and returns the program built (in the
/// workspace's `target`), leaving the game's program unwritten. Stops cargo, and says so, once
/// `stop` is set: on Windows cargo's own compilers stop with it; elsewhere one may finish the part
/// it is on.
pub fn compile(plan: &NativeBuild, report: &mut dyn FnMut(&Progress), stop: &std::sync::atomic::AtomicBool) -> Result<PathBuf, String> {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    // Half the processors, so the computer stays usable meanwhile.
    let jobs = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1));
    let mut child = Command::new(cargo())
        .args(["build", "--release", "--manifest-path"])
        .arg(plan.folder.join("Cargo.toml"))
        .args(["-p", "bayleaf-native-player", "-j", &jobs.to_string()])
        .env("CARGO_TARGET_DIR", plan.folder.join("target"))
        // Cargo's progress line also when its output is not a terminal, wide enough to read.
        .env("CARGO_TERM_PROGRESS_WHEN", "always")
        .env("CARGO_TERM_PROGRESS_WIDTH", "200")
        .env("CARGO_TERM_COLOR", "never")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("building the native player needs Rust (cargo): {e}"))?;
    // Cargo's output is read on a thread of its own, so a stop is seen while cargo says nothing.
    let (tell, heard) = std::sync::mpsc::channel();
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut progress = Progress::default();
            let (mut line, mut chunk) = (Vec::new(), [0u8; 4096]);
            while let Ok(read) = stderr.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                for &byte in &chunk[..read] {
                    // The progress line is redrawn after a carriage return; other lines end with a newline.
                    if byte != b'\r' && byte != b'\n' {
                        line.push(byte);
                        continue;
                    }
                    let text = String::from_utf8_lossy(&line).into_owned();
                    line.clear();
                    let mut said = Vec::new();
                    if let Some((done, total, doing)) = progress_line(&text) {
                        progress = Progress { done, total, doing };
                        said.push(Heard::Progress(progress.clone()));
                    } else if !text.trim().is_empty() {
                        if let Some(name) = text.trim_start().strip_prefix("Compiling ") {
                            progress.doing = name.to_owned();
                            said.push(Heard::Progress(progress.clone()));
                        }
                        said.push(Heard::Line(text));
                    }
                    for one in said {
                        if tell.send(one).is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
    let mut kept: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut take = |one: Heard, report: &mut dyn FnMut(&Progress)| match one {
        Heard::Progress(progress) => report(&progress),
        Heard::Line(text) => {
            kept.push_back(text);
            if kept.len() > KEPT_LINES {
                kept.pop_front();
            }
        }
    };
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            child.kill().ok();
            child.wait().ok();
            return Err(STOPPED.to_owned());
        }
        match heard.recv_timeout(STOP_POLL) {
            Ok(one) => take(one, report),
            // Cargo closed its output (it is done) or said nothing for a moment.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break child.wait(),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait().transpose() {
                    // What it said last, before the reader saw the end.
                    while let Ok(one) = heard.recv_timeout(STOP_POLL) {
                        take(one, report);
                    }
                    break status;
                }
            }
        }
    };
    let status = status.map_err(|e| format!("the native player's build did not finish: {e}"))?;
    if !status.success() {
        return Err(format!("the native player did not build:\n{}", Vec::from(kept).join("\n")));
    }
    Ok(plan.folder.join("target").join("release").join(format!("{BINARY}{}", std::env::consts::EXE_SUFFIX)))
}

/// What [`compile`] answers when it was stopped.
const STOPPED: &str = "the build was stopped";

/// Reads cargo's progress line, `Building [=====>    ] 67/290: serde, syn(build)`: the parts done,
/// in all, and what it works on.
pub fn progress_line(line: &str) -> Option<(usize, usize, String)> {
    let rest = line.trim_start().strip_prefix("Building [")?;
    let (_, rest) = rest.split_once("] ")?;
    let (count, doing) = rest.split_once(':').map_or((rest, ""), |(count, doing)| (count, doing.trim()));
    let (done, total) = count.trim().split_once('/')?;
    Some((done.parse().ok()?, total.parse().ok()?, doing.to_owned()))
}

fn package_name(crate_dir: &Path) -> Result<String, String> {
    let manifest = crate_dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    let doc: DocumentMut = text.parse().map_err(|e| format!("{} does not read: {e}", manifest.display()))?;
    doc.get("package").and_then(|p| p.get("name")).and_then(Item::as_str).map(str::to_owned).ok_or_else(|| format!("{} names no package", manifest.display()))
}

/// Copies a script crate (its manifest and sources, not its build output) to `to`, with a manifest
/// fit to join the native player's workspace: a plain library, the workspace's SDK, no workspace or
/// profiles of its own, and paths that still lead where they did.
fn copy_crate(from: &Path, to: &Path) -> Result<(), String> {
    copy_tree(from, to)?;
    let manifest = from.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("{} does not read: {e}", manifest.display()))?;
    doc.remove("workspace");
    doc.remove("profile");
    if let Some(lib) = doc.get_mut("lib").and_then(Item::as_table_like_mut) {
        lib.remove("crate-type");
    }
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(deps) = doc.get_mut(section).and_then(Item::as_table_like_mut) else { continue };
        for (name, dep) in deps.iter_mut() {
            if name.get() == "bayleaf-script-sdk" {
                let mut inherited = toml_edit::InlineTable::new();
                inherited.insert("workspace", true.into());
                *dep = value(inherited);
            } else if let Some(table) = dep.as_table_like_mut()
                && let Some(path) = table.get("path").and_then(Item::as_str)
                && Path::new(path).is_relative()
            {
                let absolute = from.join(path).to_string_lossy().replace('\\', "/");
                table.insert("path", value(absolute));
            }
        }
    }
    let target = to.join("Cargo.toml");
    std::fs::write(&target, doc.to_string()).map_err(|e| format!("cannot write {}: {e}", target.display()))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("cannot make {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?.flatten() {
        let name = entry.file_name();
        let skip = name.to_string_lossy().starts_with('.') || name == "target";
        let path = entry.path();
        if skip {
            continue;
        }
        if path.is_dir() {
            copy_tree(&path, &to.join(&name))?;
        } else {
            std::fs::copy(&path, to.join(&name)).map_err(|e| format!("cannot copy {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// The workspace: the player and the scripts (`scripts`, their crate names); the project's shared script settings; the SDK from
/// the engine; the engine's patches (which Cargo takes only from the workspace being built) and
/// release profile.
fn workspace_manifest(engine: &Path, project: &Path, scripts: &[String]) -> Result<String, String> {
    let read = |path: &Path| -> Result<DocumentMut, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        text.parse().map_err(|e| format!("{} does not read: {e}", path.display()))
    };
    let engine_doc = read(&engine.join("Cargo.toml"))?;
    let project_manifest = project.join(crate::code_scripts::WORKSPACE_MANIFEST);
    let project_doc = if project_manifest.is_file() { Some(read(&project_manifest)?) } else { None };
    let shared = |key: &str| project_doc.as_ref().and_then(|d| d.get("workspace")).and_then(|w| w.get(key)).and_then(Item::as_table).cloned();

    let mut doc = DocumentMut::new();
    doc.decor_mut().set_prefix("# Builds a game's player with its Rust scripts in (native mode). Written by the export; do not edit.\n");
    let mut workspace = Table::new();
    workspace.insert("resolver", value("3"));
    let mut members = toml_edit::Array::new();
    members.push("player");
    // Each script by name: a pattern for a folder that is not there (a game with no Rust scripts)
    // stops Cargo.
    for name in scripts {
        members.push(format!("scripts/{name}"));
    }
    workspace.insert("members", value(members));
    if let Some(package) = shared("package") {
        workspace.insert("package", Item::Table(package));
    }
    let mut dependencies = shared("dependencies").unwrap_or_default();
    let mut sdk = toml_edit::InlineTable::new();
    sdk.insert("path", engine.join("crates").join("script-sdk").to_string_lossy().replace('\\', "/").into());
    dependencies.insert("bayleaf-script-sdk", value(sdk));
    workspace.insert("dependencies", Item::Table(dependencies));
    doc.insert("workspace", Item::Table(workspace));
    if let Some(patch) = engine_doc.get("patch") {
        doc.insert("patch", patch.clone());
    }
    if let Some(release) = engine_doc.get("profile").and_then(|p| p.get("release")) {
        let mut profile = Table::new();
        profile.set_implicit(true);
        profile.insert("release", release.clone());
        doc.insert("profile", Item::Table(profile));
    }
    Ok(doc.to_string())
}

/// The native player's build script when it has an icon: it links `icon.res` beside it.
const ICON_BUILD: &str = "//! Links the game's icon into the program. Written by the export; do not edit.

fn main() {
    println!(\"cargo:rerun-if-changed=icon.res\");
    let msvc = std::env::var(\"CARGO_CFG_TARGET_ENV\").is_ok_and(|env| env == \"msvc\");
    if let (true, Ok(dir)) = (msvc, std::env::var(\"CARGO_MANIFEST_DIR\")) {
        println!(\"cargo:rustc-link-arg-bins={}\", std::path::Path::new(&dir).join(\"icon.res\").display());
    }
}
";

/// Gives the player [`prepare`] wrote in `folder` the Windows program icon `icon`
/// (`bayleaf_core::program_icon::icon_data`), or none.
pub fn set_icon(folder: &Path, icon: Option<&[u8]>) -> Result<(), String> {
    let fail = |what: &Path, e: std::io::Error| format!("cannot write {}: {e}", what.display());
    let (resource, script) = (folder.join("player").join("icon.res"), folder.join("player").join("build.rs"));
    match icon {
        Some(icon) => {
            std::fs::write(&resource, bayleaf_core::program_icon::resource_file(icon)).map_err(|e| fail(&resource, e))?;
            std::fs::write(&script, ICON_BUILD).map_err(|e| fail(&script, e))
        }
        None => {
            for stale in [&resource, &script] {
                if stale.exists() {
                    std::fs::remove_file(stale).map_err(|e| fail(stale, e))?;
                }
            }
            Ok(())
        }
    }
}

/// The player's cargo features for the modules `modules` (ids): the 2D modules come with 2D Drawing.
pub fn player_features(modules: &[&str]) -> Vec<&'static str> {
    const FEATURES: [(&str, &str); 13] = [
        ("render3d", "render3d"),
        ("render2d", "render2d"),
        ("lights2d", "render2d"),
        ("tilemap", "render2d"),
        ("animation2d", "render2d"),
        ("physics", "physics"),
        ("physics2d", "physics2d"),
        ("gameplay", "gameplay"),
        ("audio", "audio"),
        ("streaming", "streaming"),
        ("navigation", "navigation"),
        ("terrain", "terrain"),
        ("splines", "splines"),
    ];
    let mut features: Vec<&'static str> = FEATURES.iter().filter(|(id, _)| modules.contains(id)).map(|(_, feature)| *feature).collect();
    features.dedup();
    features
}

fn player_manifest(engine: &Path, names: &[String], modules: &[&str]) -> String {
    let path = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let features: Vec<String> = player_features(modules).iter().map(|f| format!("\"{f}\"")).collect();
    let mut text = format!(
        "[package]\nname = \"bayleaf-native-player\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[[bin]]\nname = \"{BINARY}\"\npath = \"src/main.rs\"\n\n[dependencies]\nbayleaf-player = {{ path = \"{}\", default-features = false, features = [{}] }}\n",
        path(engine.join("apps").join("bayleaf-player")),
        features.join(", ")
    );
    for (i, name) in names.iter().enumerate() {
        text.push_str(&format!("script_{i} = {{ path = \"../scripts/{name}\", package = \"{name}\" }}\n"));
    }
    text
}

fn player_main(scripts: &[NativeSource], names: &[String], plugins: &[crate::plugins::build::Source]) -> String {
    let entries: String = scripts
        .iter()
        .zip(names)
        .enumerate()
        .map(|(i, (script, name))| format!("        // {name}\n        (PathBuf::from({:?}), script_{i}::bayleaf_native()),\n", script.module))
        .collect();
    let pack = crate::pack::PACK_FILE;
    let plugins = if plugins.is_empty() { String::new() } else { crate::plugins::build::registration(plugins) };
    format!(
        "//! The game's player with its Rust scripts and its files built in (native mode). Written by the export; do not edit.\n\nuse std::path::PathBuf;\n\n/// The game's files (`game.pack`, in the workspace).\nstatic GAME: &[u8] = include_bytes!(\"../../{pack}\");\n\nfn main() -> std::process::ExitCode {{\n{plugins}    let natives = vec![\n{entries}    ];\n    match bayleaf_player::run_game(natives, Some(GAME)) {{\n        Ok(()) => std::process::ExitCode::SUCCESS,\n        Err(error) => {{\n            eprintln!(\"{{error:#}}\");\n            std::process::ExitCode::FAILURE\n        }}\n    }}\n}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::progress_line;

    #[test]
    fn cargo_progress_lines_give_the_parts_done_in_all_and_what_is_built() {
        let (done, total, doing) = progress_line("    Building [>                           ] 1/16: proc-macro2(build.rs), unicode-ident   ").unwrap();
        assert_eq!((done, total), (1, 16));
        assert_eq!(doing, "proc-macro2(build.rs), unicode-ident");
        assert_eq!(progress_line("    Building [=====>      ] 290/290").map(|p| (p.0, p.1)), Some((290, 290)), "the last line names nothing");
        for other in ["   Compiling serde v1.0.0", "    Finished `release` profile", "Building [oops"] {
            assert!(progress_line(other).is_none(), "{other}");
        }
    }
}

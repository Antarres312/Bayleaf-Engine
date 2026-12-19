//! Game export (`project.export`): the open project as a game people run without the editor. The
//! folder holds the player program under the game's name and, beside it, `game.pack`: the project's
//! scenes, assets and scripts in one file (`crate::pack`), which native mode builds into the program.
//! Visual scripts are compiled now, so the game starts without compiling them; Rust script sources,
//! build output and saved values stay behind.
//!
//! `project.export.check` tells, without writing anything, whether the project can be exported for
//! a platform with its scripts run in a mode, and why not. Today a game is exported for the system
//! the editor runs on, with its scripts interpreted, and with the player program as it was built
//! (with every module the apps turn on); other systems, the other script modes and leaving unused
//! modules out are still to come, and the check says so.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, not_playing, parse};

/// The folder beside the player program the game's pack is read into (in memory), and where its saved
/// values are written.
pub const GAME_FOLDER: &str = "game";

/// File extensions a game uses: projects, scenes, prefabs, materials, scripts, input maps, models,
/// interfaces, animation states, behaviour trees, timelines, tile sets, baked light, enums, navigation, terrain height maps,
/// game text, fonts, images and sounds. Other files stay behind. Fonts take their baked atlases along.
const GAME_EXTENSIONS: &[&str] = &[
    crate::project_cmds::PROJECT_EXTENSION,
    bayleaf_scene::doc::EXTENSION,
    crate::prefab_cmds::PREFAB_EXTENSION,
    "bmaterial",
    bayleaf_script::VISUAL_EXTENSION,
    "wasm",
    crate::input_cmds::INPUT_EXTENSION,
    bayleaf_scene::lighting::EXTENSION,
    bayleaf_scene::post::EXTENSION,
    bayleaf_render::assets::picture::EXTENSION,
    bayleaf_scene::data::SHAPE_EXTENSION,
    bayleaf_scene::data::DATA_EXTENSION,
    "glb",
    "gltf",
    "bin",
    "obj",
    "mtl",
    "fbx",
    bayleaf_render::assets::import::SETTINGS_EXTENSION,
    bayleaf_interface::LAYOUT_EXTENSION,
    bayleaf_interface::STYLE_EXTENSION,
    "banim",
    "bbehaviour",
    bayleaf_scene::timeline::EXTENSION,
    bayleaf_scene::tiles::EXTENSION,
    bayleaf_scene::baked::EXTENSION,
    bayleaf_scene::enums::EXTENSION,
    "bnav",
    bayleaf_scene::terrain::EXTENSION,
    bayleaf_scene::text::TEXT_EXTENSION,
    "ttf",
    "otf",
];

/// Folders whose files a game does not need: build output, saved values and version control.
const SKIPPED_FOLDERS: &[&str] = &["target", "saves", "node_modules"];

/// Most files one export copies.
const MAX_FILES: usize = 100_000;

/// Export needs an open project, outside play mode.
fn exportable(session: &Session) -> Result<(), crate::Message> {
    not_playing(session)?;
    if session.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first")) }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.export",
            label: "Export Game…",
            menu: "File/Export Game…",
            shortcut: "",
            params: "{folder, platform?, mode?, player?, build?: bool}: writes the open project as a game into a new folder named after it inside folder: the player program under the game's name, and its scenes, assets and scripts in one file, game.pack, beside it (visual scripts compiled; Rust sources, build output and saved values left out; in native mode the pack is built into the program). platform is windows, linux, mac or web (default: this computer's); mode is how scripts run: interpreted, compiled or native (default: the project's choice for the platform); player is the program built on another system, or for the web the folder of the web player (default: the one cargo xtask web-player built). For the web the folder holds index.html, the web player and game.pack (the game's files in one file) instead; plugins run there as in the editor: isolated ones from game.pack, built-in ones compiled into a web player of the game's own, kept per set of plugins, which build: true builds when it is not built yet (many minutes the first time; ask the person first, as project.export.check's webPlayer says whether it is needed and why); NOTICE.txt lists the plugins' licences. The game starts with Project Settings' game.startScene (else the main scene) and takes along the scenes game.scenes lists (else every scene). Refused, with the reasons, when project.export.check finds an error; returns {path, program, files, compiled, skipped, bytes, warnings} (bytes: the size of the game's folder; warnings: what the check warned of, as its findings, such as files named outside the project, which the game does not have), and for the web plugins: {isolated, builtin, player: {folder, built (built by this export), kept (used as it was kept)}}",
            prompt: Prompt::Dialog,
            mutates: Mutates::No,
            enabled: exportable,
            run: export_command,
        },
        CommandSpec {
            id: "project.export.pack",
            label: "Export One Pack…",
            menu: "",
            shortcut: "",
            params: "{pack, folder, platform?, mode?}: writes one content pack of the open project alone, as project.export writes it for that platform and mode (same defaults), to folder/<pack>.pack, replacing a file there: a pack installed after the game (extra content, in the game's packs folder beside its program), or an update that replaces only that pack (raise its version first, pack.version: a game refuses a pack older than the one it was exported with, or of that version with other contents). A shared pack (pack.sharedFiles) is exported by its name. Not for Base, which goes with the game, nor for the web, whose games do not look for packs added later; refused while pack.check finds an error. folder must be inside the write roots and outside the project. Returns {path, name, version, hash, bytes, files, scenes, buildsOn, shared, replaced}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: exportable,
            run: export_pack_command,
        },
        CommandSpec {
            id: "project.export.check",
            label: "Check Export",
            menu: "",
            shortcut: "",
            params: "{platform?, mode?, player?}: whether the open project can be exported for platform with its scripts run in mode (defaults as for project.export), without writing anything; returns {platform, mode, ready, findings: [{severity: error|warning|note, message, file?, fix?: {command, params} (a command that mends it: a file named outside the project, which the game would not have, is copied in by project.files.bringIn)}], scripts: [{path, kind, runs, note}], files, startScene, scenes: [{path, included, start}] (every scene of the project; Project Settings game.startScene and game.scenes choose them), and for the web webPlayer: {isolated, builtin, names, built, needed (the web player with the built-in plugins must be built first: project.export with build: true, after asking the person), reasons, set, folder, player, cannotBuild}}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: exportable,
            run: check_command,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportParams {
    folder: PathBuf,
    #[serde(default)]
    platform: Option<Platform>,
    #[serde(default)]
    mode: Option<ScriptMode>,
    #[serde(default)]
    player: Option<PathBuf>,
    /// Native mode: wait for the game's player to build (the default), or return when the build
    /// is ready to run (`build` in the result), for a program that builds it in the background.
    #[serde(default = "yes")]
    wait: bool,
    /// For the web: build the game's web player with its built-in plugins when it is not built
    /// yet. Never without it: the first build takes many minutes, so the person is asked first.
    #[serde(default)]
    build: bool,
}

fn yes() -> bool {
    true
}

/// The game's name as a file name: letters, digits, spaces, `-` and `_`; anything else becomes `_`.
fn file_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' }).collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() { "Game".to_owned() } else { cleaned }
}

/// Whether a folder of the project is one a game leaves behind: hidden, build output, saved values,
/// or a Rust script's crate (its built module sits beside it).
pub(crate) fn skipped_folder(dir: &Path) -> bool {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.starts_with('.') || SKIPPED_FOLDERS.contains(&name.as_str()) || dir.join("Cargo.toml").is_file()
}

/// Whether the game uses a file of this extension.
fn game_file(path: &Path) -> bool {
    let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    GAME_EXTENSIONS.contains(&extension.as_str())
        || bayleaf_scene::components::SOUND_EXTENSIONS.contains(&extension.as_str())
        || bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&extension.as_str())
}

/// Every file under `dir` a game may use, and the ones it leaves behind, relative to `dir`.
fn gather(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), CommandError> {
    let (mut used, mut left) = (Vec::new(), Vec::new());
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder).map_err(|e| CommandError::Said(crate::msg!("cannot read {folder}: {e}", folder = folder.display(), e = e)))?;
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            let relative = path.strip_prefix(dir).map(Path::to_path_buf).unwrap_or_default();
            // A link to a folder is left behind, as the pack stamp and the text walk leave it: it may
            // lead outside the project, or back up and round.
            if path.is_dir() && std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
                left.push(relative);
            } else if path.is_dir() {
                if skipped_folder(&path) {
                    left.push(relative);
                } else {
                    pending.push(path);
                }
            } else if game_file(&path) {
                used.push(relative);
            } else {
                left.push(relative);
            }
            if used.len() > MAX_FILES {
                return Err(CommandError::Said(crate::msg!("the project has more than {max_files} files to export", max_files = MAX_FILES)));
            }
        }
    }
    used.sort();
    left.sort();
    Ok((used, left))
}

/// The scenes a game takes along, as Project Settings choose them.
struct SceneChoice {
    /// The scene the game starts with, relative to the project folder; empty when the project names none.
    start: String,
    /// The scenes it takes along; `None` for every one.
    included: Option<Vec<String>>,
}

/// What the open project's settings choose: the start scene (else its main scene) and the scenes to
/// take along.
fn scene_choice(project: &Path) -> SceneChoice {
    let file = crate::project_cmds::project_file_in(project).and_then(|f| crate::project_cmds::ProjectFile::read(&f).ok());
    let Some(file) = file else { return SceneChoice { start: String::new(), included: None } };
    let game = file.settings.game;
    let start = if game.start_scene.is_empty() { file.main_scene } else { game.start_scene };
    SceneChoice { start, included: game.scenes }
}

/// A path relative to the project, with `/` between its parts.
fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// One scene of the project and whether the game takes it along.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneEntry {
    /// Relative to the project folder.
    pub path: String,
    pub included: bool,
    /// The game starts with it.
    pub start: bool,
}

/// The files a game takes along and the ones it leaves behind (scenes left out among them), and
/// every scene of the project with whether it goes.
struct GameFiles {
    used: Vec<PathBuf>,
    left: Vec<PathBuf>,
    scenes: Vec<SceneEntry>,
}

fn game_files(project: &Path, choice: &SceneChoice) -> Result<GameFiles, CommandError> {
    let (all, mut left) = gather(project)?;
    let mut used = Vec::with_capacity(all.len());
    let mut scenes = Vec::new();
    for path in all {
        if path.extension().is_some_and(|e| e == bayleaf_scene::doc::EXTENSION) {
            let shown = slashed(&path);
            let start = shown == choice.start;
            let included = start || choice.included.as_ref().is_none_or(|list| list.contains(&shown));
            scenes.push(SceneEntry { path: shown, included, start });
            if !included {
                left.push(path);
                continue;
            }
        }
        used.push(path);
    }
    scenes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(GameFiles { used, left, scenes })
}

/// What the game of the project in `project` takes along (relative to the project folder, with `/`),
/// the scene it starts with, and the scenes it takes along.
pub(crate) fn taken_along(project: &Path) -> Result<(std::collections::BTreeSet<String>, String, Vec<SceneEntry>), CommandError> {
    let choice = scene_choice(project);
    let files = game_files(project, &choice)?;
    Ok((files.used.iter().map(|p| slashed(p)).collect(), choice.start, files.scenes))
}

/// The `.bscene` paths a JSON file of the game names anywhere in it.
fn named_scenes(path: &Path) -> Vec<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::String(s) if s.ends_with(&format!(".{}", bayleaf_scene::doc::EXTENSION)) => found.push(s.replace('\\', "/")),
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            Value::Object(fields) => fields.values().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    if let Some(value) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        walk(&value, &mut found);
    }
    found
}

fn export_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let job = prepare(session, params)?;
    let finished = run(&job, &mut |_| {}, &AtomicBool::new(false))?;
    finished.tell(session);
    Ok(finished.result)
}

/// An export checked and ready to write: what it reads and writes, chosen and allowed while the
/// session was at hand, so [`run`] needs no session and can go on another thread. `project.export`
/// makes one and runs it at once; a program that stays in use meanwhile makes one with [`prepare`],
/// runs it in the background, shows its [`Progress`] and can stop it.
#[derive(Clone, Debug)]
pub struct Job {
    /// The game's name, as a file name.
    name: String,
    project: PathBuf,
    /// The game's own folder, which the export makes.
    out: PathBuf,
    platform: Platform,
    mode: ScriptMode,
    target: Target,
    /// Native mode: build the player now, else leave it to build (`build` in the result).
    wait: bool,
    /// What the check warned of, given again in the result (`warnings`).
    warnings: Vec<Finding>,
}

impl Job {
    /// The game's own folder, which the export makes.
    pub fn folder(&self) -> &Path {
        &self.out
    }
}

/// What the game's program comes from.
#[derive(Clone, Debug)]
enum Target {
    /// A player program, copied; on Windows with the game's icon (`icon`, an image) written in.
    Player { program: PathBuf, icon: Option<PathBuf> },
    /// A player built with the game's Rust scripts in, in the workspace `folder`, from the engine's
    /// source in `engine`, with the `modules` the project uses and the game's icon (an image).
    Native { engine: PathBuf, folder: PathBuf, icon: Option<PathBuf>, modules: Vec<&'static str>, plugins: Vec<crate::plugins::build::Source> },
    /// The web player, from its folder, and what the game does with its plugins: the isolated ones
    /// go in its pack, the built-in ones are in a web player of its own (`player`), built first
    /// when it is not built yet.
    Web { player: PathBuf, plugins: crate::plugins::web::WebPlan },
}

/// Checks an export as `project.export` takes its params and settles what it reads and writes,
/// writing nothing: refused as the command is, when the check finds an error or a path is not
/// allowed. [`run`] then writes it.
pub fn prepare(session: &Session, params: &Value) -> Result<Job, CommandError> {
    exportable(session).map_err(CommandError::Said)?;
    let p: ExportParams = parse(params)?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let project = session.allowed(&project, Access::Read)?;
    let name = crate::project_cmds::project_file_in(&project)
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "Game".to_owned());
    let name = file_name(&name);

    // Nothing is written unless the check finds no error.
    let platform = p.platform.unwrap_or_else(Platform::current);
    let mode = p.mode.unwrap_or_else(|| chosen_mode(session, platform));
    let report = check(session, platform, mode, p.player.as_deref())?;
    if !report.ready {
        let errors: Vec<&str> = report.findings.iter().filter(|f| f.severity == Severity::Error).map(|f| f.message.as_str()).collect();
        return Err(CommandError::Said(crate::msg!("the game cannot be exported yet: {errors}", errors = errors.join(" "))));
    }
    let player = if mode == ScriptMode::Native || platform == Platform::Web { None } else { Some(player_program(session, p.player.as_deref())?) };

    let out = session.allowed(&p.folder.join(&name), Access::Write)?;
    if out.starts_with(&project) {
        return Err(CommandError::Said(crate::msg!("export the game outside its project folder")));
    }
    if out.exists() && std::fs::read_dir(&out).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(CommandError::Said(crate::msg!("{out} already exists and is not empty; pick another folder", out = out.display())));
    }

    let target = match player {
        Some(program) => Target::Player { program, icon: game_icon_path(session, &project) },
        None if platform == Platform::Web => {
            let plugins = crate::plugins::web::plan(session, p.build)?;
            let player = match &plugins.build {
                // The game's own web player, with its built-in plugins.
                Some(build) => build.player(),
                None => {
                    let folder = crate::web_export::player_folder(p.player.as_deref()).ok_or_else(|| CommandError::Failed(WEB_PLAYER_MISSING.to_owned()))?;
                    session.allowed(&folder, Access::Read)?
                }
            };
            Target::Web { player, plugins }
        }
        None => {
            let engine = crate::native_export::engine_source().ok_or_else(|| CommandError::Said(crate::msg!("the engine's source is not found")))?;
            let folder = session.allowed(&project.join(".build").join("native").join(platform.code()), Access::Write)?;
            // The project's plugins that are on, built into the game whatever runs them in the editor.
            let plugins = crate::plugins::builtin_sources(session, true);
            for plugin in &plugins {
                session.allowed(&plugin.folder, Access::Read)?;
            }
            Target::Native { engine, folder, icon: game_icon_path(session, &project), modules: crate::modules::used(session), plugins }
        }
    };
    let warnings = report.findings.into_iter().filter(|f| f.severity == Severity::Warning).collect();
    Ok(Job { name, project, out, platform, mode, target, wait: p.wait, warnings })
}

/// A step of an export, in the order they come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// Not started yet.
    #[default]
    Starting,
    /// Finding the files the game takes along.
    Gathering,
    /// Compiling its visual scripts.
    Compiling,
    /// Reading its files.
    Reading,
    /// Packing sprites' images into sheets.
    Sheets,
    /// Packing its files into packs.
    Packing,
    /// Writing the game's folder.
    Writing,
    /// Building the game's own player (native mode).
    Building,
}

impl Step {
    /// What the step does, in a few words.
    pub fn label(self) -> &'static str {
        match self {
            Step::Starting => "Getting ready",
            Step::Gathering => "Finding the game's files",
            Step::Compiling => "Compiling visual scripts",
            Step::Reading => "Reading the game's files",
            Step::Sheets => "Packing sprites' images into sheets",
            Step::Packing => "Packing the game's files",
            Step::Writing => "Writing the game's folder",
            Step::Building => "Building the game's player",
        }
    }

    /// Whether an export stops cleanly in this step: every one but writing the game's folder, which
    /// would leave part of a game behind.
    pub fn can_stop(self) -> bool {
        self != Step::Writing
    }
}

/// How far an export has got: its step, the parts of the step done and in all (0 in all while that
/// is not known), and what it works on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub done: usize,
    pub total: usize,
    pub doing: String,
}

/// What a finished export answers: what `project.export` returns, and what it says in the console.
#[derive(Clone, Debug)]
pub struct Finished {
    pub result: Value,
    pub lines: Vec<crate::ConsoleLine>,
}

impl Finished {
    /// Writes what the export says (where the game went, and anything to know) in the console.
    pub fn tell(&self, session: &mut Session) {
        for line in &self.lines {
            session.push_line(line.clone());
        }
    }
}

/// An export's way to say how far it is, and to see whether it was asked to stop.
struct Steps<'a> {
    report: &'a mut dyn FnMut(&Progress),
    stop: &'a AtomicBool,
}

impl Steps<'_> {
    fn at(&mut self, step: Step, done: usize, total: usize, doing: &str) {
        (self.report)(&Progress { step, done, total, doing: doing.to_owned() });
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Refuses to go on once the export was asked to stop.
    fn go_on(&self) -> Result<(), CommandError> {
        if self.stopped() { Err(stopped()) } else { Ok(()) }
    }
}

/// What an export answers when it was stopped.
fn stopped() -> CommandError {
    CommandError::Said(crate::msg!("the export was stopped"))
}

/// Writes the export [`prepare`] settled, telling `report` how far it has got step by step, and
/// answers what `project.export` returns. Setting `stop` stops it before its next file, or at once
/// while the native player builds, and it answers that it was stopped; once it writes the game's
/// folder it finishes that first ([`Step::can_stop`]). Nothing is in the game's folder before that,
/// though a native player's workspace (in the project's `.build`) is kept for the next build.
pub fn run(job: &Job, report: &mut dyn FnMut(&Progress), stop: &AtomicBool) -> Result<Finished, CommandError> {
    let mut steps = Steps { report, stop };
    let (project, out, name) = (job.project.as_path(), job.out.as_path(), job.name.as_str());
    steps.at(Step::Gathering, 0, 0, "");
    let choice = scene_choice(project);
    let GameFiles { used: files, left, .. } = game_files(project, &choice)?;
    steps.go_on()?;
    let compiled = compiled_scripts(project, &files, &mut steps)?;

    // The game's files in packs: beside the program, or (native mode) built into it, where the
    // modules of the scripts built in are not needed. The web takes one pack.
    let natives = crate::native_export::sources(project, &files);
    let native = matches!(job.target, Target::Native { .. });
    let left_out: Vec<PathBuf> = if native { natives.iter().map(|s| PathBuf::from(&s.module)).collect() } else { Vec::new() };
    let mut packed = packed_files(project, &files, &compiled, (job.platform, job.mode, &choice.start), &left_out, &mut steps)?;
    if let Target::Web { plugins, .. } = &job.target {
        // The plugins it runs isolated: their manifests and WebAssembly.
        packed.extend(crate::plugins::web::pack_files(plugins).map_err(CommandError::Failed)?);
    }
    let split = if job.platform == Platform::Web { Split::whole(project, packed) } else { split_packs(project, packed)? };
    let packed = packed_packs(&mut steps, project, &split)?;
    let (game, named_bytes) = (&packed.base.0, &packed.named);
    steps.go_on()?;

    let mut lines = Vec::new();
    let mut pending = None;
    let program = out.join(format!("{name}{}", if job.platform == Platform::Windows { ".exe" } else { "" }));
    let program = match &job.target {
        Target::Web { player, plugins } => {
            if let Some(build) = plugins.build.as_ref().filter(|b| b.now) {
                // The game's own web player, with its built-in plugins compiled in.
                let stop = steps.stop;
                steps.at(Step::Building, 0, 0, "");
                match crate::plugins::web::build_player(build, &mut |now| steps.at(Step::Building, now.done, now.total, &now.doing), stop) {
                    Ok(()) => {}
                    Err(_) if stop.load(Ordering::Relaxed) => return Err(stopped()),
                    Err(why) => return Err(CommandError::Failed(why)),
                }
            }
            steps.at(Step::Writing, 0, 0, "");
            let failed = |what: &Path, e: std::io::Error| CommandError::Said(crate::msg!("cannot write {what}: {e}", what = what.display(), e = e));
            std::fs::create_dir_all(out).map_err(|e| failed(out, e))?;
            let page = out.join("index.html");
            std::fs::write(&page, crate::web_export::index_html(name)).map_err(|e| failed(&page, e))?;
            // The player with what wasm-bindgen wrote beside it (its `snippets` folder).
            crate::web_export::copy_player(player, out).map_err(CommandError::Failed)?;
            let pack = out.join(crate::web_export::PACK_FILE);
            std::fs::write(&pack, game).map_err(|e| failed(&pack, e))?;
            if !plugins.notice.is_empty() {
                // The plugins it holds, with their licences and their crates'.
                crate::plugins::notice::write(out, &plugins.notice).map_err(CommandError::Failed)?;
            }
            page
        }
        Target::Player { program: player, icon } => {
            steps.at(Step::Writing, 0, 0, "");
            write_folder(out, named_bytes)?;
            std::fs::copy(player, &program).map_err(|e| CommandError::Said(crate::msg!("cannot write {program}: {e}", program = program.display(), e = e)))?;
            if job.platform == Platform::Windows
                && let Some(note) = give_icon(icon.as_deref(), &program)?
            {
                lines.push(crate::ConsoleLine { level: crate::Level::Info, text: note, message: None });
            }
            let pack = out.join(crate::pack::PACK_FILE);
            std::fs::write(&pack, game).map_err(|e| CommandError::Said(crate::msg!("cannot write {pack}: {e}", pack = pack.display(), e = e)))?;
            program
        }
        Target::Native { engine, folder, icon, modules, plugins } => {
            // The workspace that builds the player with the game's Rust scripts in.
            steps.at(Step::Writing, 0, 0, "");
            // The program's icon: the game's, else the engine's logo.
            let icon = icon.as_deref().and_then(image_icon_data).or_else(|| image_icon_data(&engine.join("assets").join("brand").join("bayleaf-logo.png")));
            let plan =
                crate::native_export::prepare(engine, project, crate::native_export::BuiltIn { scripts: &natives, plugins }, modules, folder, &program, game)
                    .map_err(CommandError::Failed)?;
            crate::native_export::set_icon(folder, icon.as_deref()).map_err(CommandError::Failed)?;
            let built = if job.wait {
                let stop = steps.stop;
                steps.at(Step::Building, 0, 0, "");
                match crate::native_export::compile(&plan, &mut |now| steps.at(Step::Building, now.done, now.total, &now.doing), stop) {
                    Ok(built) => Some(built),
                    Err(_) if stop.load(Ordering::Relaxed) => return Err(stopped()),
                    Err(why) => return Err(CommandError::Failed(why)),
                }
            } else {
                None
            };
            steps.at(Step::Writing, 0, 0, "");
            write_folder(out, named_bytes)?;
            if !plugins.is_empty() {
                // The plugins built in, with their licences and their crates'.
                crate::plugins::notice::write(out, plugins).map_err(CommandError::Failed)?;
            }
            match built {
                Some(built) => {
                    std::fs::copy(&built, &program).map_err(|e| CommandError::Failed(format!("cannot write {}: {e}", program.display())))?;
                }
                None => pending = Some(plan),
            }
            program
        }
    };
    if job.platform == Platform::Linux {
        linux_files(out, name, project)?;
    }

    let bytes = folder_size(out);
    let shown = |list: &[PathBuf]| list.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
    let compiled_shown = shown(&compiled.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>());
    if job.platform == Platform::Web {
        let text = format!("Exported {name} for the web to {}: {} files, {} visual scripts compiled.", out.display(), files.len(), compiled.len());
        lines.push(crate::ConsoleLine { level: crate::Level::Info, text, message: None });
        let plugins = match &job.target {
            Target::Web { plugins, .. } => json!({
                "isolated": plugins.isolated.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
                "builtin": plugins.build.iter().flat_map(|b| b.ids()).collect::<Vec<_>>(),
                "player": plugins.build.as_ref().map(|b| json!({"folder": b.player(), "built": b.now, "kept": !b.now})),
            }),
            _ => Value::Null,
        };
        return Ok(Finished {
            result: json!({
                "path": out,
                "program": program,
                "files": files.len(),
                "compiled": compiled_shown,
                "skipped": shown(&left),
                "native": Vec::<String>::new(),
                "build": Value::Null,
                "bytes": bytes,
                "plugins": plugins,
                "warnings": job.warnings,
            }),
            lines,
        });
    }
    // Every pack, largest first.
    let mut packs_report = vec![pack_report(crate::pack::PACK_FILE, game.len(), &split.base, &packed.base.1)];
    for ((pack, (file, bytes)), meta) in split.named.iter().zip(named_bytes).zip(&packed.metas) {
        packs_report.push(pack_report(&format!("{}/{file}", crate::pack::PACKS_FOLDER), bytes.len(), &pack.files, meta));
    }
    packs_report.sort_by(|a, b| b["bytes"].as_u64().cmp(&a["bytes"].as_u64()));
    let copied: Vec<Value> = split.copied.iter().map(|(path, packs)| json!({ "path": path, "packs": packs })).collect();
    let said = crate::msg!(
        "Exported {name} to {out}: {files} files, {compiled} visual scripts compiled.",
        name = name,
        out = out.display(),
        files = files.len(),
        compiled = compiled.len()
    );
    lines.push(crate::ConsoleLine { level: crate::Level::Info, text: said.to_string(), message: Some(said) });
    Ok(Finished {
        result: json!({
            "path": out,
            "program": program,
            "files": files.len(),
            "compiled": compiled_shown,
            "skipped": shown(&left),
            "native": if native { natives.iter().map(|s| s.module.clone()).collect::<Vec<_>>() } else { Vec::new() },
            "build": pending,
            "packs": packs_report,
            "sharedFiles": split.shared_files,
            "copied": copied,
            "bytes": bytes,
            "warnings": job.warnings,
        }),
        lines,
    })
}

/// Every visual script of the game compiled, first, so a broken one stops the export before
/// anything is written.
fn compiled_scripts(project: &Path, files: &[PathBuf], steps: &mut Steps<'_>) -> Result<Vec<(PathBuf, Vec<u8>)>, CommandError> {
    let visual: Vec<&PathBuf> = files.iter().filter(|f| f.extension().is_some_and(|e| e == bayleaf_script::VISUAL_EXTENSION)).collect();
    let mut compiled = Vec::new();
    for (n, relative) in visual.iter().enumerate() {
        steps.at(Step::Compiling, n, visual.len(), &slashed(relative));
        steps.go_on()?;
        let bytes = bayleaf_script::module_bytes(&project.join(relative))
            .map_err(|e| CommandError::Said(crate::msg!("{relative} does not compile: {e}", relative = relative.display(), e = e)))?;
        compiled.push(((*relative).clone(), bytes));
    }
    Ok(compiled)
}

/// Packs `files` as the pack `meta` says, reporting them as files `offset..` of the `total` the
/// export packs, unless it is asked to stop; returns the pack and its meta with its hash.
fn pack_step(
    steps: &mut Steps<'_>,
    meta: &crate::pack::Meta,
    files: &[(String, Vec<u8>)],
    offset: usize,
    total: usize,
    file: &str,
) -> Result<(Vec<u8>, crate::pack::Meta), CommandError> {
    let packed = crate::pack::pack_with(meta, files, &mut |n| {
        steps.at(Step::Packing, offset + n, total, file);
        !steps.stopped()
    });
    packed.ok_or_else(stopped)
}

/// The game's packs written: the base (its bytes and what it says of itself) and each named pack's
/// file name and bytes, with what each says of itself.
struct Packed {
    base: (Vec<u8>, crate::pack::Meta),
    named: Vec<(String, Vec<u8>)>,
    metas: Vec<crate::pack::Meta>,
}

/// Packs the named packs, then the base, which lists them with their versions and hashes.
fn packed_packs(steps: &mut Steps<'_>, project: &Path, split: &Split) -> Result<Packed, CommandError> {
    let total = split.base.len() + split.named.iter().map(|p| p.files.len()).sum::<usize>();
    let game = game_name(project);
    let (mut named, mut metas, mut listed) = (Vec::new(), Vec::new(), Vec::new());
    let mut offset = 0;
    for pack in &split.named {
        let file = format!("{}.{}", pack.name, crate::pack::PACK_EXTENSION);
        let meta = crate::pack::Meta {
            name: pack.name.clone(),
            version: pack.version,
            game: game.clone(),
            builds_on: pack.builds_on.clone(),
            scenes: scenes_of(&pack.files),
            shared: pack.shared,
            ..crate::pack::Meta::default()
        };
        let (bytes, meta) = pack_step(steps, &meta, &pack.files, offset, total, &file)?;
        offset += pack.files.len();
        listed.push(crate::pack::Listed { name: meta.name.clone(), version: meta.version, hash: meta.hash.clone() });
        named.push((file, bytes));
        metas.push(meta);
    }
    let meta = crate::pack::Meta {
        name: crate::packs::BASE.to_owned(),
        version: split.base_version,
        game,
        scenes: scenes_of(&split.base),
        packs: listed,
        ..crate::pack::Meta::default()
    };
    let base = pack_step(steps, &meta, &split.base, offset, total, crate::pack::PACK_FILE)?;
    Ok(Packed { base, named, metas })
}

/// The scenes among a pack's files.
fn scenes_of(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let extension = format!(".{}", bayleaf_scene::doc::EXTENSION);
    files.iter().filter(|(path, _)| path.ends_with(&extension)).map(|(path, _)| path.clone()).collect()
}

/// The game's name, as its project file gives it: what every pack of the game says it belongs to.
fn game_name(project: &Path) -> String {
    crate::project_cmds::project_file_in(project).and_then(|f| crate::project_cmds::ProjectFile::read(&f).ok()).map(|p| p.name).unwrap_or_default()
}

/// Makes the game's folder `out` and writes the named packs (file name and bytes) in its packs
/// folder.
fn write_folder(out: &Path, named: &[(String, Vec<u8>)]) -> Result<(), CommandError> {
    std::fs::create_dir_all(out).map_err(|e| CommandError::Said(crate::msg!("cannot make {out}: {e}", out = out.display(), e = e)))?;
    if named.is_empty() {
        return Ok(());
    }
    let folder = out.join(crate::pack::PACKS_FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| CommandError::Said(crate::msg!("cannot make {folder}: {e}", folder = folder.display(), e = e)))?;
    for (file, bytes) in named {
        let path = folder.join(file);
        std::fs::write(&path, bytes).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    }
    Ok(())
}

/// The bytes of every file under `dir`.
fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => pending.push(entry.path()),
                Ok(meta) => total += meta.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Files of the game with their bytes, by their path relative to it.
type Files = Vec<(String, Vec<u8>)>;

/// The game's files split into its packs: the base pack's, and each named pack's (a file two packs
/// hold that neither builds on goes into both, or once into a shared pack, as the project chooses).
/// Every file in the base when the project names no pack.
struct Split {
    base: Files,
    base_version: u32,
    named: Vec<NamedPack>,
    shared_files: crate::packs::SharedFiles,
    /// The files copied into more than one pack, with those packs.
    copied: Vec<(String, Vec<String>)>,
}

/// One named pack's files, and what it says of itself.
struct NamedPack {
    name: String,
    version: u32,
    builds_on: Vec<String>,
    shared: bool,
    files: Files,
}

impl Split {
    /// Every file in the base, as a game for the web and a project without packs have them.
    fn whole(project: &Path, packed: Files) -> Self {
        let packs = project_packs(project);
        Split { base: packed, base_version: packs.base_version, named: Vec::new(), shared_files: packs.shared_files, copied: Vec::new() }
    }
}

/// The packs of the project in `project`, as its file has them.
fn project_packs(project: &Path) -> crate::packs::Packs {
    crate::project_cmds::project_file_in(project).and_then(|f| crate::project_cmds::ProjectFile::read(&f).ok()).map(|p| p.packs).unwrap_or_default()
}

fn split_packs(project: &Path, packed: Files) -> Result<Split, CommandError> {
    let packs = project_packs(project);
    if packs.list.is_empty() {
        return Ok(Split::whole(project, packed));
    }
    let game = crate::packs::game(project)?;
    let plan = crate::packs::plan(project, &packs, &game, &crate::packs::scene_packs(project, &game.start));
    let mut named: Vec<NamedPack> = plan
        .packs
        .iter()
        .map(|p| NamedPack {
            name: p.name.clone(),
            version: plan.version_of(&packs, &p.name),
            builds_on: p.builds_on.clone(),
            shared: p.shared,
            files: Vec::new(),
        })
        .collect();
    let mut base = Vec::new();
    let mut copied = Vec::new();
    for (path, bytes) in packed {
        let holders: Vec<usize> = plan.packs.iter().enumerate().filter(|(_, p)| p.holds.contains(&path)).map(|(n, _)| n).collect();
        if plan.base.contains(&path) || holders.is_empty() {
            base.push((path, bytes));
            continue;
        }
        if holders.len() > 1 {
            copied.push((path.clone(), holders.iter().map(|n| named[*n].name.clone()).collect()));
        }
        for n in holders {
            named[n].files.push((path.clone(), bytes.clone()));
        }
    }
    Ok(Split { base, base_version: packs.base_version, named, shared_files: packs.shared_files, copied })
}

/// What the export report says of one pack: its name, file, size, version and hash, what it builds
/// on, whether it is a shared pack, and its files, largest first.
fn pack_report(file: &str, bytes: usize, files: &[(String, Vec<u8>)], meta: &crate::pack::Meta) -> Value {
    let mut listed: Vec<(&str, usize)> = files.iter().map(|(path, b)| (path.as_str(), b.len())).collect();
    listed.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let listed: Vec<Value> = listed.into_iter().map(|(path, bytes)| json!({ "path": path, "bytes": bytes })).collect();
    json!({
        "name": meta.name,
        "file": file,
        "bytes": bytes,
        "version": meta.version,
        "hash": meta.hash,
        "buildsOn": meta.builds_on,
        "shared": meta.shared,
        "files": listed,
    })
}

/// The game's files for its pack: visual scripts compiled, the project file saying how scripts run
/// on the platform and which scene the game starts with (`how`: the platform, the mode and the
/// start scene), the modules in `left_out` (scripts built into a native player) left out, and
/// sprites' images packed into sheets (`crate::sheets`), telling `steps` how far it is.
fn packed_files(
    project: &Path,
    files: &[PathBuf],
    compiled: &[(PathBuf, Vec<u8>)],
    how: (Platform, ScriptMode, &str),
    left_out: &[PathBuf],
    steps: &mut Steps<'_>,
) -> Result<Vec<(String, Vec<u8>)>, CommandError> {
    let (platform, mode, start) = how;
    let reading: Vec<&PathBuf> = files.iter().filter(|f| !left_out.contains(f)).collect();
    let mut packed = Vec::with_capacity(reading.len());
    for (n, relative) in reading.iter().enumerate() {
        steps.at(Step::Reading, n, reading.len(), &slashed(relative));
        steps.go_on()?;
        let full = project.join(relative);
        let mut bytes = match compiled.iter().find(|(f, _)| f == *relative) {
            Some((_, bytes)) => bytes.clone(),
            None => std::fs::read(&full).map_err(|e| CommandError::Said(crate::msg!("cannot read {full}: {e}", full = full.display(), e = e)))?,
        };
        if relative.extension().is_some_and(|e| e == crate::project_cmds::PROJECT_EXTENSION) && relative.parent() == Some(Path::new("")) {
            let text = String::from_utf8(bytes).map_err(|e| CommandError::Said(crate::msg!("{full} is not text: {e}", full = full.display(), e = e)))?;
            bytes =
                for_game(&text, platform, mode, start).map_err(|e| CommandError::Said(crate::msg!("{full}: {e}", full = full.display(), e = e)))?.into_bytes();
        }
        packed.push((relative.to_string_lossy().replace('\\', "/"), bytes));
    }
    // Sprites' images into sheets, so the game draws many sprites from one image.
    steps.at(Step::Sheets, 0, 0, "");
    steps.go_on()?;
    // Pictures with stand-ins per language stay as they are, read by their own path.
    crate::sheets::pack_sprite_images(&mut packed, &crate::language_files::with_stand_ins(project));
    // Each font's atlas beside it, so the game draws its text without baking it first.
    crate::font_cmds::pack_atlases(project, &mut packed)?;
    Ok(packed)
}

/// Why a web export cannot start without the web player.
const WEB_PLAYER_MISSING: &str = "Export for the web needs the web player: build it with cargo xtask web-player (it needs rustup target add wasm32-unknown-unknown and wasm-bindgen-cli), or choose the folder it was built into.";

/// A system a game can be exported for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    Windows,
    Linux,
    Mac,
    Web,
}

impl Platform {
    pub const ALL: [Platform; 4] = [Platform::Windows, Platform::Linux, Platform::Mac, Platform::Web];

    /// English name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Platform::Windows => "Windows",
            Platform::Linux => "Linux",
            Platform::Mac => "macOS",
            Platform::Web => "Web",
        }
    }

    /// The word commands and project files use: `windows`, `linux`, `mac` or `web`.
    pub fn code(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Linux => "linux",
            Platform::Mac => "mac",
            Platform::Web => "web",
        }
    }

    /// The system this program runs on.
    pub fn current() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(target_arch = "wasm32") {
            Platform::Web
        } else {
            Platform::Linux
        }
    }
}

/// How an exported game runs its scripts (docs/vision.md, M8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScriptMode {
    /// WebAssembly run by an interpreter: starts at once and reloads while playing; slowest.
    #[default]
    Interpreted,
    /// The same WebAssembly, still sandboxed, compiled to machine code: close to native speed.
    Compiled,
    /// Rust scripts built into the player, with no sandbox: fastest, for trusted code.
    Native,
}

impl ScriptMode {
    pub const ALL: [ScriptMode; 3] = [ScriptMode::Interpreted, ScriptMode::Compiled, ScriptMode::Native];

    /// English name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            ScriptMode::Interpreted => "Interpreted",
            ScriptMode::Compiled => "Compiled to machine code",
            ScriptMode::Native => "Native",
        }
    }

    /// What the mode gives and what it gives up.
    pub fn summary(self) -> &'static str {
        match self {
            ScriptMode::Interpreted => "Scripts start at once and stay sandboxed; the slowest of the modes.",
            ScriptMode::Compiled => "The same sandboxed scripts, compiled to machine code: close to native speed, with the same limits and faults.",
            ScriptMode::Native => {
                "Rust scripts built into the game with no sandbox: the fastest, for code you trust; a native script can do anything a program can, and a fault in it stops the game."
            }
        }
    }

    /// Whether this version of the engine can export games for `platform` in this mode: compiled
    /// scripts need a desktop system (the player built with them); native ones build the player on
    /// this computer, for its own system, with the engine's source and Rust (cargo).
    pub fn available_for(self, platform: Platform) -> bool {
        match self {
            ScriptMode::Interpreted => true,
            ScriptMode::Compiled => platform != Platform::Web,
            ScriptMode::Native => platform == Platform::current() && crate::native_export::engine_source().is_some() && crate::native_export::cargo_found(),
        }
    }

    /// How play mode runs scripts exported in this mode (native scripts are not built yet, so they
    /// stay compiled WebAssembly).
    pub fn runtime(self) -> bayleaf_script::Runtime {
        match self {
            ScriptMode::Interpreted => bayleaf_script::Runtime::Interpreted,
            ScriptMode::Compiled | ScriptMode::Native => bayleaf_script::Runtime::Compiled,
        }
    }
}

/// How serious a finding of the export check is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// The game cannot be exported this way.
    Error,
    /// The game exports, but something may not be as meant.
    Warning,
    /// Worth knowing.
    Note,
}

/// One thing the export check found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
    /// The project file it is about, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// A command that mends it, when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

/// A command that mends what a finding says, with its params.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fix {
    pub command: &'static str,
    pub params: Value,
}

/// How one script of the project would run in the chosen mode.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScriptPlan {
    /// The module, relative to the project folder.
    pub path: String,
    /// `visual`, `rust` (built from a Rust crate in the project) or `module` (WebAssembly only).
    pub kind: &'static str,
    /// The mode it would run in.
    pub runs: ScriptMode,
    pub note: String,
}

/// What `project.export.check` found for a platform and a mode.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub platform: Platform,
    pub mode: ScriptMode,
    /// No errors: the game can be exported this way.
    pub ready: bool,
    pub findings: Vec<Finding>,
    pub scripts: Vec<ScriptPlan>,
    /// Files the game would take along.
    pub files: usize,
    /// The scene the game starts with, relative to the project folder.
    pub start_scene: String,
    /// Every scene of the project, and whether the game takes it along.
    pub scenes: Vec<SceneEntry>,
    /// For the web: what the game needs for its plugins, and whether a web player with its
    /// built-in plugins must be built first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_player: Option<crate::plugins::web::WebNeed>,
}

/// The script mode Project Settings choose for `platform`.
pub fn chosen_mode(session: &Session, platform: Platform) -> ScriptMode {
    crate::project_cmds::settings_of(session).game.script_modes.get(&platform).copied().unwrap_or_default()
}

/// A project file's text with the script mode for `platform` set to `mode`.
/// The project file as the game reads it: scripts run in `mode` on `platform`, and it opens with
/// the `start` scene.
fn for_game(text: &str, platform: Platform, mode: ScriptMode, start: &str) -> Result<String, String> {
    let mut project: crate::project_cmds::ProjectFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    project.settings.game.script_modes.insert(platform, mode);
    for plugin in project.plugins.iter_mut().filter(|p| p.on) {
        if platform == Platform::Web {
            // A web game runs each plugin as the editor does, from its pack (an isolated one's
            // manifest and WebAssembly) or built into its web player; no folder of this computer.
            plugin.path = crate::plugins::web::game_path(&plugin.id);
            if plugin.mode == crate::plugins::Mode::Isolated {
                continue;
            }
        }
        // A game has its plugins built in: it runs them so, and asks no one to trust them.
        plugin.mode = crate::plugins::Mode::Builtin;
        plugin.trusted = true;
    }
    if !start.is_empty() {
        project.main_scene = start.to_owned();
    }
    serde_json::to_string_pretty(&project).map_err(|e| e.to_string())
}

/// What exporting for `platform` from this computer needs: the web takes the web player, and another
/// desktop system a player built there, since this computer cannot build one.
fn system_findings(session: &Session, platform: Platform, player: Option<&Path>, own_player: bool) -> Vec<(Severity, String)> {
    let mut findings = Vec::new();
    let mut push = |severity: Severity, message: String| findings.push((severity, message));
    if platform == Platform::Web {
        // A game with built-in plugins takes a web player of its own (`crate::plugins::web`).
        let prebuilt = if own_player { None } else { Some(crate::web_export::player_folder(player).map(|p| session.allowed(&p, Access::Read))) };
        match prebuilt {
            None => {}
            Some(None) => push(Severity::Error, WEB_PLAYER_MISSING.to_owned()),
            Some(Some(Err(e))) => push(Severity::Error, e.to_string()),
            Some(Some(Ok(folder))) if !crate::web_export::has_player(&folder) => push(
                Severity::Error,
                format!(
                    "{} holds no web player ({} and {}); build it with cargo xtask web-player.",
                    folder.display(),
                    crate::web_export::PLAYER_SCRIPT,
                    crate::web_export::PLAYER_MODULE
                ),
            ),
            Some(Some(Ok(folder))) => push(Severity::Note, format!("The game uses the web player in {}.", folder.display())),
        }
        push(
            Severity::Note,
            "The export is a folder with index.html: put it on a web server, or zip it with index.html at the top and upload it to a game site as a game played in the browser. A browser does not run it opened from a file on this computer; try it with cargo xtask serve <folder>.".to_owned(),
        );
        push(
            Severity::Note,
            "In a browser, scripts run interpreted, sound plays from the first click or key (as browsers require) with every sound loaded whole, and saved values are kept in the browser's storage for the site.".to_owned(),
        );
        push(Severity::Note, "In a browser, screen readers do not read the game's interface yet, as they do in the desktop player.".to_owned());
    } else if platform != Platform::current() {
        // This computer cannot build a player for another system: the export copies one built there.
        match player.map(|p| session.allowed(p, Access::Read)) {
            None => push(
                Severity::Error,
                format!(
                    "Export for {} needs a player built for {}: choose one (bayleaf-player, built on {} with cargo build --release -p bayleaf-player).",
                    platform.label(),
                    platform.label(),
                    platform.label()
                ),
            ),
            Some(Err(e)) => push(Severity::Error, e.to_string()),
            Some(Ok(path)) => match program_system(&path) {
                Some(system) if system == platform => match stale_player(&path).or_else(|| modules_problem(session, &path)) {
                    Some(stale) => push(Severity::Error, stale),
                    None => push(Severity::Note, format!("The game uses the {} player you chose: {}.", platform.label(), path.display())),
                },
                Some(other) => {
                    push(Severity::Error, format!("{} is a program for {}, not for {}.", path.display(), other.label(), platform.label()));
                }
                None => push(Severity::Error, format!("{} is not a program for {}.", path.display(), platform.label())),
            },
        }
        if platform == Platform::Linux {
            push(Severity::Note,
                "On Linux, run install.sh in the game's folder once: it makes the game runnable and adds it to the applications menu with its icon. The game runs on Wayland and X11.".to_owned());
        }
    }
    findings
}

/// Where a player program says which project and scene versions it reads: this tag, the newest
/// project and scene versions (little-endian), then [`FORMATS_END`]. The export check reads it
/// from the program, so a player built before the editor's formats changed is not shipped with a
/// game it cannot open.
const FORMATS_TAG: [u8; 16] = *b"\0bayleaf formats";
const FORMATS_END: [u8; 4] = *b"end\0";
const FORMATS_LEN: usize = 28;

/// This build's formats mark. The player keeps it in its program (`std::hint::black_box`).
pub static FORMATS: [u8; FORMATS_LEN] = formats_mark(crate::project_cmds::PROJECT_VERSION, bayleaf_scene::doc::VERSION);

/// The mark of a build reading projects up to `project` and scenes up to `scene`.
pub const fn formats_mark(project: u32, scene: u32) -> [u8; FORMATS_LEN] {
    let mut mark = [0u8; FORMATS_LEN];
    let (project, scene) = (project.to_le_bytes(), scene.to_le_bytes());
    let mut i = 0;
    while i < FORMATS_TAG.len() {
        mark[i] = FORMATS_TAG[i];
        i += 1;
    }
    let mut i = 0;
    while i < 4 {
        mark[16 + i] = project[i];
        mark[20 + i] = scene[i];
        mark[24 + i] = FORMATS_END[i];
        i += 1;
    }
    mark
}

/// The project and scene versions the player program at `path` reads, from its mark; `None` when
/// it carries none (a player built before players said so, or not a player).
pub fn player_formats(path: &Path) -> std::io::Result<Option<(u32, u32)>> {
    find_mark(path, FORMATS_LEN, |w| {
        (w[..16] == FORMATS_TAG && w[24..] == FORMATS_END).then_some(()).and_then(|()| {
            let number = |at: usize| w.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
            Some((number(16)?, number(20)?))
        })
    })
}

/// The modules the player program at `path` holds, by id, from its mark; `None` when it carries
/// none (a player built before players said so, or not a player).
pub fn player_modules(path: &Path) -> std::io::Result<Option<Vec<String>>> {
    let tag = crate::modules::mark_tag();
    find_mark(path, crate::modules::MARK_LEN, |w| if w.starts_with(tag) { crate::modules::read_mark(w) } else { None })
}

/// The first `len` bytes of the file at `path` that `read` makes something of, read in chunks.
fn find_mark<T>(path: &Path, len: usize, read: impl Fn(&[u8]) -> Option<T>) -> std::io::Result<Option<T>> {
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; 1 << 20];
    // Bytes kept from the chunk before, where a mark may have begun.
    let mut kept = 0;
    loop {
        let got = std::io::Read::read(&mut file, &mut buffer[kept..])?;
        let filled = kept + got;
        if let Some(found) = buffer[..filled].windows(len).find_map(&read) {
            return Ok(Some(found));
        }
        if got == 0 {
            return Ok(None);
        }
        let tail = filled.saturating_sub(len - 1);
        buffer.copy_within(tail..filled, 0);
        kept = filled - tail;
    }
}

/// The modules the open project uses that the player program at `path` lacks; none when it does not
/// say which it holds (it is then checked by its formats mark).
fn lacking_modules(session: &Session, path: &Path) -> Vec<&'static str> {
    let Ok(Some(held)) = player_modules(path) else { return Vec::new() };
    crate::modules::used(session).into_iter().filter(|id| !held.iter().any(|h| h == id)).collect()
}

/// Why the player program at `path` cannot play this project's modules, if it cannot.
fn modules_problem(session: &Session, path: &Path) -> Option<String> {
    let lacking = lacking_modules(session, path);
    (!lacking.is_empty()).then(|| {
        format!(
            "The player program {} was built without {}, which this project uses; build the player with every module ({BUILD_PLAYER}).",
            path.display(),
            crate::modules::names(&lacking)
        )
    })
}

/// The command that builds the player program beside this one: the player is looked for in this
/// program's own folder, so it is built with the same profile (a debug editor sits in `target/debug`).
const BUILD_PLAYER: &str = if cfg!(debug_assertions) { "cargo build -p bayleaf-player" } else { "cargo build --release -p bayleaf-player" };

/// Why the player program at `path` cannot play what this editor writes, if it cannot.
fn stale_player(path: &Path) -> Option<String> {
    let (project, scene) = (crate::project_cmds::PROJECT_VERSION, bayleaf_scene::doc::VERSION);
    let again = format!("build it again from this engine ({})", BUILD_PLAYER);
    match player_formats(path) {
        Err(e) => Some(format!("Cannot read the player program {}: {e}", path.display())),
        Ok(None) => Some(format!(
            "The player program {} does not say which project and scene versions it reads: it is older than this editor, and the game may close as it starts; {again}.",
            path.display()
        )),
        Ok(Some((p, s))) if p < project || s < scene => Some(format!(
            "The player program {} reads projects up to version {p} and scenes up to version {s}, but this editor writes versions {project} and {scene}, so the game would close as it starts; {again}.",
            path.display()
        )),
        Ok(Some(_)) => None,
    }
}

/// What stops this system's player program (`given`, else the one beside this program) from
/// playing the game, if anything: it is missing, or older than the editor's formats.
fn player_problem(session: &Session, given: Option<&Path>) -> Option<String> {
    match player_program(session, given) {
        Ok(path) if path.is_file() => stale_player(&path).or_else(|| modules_problem(session, &path)),
        Ok(path) => Some(format!("The player program {} is not there; build it first ({BUILD_PLAYER}).", path.display())),
        Err(e) => Some(e.to_string()),
    }
}

/// Which system a program is for, by its first bytes: an ELF file is Linux's, `MZ` Windows', and
/// a Mach-O file the Mac's.
pub fn program_system(path: &Path) -> Option<Platform> {
    let mut head = [0u8; 4];
    let mut file = std::fs::File::open(path).ok()?;
    std::io::Read::read_exact(&mut file, &mut head).ok()?;
    match head {
        [0x7F, b'E', b'L', b'F'] => Some(Platform::Linux),
        [b'M', b'Z', _, _] => Some(Platform::Windows),
        [0xCF, 0xFA, 0xED, 0xFE] | [0xCE, 0xFA, 0xED, 0xFE] | [0xCA, 0xFE, 0xBA, 0xBE] => Some(Platform::Mac),
        _ => None,
    }
}

/// Beside a Linux game: a desktop entry that starts it from its own folder, its icon, and
/// `install.sh`, which marks the program runnable (a copy made on Windows loses that) and adds
/// the game to the applications menu with full paths, as desktops want.
fn linux_files(out: &Path, name: &str, project: &Path) -> Result<(), CommandError> {
    let write = |file: &str, text: &str| {
        let path = out.join(file);
        std::fs::write(&path, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
    };
    let icon = crate::project_cmds::project_file_in(project)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["settings"]["game"]["icon"].as_str().map(str::to_owned))
        .filter(|i| !i.is_empty())
        .map(|i| project.join(i))
        .filter(|p| p.is_file());
    if let Some(icon) = &icon {
        std::fs::copy(icon, out.join("icon.png"))
            .map_err(|e| CommandError::Said(crate::msg!("cannot copy the icon {icon}: {e}", icon = icon.display(), e = e)))?;
    }
    // Quotes and backslashes cannot reach the entry: the name has only letters, digits, spaces, - and _.
    let icon_line = if icon.is_some() { "Icon=icon.png\n" } else { "" };
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=sh -c 'cd \"$(dirname \"%k\")\" && exec ./\"{name}\"'\n{icon_line}Terminal=false\nCategories=Game;\n"
    );
    write(&format!("{name}.desktop"), &entry)?;
    let id: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let icon_install = if icon.is_some() { "Icon=$here/icon.png" } else { "" };
    let install = format!(
        "#!/bin/sh\n# Makes {name} runnable and adds it to the applications menu.\nset -e\nhere=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nchmod +x \"$here/{name}\"\nmkdir -p \"$HOME/.local/share/applications\"\ncat > \"$HOME/.local/share/applications/{id}.desktop\" <<ENTRY\n[Desktop Entry]\nType=Application\nName={name}\nExec=\"$here/{name}\"\nPath=$here\n{icon_install}\nTerminal=false\nCategories=Game;\nENTRY\necho \"{name} is in the applications menu.\"\n"
    );
    write("install.sh", &install)
}

/// The game's icon (Project Settings > Game > Icon) as a Windows program icon, if it names an image
/// that reads.
fn game_icon_data(session: &Session, project: &Path) -> Option<Vec<u8>> {
    image_icon_data(&game_icon_path(session, project)?)
}

/// The image Project Settings > Game > Icon names, if it names one.
fn game_icon_path(session: &Session, project: &Path) -> Option<PathBuf> {
    let icon = crate::project_cmds::settings_of(session).game.icon;
    (!icon.is_empty()).then(|| project.join(icon))
}

/// The image at `path` as a Windows program icon, if it reads.
fn image_icon_data(path: &Path) -> Option<Vec<u8>> {
    let image = bayleaf_render::assets::load_image(path).ok()?;
    Some(bayleaf_core::program_icon::icon_data(&image.rgba, image.width as usize, image.height as usize))
}

/// Writes the game's icon (the image `icon`, when it reads) over the player's in the Windows
/// program at `program`; answers a line for the console when the player carries no icon to replace.
fn give_icon(icon: Option<&Path>, program: &Path) -> Result<Option<String>, CommandError> {
    let Some(icon) = icon.and_then(image_icon_data) else { return Ok(None) };
    let failed = |e: std::io::Error| CommandError::Said(crate::msg!("cannot write the icon into {program}: {e}", program = program.display(), e = e));
    let mut bytes = std::fs::read(program).map_err(failed)?;
    if bayleaf_core::program_icon::replace(&mut bytes, &icon) {
        std::fs::write(program, bytes).map_err(failed)?;
        Ok(None)
    } else {
        Ok(Some(format!(
            "{} keeps the player's own icon: the player carries no icon to replace (it was built before players had one, or not with the Microsoft linker); build it again ({BUILD_PLAYER}).",
            program.display()
        )))
    }
}

/// The player programs built beside the editor, by name: every module, and the sets
/// `cargo xtask players` builds (a 2D game's and a 3D game's).
pub const PLAYERS: [&str; 3] = ["bayleaf-player", "bayleaf-player-2d", "bayleaf-player-3d"];

/// The player program to copy: `given`, else the smallest of those built beside this program that
/// holds every module the project uses (the one with every module when none of them is there).
fn player_program(session: &Session, given: Option<&Path>) -> Result<PathBuf, CommandError> {
    match given {
        Some(path) => session.allowed(path, Access::Read),
        None => {
            let here = std::env::current_exe().map_err(|e| CommandError::Said(crate::msg!("cannot find this program: {e}", e = e)))?;
            let program = |name: &str| here.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            let size = |path: &Path| std::fs::metadata(path).map_or(u64::MAX, |m| m.len());
            let fitting = PLAYERS.iter().map(|name| program(name)).filter(|p| p.is_file() && lacking_modules(session, p).is_empty()).min_by_key(|p| size(p));
            Ok(fitting.unwrap_or_else(|| program(PLAYERS[0])))
        }
    }
}

/// What a scene or prefab file of the project needs: the files it names that are not there, and, for
/// the web, what does not work in a browser.
fn scene_findings(session: &Session, project: &Path, path: &Path, shown: &str, platform: Platform) -> Vec<(Severity, String)> {
    let Some(value) = std::fs::read_to_string(project.join(path)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return vec![(Severity::Error, format!("{shown} cannot be read."))];
    };
    // What it uses, through the files it names and those they name in turn (`crate::uses`).
    let walked = crate::uses::walk(project, &[slashed(path)], |_| true);
    let mut findings: Vec<(Severity, String)> = walked
        .missing
        .iter()
        .map(|missing| {
            let through = if missing.by == slashed(path) { String::new() } else { format!(" (through {})", missing.by) };
            (Severity::Error, format!("{shown} uses {}{through}, which is not in the project.", missing.file))
        })
        .collect();
    let streamed = <bayleaf_scene::components::StreamedArea as bayleaf_scene::components::SceneComponent>::NAME;
    if platform == Platform::Web && names_key(&value["objects"], streamed) {
        findings.push((
            Severity::Note,
            format!("{shown} has Streamed Areas. A browser gives the game one thread, so each is read at once as it comes within reach: a large area may pause the game for a moment."),
        ));
    }
    // A 2D game may hold 3D parts, and the other way round: what a module turned off adds is left out.
    findings.extend(crate::modules::problems_in(session, &value).into_iter().map(|problem| (Severity::Warning, format!("{shown}: {problem}"))));
    findings
}

/// Whether any object in a scene file's JSON has a member named `key` (a component).
fn names_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|v| names_key(v, key)),
        Value::Object(map) => map.contains_key(key) || map.values().any(|v| names_key(v, key)),
        _ => false,
    }
}

/// The newest change to a Rust script crate's sources (`src`, `Cargo.toml`).
fn newest_source(dir: &Path) -> Option<std::time::SystemTime> {
    let mut newest = std::fs::metadata(dir.join("Cargo.toml")).and_then(|m| m.modified()).ok();
    let mut pending = vec![dir.join("src")];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                newest = newest.max(Some(modified));
            }
        }
    }
    newest
}

/// What the export check says of the player: whether the script mode is available, the player
/// program it takes and what that holds, and the game's icon.
fn player_findings(session: &Session, project: &Path, platform: Platform, mode: ScriptMode, player: Option<&Path>) -> Vec<(Severity, String)> {
    let mut findings = Vec::new();
    let mut found = |severity: Severity, message: String| findings.push((severity, message));
    if !mode.available_for(platform) {
        let why = match mode {
            ScriptMode::Compiled => format!("{} is not available for {}: browsers run scripts interpreted.", mode.label(), platform.label()),
            ScriptMode::Native if platform != Platform::current() => {
                format!("{} builds the game's player on this computer, so only for {}.", mode.label(), Platform::current().label())
            }
            ScriptMode::Native if crate::native_export::engine_source().is_none() => {
                format!("{} builds the game's player from the engine's source, which is not found; set BAYLEAF_SOURCE_DIR to its folder.", mode.label())
            }
            _ => format!("{} builds the game's player with Rust (cargo), which is not installed; get it from rustup.rs.", mode.label()),
        };
        found(Severity::Error, why);
    }
    if mode == ScriptMode::Native {
        found(
            Severity::Warning,
            "Native scripts run with no sandbox: such a script can do anything a program can, and a fault in one stops the game. Use them only for code you trust.".to_owned(),
        );
        found(Severity::Note, "The export builds the game's own player; the first build takes several minutes, later ones less.".to_owned());
    } else if platform == Platform::current() {
        match player_problem(session, player) {
            Some(problem) => found(Severity::Error, problem),
            None => {
                if let Ok(path) = player_program(session, player) {
                    let held = player_modules(&path).ok().flatten().unwrap_or_default();
                    let held: Vec<&str> = held.iter().map(String::as_str).collect();
                    let holds = if held.is_empty() { String::new() } else { format!(", which holds {}", crate::modules::names(&held)) };
                    found(Severity::Note, format!("The game uses the player program {}{holds}.", path.display()));
                }
            }
        }
    }
    // The game's icon goes into a Windows program over the player's own.
    if platform == Platform::Windows
        && mode != ScriptMode::Native
        && game_icon_data(session, project).is_some()
        && let Ok(path) = player_program(session, player)
        && let Ok(bytes) = std::fs::read(&path)
        && !bayleaf_core::program_icon::holds_icon(&bytes)
    {
        found(
            Severity::Warning,
            format!(
                "The program file will show the player's icon, not the game's: the player program {} carries no icon to replace (built before players had one, or not with the Microsoft linker).",
                path.display()
            ),
        );
    }
    findings
}

/// Whether the game can be exported for `platform` with its scripts run in `mode`, and what it would
/// take: the platform and mode this version supports, the player program, the main scene, visual
/// scripts that compile, Rust scripts built from their latest sources, files the scenes name, and
/// how each script would run.
pub fn check(session: &Session, platform: Platform, mode: ScriptMode, player: Option<&Path>) -> Result<Report, CommandError> {
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let project = session.allowed(&project, Access::Read)?;
    let mut findings = Vec::new();
    let mut found = |severity: Severity, message: String, file: Option<String>| findings.push(Finding { severity, message, file, fix: None });
    let relative = |path: &Path| path.strip_prefix(&project).unwrap_or(path).to_string_lossy().replace('\\', "/");

    // What a web game needs for its plugins.
    let web_player = (platform == Platform::Web).then(|| crate::plugins::web::need(session));
    let own_player = web_player.as_ref().is_some_and(|need| !need.builtin.is_empty());
    for (severity, message) in system_findings(session, platform, player, own_player) {
        found(severity, message, None);
    }
    // What the player needs, and the plugins built into it.
    let plugins = crate::plugins::export_findings(session, web_player.as_ref(), mode == ScriptMode::Native);
    for (severity, message) in player_findings(session, &project, platform, mode, player).into_iter().chain(plugins) {
        found(severity, message, None);
    }
    // The scene the game starts with, and the scenes it takes along.
    let choice = scene_choice(&project);
    let GameFiles { used: files, scenes, .. } = game_files(&project, &choice)?;
    match choice.start.as_str() {
        "" => found(Severity::Error, "The project names no scene for the game to start with.".to_owned(), None),
        start if !project.join(start).is_file() => found(Severity::Error, format!("The start scene {start} is not there."), Some(start.to_owned())),
        _ => {}
    }
    for listed in choice.included.iter().flatten().filter(|s| !scenes.iter().any(|e| e.path == **s)) {
        found(Severity::Warning, format!("{listed} is chosen for the game but is not there."), Some(listed.clone()));
    }
    let left_out: Vec<&str> = scenes.iter().filter(|s| !s.included).map(|s| s.path.as_str()).collect();
    if !left_out.is_empty() {
        // What the game takes along may name a scene it leaves out: loading that one fails.
        let names = [bayleaf_script::VISUAL_EXTENSION, bayleaf_scene::doc::EXTENSION, crate::prefab_cmds::PREFAB_EXTENSION];
        for path in files.iter().filter(|f| f.extension().is_some_and(|e| names.iter().any(|n| e == *n))) {
            let shown = slashed(path);
            let mut named = named_scenes(&project.join(path));
            named.sort();
            named.dedup();
            for scene in named.iter().filter(|n| left_out.contains(&n.as_str())) {
                found(Severity::Warning, format!("{shown} names {scene}, which the game leaves out."), Some(shown.clone()));
            }
        }
        let message = if left_out.len() == 1 {
            "1 scene of the project is left out of the game.".to_owned()
        } else {
            format!("{} scenes of the project are left out of the game.", left_out.len())
        };
        found(Severity::Note, message, None);
    }

    let mut scripts = Vec::new();
    for path in &files {
        let full = project.join(path);
        let shown = relative(&full);
        let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if extension == bayleaf_script::VISUAL_EXTENSION {
            if let Err(e) = bayleaf_script::module_bytes(&full) {
                found(Severity::Error, format!("{shown} does not compile: {e}"), Some(shown.clone()));
            }
            let (runs, note) = match mode {
                ScriptMode::Native => (ScriptMode::Compiled, "a visual script stays compiled WebAssembly until visual scripts can be native"),
                other => (other, ""),
            };
            scripts.push(ScriptPlan { path: shown, kind: "visual", runs, note: note.to_owned() });
        } else if extension == "wasm" {
            let crate_dir = full.with_extension("");
            let from_source = crate_dir.join("Cargo.toml").is_file();
            if from_source
                && let (Some(source), Ok(built)) = (newest_source(&crate_dir), std::fs::metadata(&full).and_then(|m| m.modified()))
                && source > built
            {
                found(Severity::Warning, format!("{shown} is older than its Rust source; build it again to export the latest."), Some(shown.clone()));
            }
            let (runs, note) = match (mode, from_source) {
                (ScriptMode::Native, true) => (ScriptMode::Native, "built into the game from its Rust source"),
                (ScriptMode::Native, false) => (ScriptMode::Compiled, "no Rust source in the project, so it stays compiled WebAssembly"),
                (other, _) => (other, ""),
            };
            scripts.push(ScriptPlan { path: shown, kind: if from_source { "rust" } else { "module" }, runs, note: note.to_owned() });
        }
    }
    // Rust script crates whose module was never built.
    let mut pending = vec![project.clone()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // A plugin's folder (`crate::plugins`) holds a crate too, but it is no script.
            if !path.is_dir() || path.join("plugin.json").is_file() {
                continue;
            }
            if path.join("Cargo.toml").is_file() {
                let module = path.with_extension("wasm");
                if !module.is_file() {
                    found(
                        Severity::Error,
                        format!("The Rust script {} is not built yet; build it (Build Script) before exporting.", relative(&path)),
                        Some(relative(&path)),
                    );
                }
            } else if !skipped_folder(&path) {
                pending.push(path);
            }
        }
    }
    // Files the scenes and prefabs name that are not in the project.
    for path in files.iter().filter(|f| f.extension().is_some_and(|e| e == bayleaf_scene::doc::EXTENSION || e == crate::prefab_cmds::PREFAB_EXTENSION)) {
        let shown = relative(&project.join(path));
        for (severity, message) in scene_findings(session, &project, path, &shown, platform) {
            found(severity, message, Some(shown.clone()));
        }
    }
    // Scenes listing a pack the project does not name (the game cannot load them), files a scene
    // uses that none of its packs nor the base holds, and packs no scene uses.
    for finding in crate::packs::check(&project, &crate::packs::packs_of(session))? {
        let severity = match finding.severity {
            crate::packs::Severity::Error => Severity::Error,
            crate::packs::Severity::Warning => Severity::Warning,
            crate::packs::Severity::Note => Severity::Note,
        };
        findings.push(Finding { severity, message: finding.message, file: finding.scene, fix: None });
    }
    // Files the game's files name outside the project: the game takes only the project's files.
    findings.extend(crate::outside_files::export_findings(&project, files.iter().map(|path| slashed(path))));
    findings.extend(crate::game_text::export_findings(session));
    findings.extend(crate::language_files::export_findings(session));
    findings.extend(crate::font_cmds::export_findings(session));
    if mode == ScriptMode::Native && !scripts.iter().any(|s| s.runs == ScriptMode::Native) {
        let message =
            "There is no Rust script with its source in the project, so Native builds a player that runs the scripts as Compiled to machine code does.";
        findings.push(Finding { severity: Severity::Note, message: message.to_owned(), file: None, fix: None });
    }
    // Native's warning already says what it gives up.
    if mode != ScriptMode::Native && findings.iter().all(|f| f.severity != Severity::Error) {
        findings.push(Finding { severity: Severity::Note, message: mode.summary().to_owned(), file: None, fix: None });
    }
    let ready = findings.iter().all(|f| f.severity != Severity::Error);
    Ok(Report { platform, mode, ready, findings, scripts, files: files.len(), start_scene: choice.start, scenes, web_player })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackParams {
    pack: String,
    folder: PathBuf,
    #[serde(default)]
    platform: Option<Platform>,
    #[serde(default)]
    mode: Option<ScriptMode>,
}

fn export_pack_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    exportable(session).map_err(CommandError::Said)?;
    let p: PackParams = parse(params)?;
    if p.pack == crate::packs::BASE {
        return Err(CommandError::BadParams(format!("{} goes with the game: export the game (project.export)", crate::packs::BASE)));
    }
    let platform = p.platform.unwrap_or_else(Platform::current);
    if platform == Platform::Web {
        return Err(CommandError::Said(crate::msg!("a game for the web does not look for packs added later: its files are one pack")));
    }
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let project = session.allowed(&project, Access::Read)?;
    let file = format!("{}.{}", p.pack, crate::pack::PACK_EXTENSION);
    let out = session.allowed(&p.folder.join(&file), Access::Write)?;
    if out.starts_with(&project) {
        return Err(CommandError::Said(crate::msg!("write the pack outside its project folder")));
    }
    let packs = project_packs(&project);
    if packs.list.is_empty() {
        return Err(CommandError::Said(crate::msg!("the project has no packs: name one in Project Settings > Packs")));
    }
    let errors: Vec<String> =
        crate::packs::check(&project, &packs)?.into_iter().filter(|f| f.severity == crate::packs::Severity::Error).map(|f| f.message).collect();
    if !errors.is_empty() {
        return Err(CommandError::Said(crate::msg!("the pack cannot be exported yet: {errors}", errors = errors.join(" "))));
    }
    let mode = p.mode.unwrap_or_else(|| chosen_mode(session, platform));

    // The game's files as the export takes them, split into packs as it splits them, so the pack is
    // the one a whole export would write.
    let stop = AtomicBool::new(false);
    let mut steps = Steps { report: &mut |_| {}, stop: &stop };
    let choice = scene_choice(&project);
    let GameFiles { used: files, .. } = game_files(&project, &choice)?;
    let compiled = compiled_scripts(&project, &files, &mut steps)?;
    let left_out: Vec<PathBuf> = if mode == ScriptMode::Native {
        crate::native_export::sources(&project, &files).iter().map(|s| PathBuf::from(&s.module)).collect()
    } else {
        Vec::new()
    };
    let packed = packed_files(&project, &files, &compiled, (platform, mode, &choice.start), &left_out, &mut steps)?;
    let split = split_packs(&project, packed)?;
    let pack = split.named.iter().find(|n| n.name == p.pack).ok_or_else(|| {
        let names: Vec<&str> = split.named.iter().map(|n| n.name.as_str()).collect();
        CommandError::BadParams(format!("the project has no pack named {:?}; its packs are {}", p.pack, names.join(", ")))
    })?;
    let meta = crate::pack::Meta {
        name: pack.name.clone(),
        version: pack.version,
        game: game_name(&project),
        builds_on: pack.builds_on.clone(),
        scenes: scenes_of(&pack.files),
        shared: pack.shared,
        ..crate::pack::Meta::default()
    };
    let (bytes, meta) = pack_step(&mut steps, &meta, &pack.files, 0, pack.files.len(), &file)?;
    let replaced = out.is_file();
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CommandError::Said(crate::msg!("cannot make {folder}: {e}", folder = parent.display(), e = e)))?;
    }
    std::fs::write(&out, &bytes).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = out.display(), e = e)))?;
    let said = crate::msg!("Exported the pack {name} (version {version}) to {path}.", name = meta.name, version = meta.version, path = out.display());
    session.say(crate::Level::Info, said);
    Ok(json!({
        "path": out,
        "name": meta.name,
        "version": meta.version,
        "hash": meta.hash,
        "bytes": bytes.len(),
        "files": pack.files.len(),
        "scenes": meta.scenes,
        "buildsOn": meta.builds_on,
        "shared": meta.shared,
        "replaced": replaced,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckParams {
    #[serde(default)]
    platform: Option<Platform>,
    #[serde(default)]
    mode: Option<ScriptMode>,
    #[serde(default)]
    player: Option<PathBuf>,
}

fn check_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CheckParams = parse(params)?;
    let platform = p.platform.unwrap_or_else(Platform::current);
    let mode = p.mode.unwrap_or_else(|| chosen_mode(session, platform));
    let report = check(session, platform, mode, p.player.as_deref())?;
    serde_json::to_value(report).map_err(|e| CommandError::Failed(e.to_string()))
}

/// The project of the game exported with `program`: its pack (`embedded` in a native player, else
/// `game.pack` beside the program) read into memory as a `game` folder beside it; else a `game`
/// folder there, as older exports wrote.
pub fn packaged_game(program: &Path, embedded: Option<&[u8]>) -> Result<PathBuf, String> {
    let dir = program.parent().ok_or("the program has no folder")?;
    let game = dir.join(GAME_FOLDER);
    let beside = dir.join(crate::pack::PACK_FILE);
    let mut base = None;
    if let Some(bytes) = embedded {
        crate::pack::mount(&game, bytes)?;
        base = crate::pack::meta_in(bytes)?;
    } else if beside.is_file() {
        // Its table of contents now, each file when the game asks for it.
        crate::pack::mount_file(&game, &beside)?;
        base = crate::pack::open_file(&beside)?.and_then(|o| o.meta);
    }
    let project = crate::project_cmds::project_file_in(&game).ok_or_else(|| "no game was exported beside this program".to_owned())?;
    // The packs beside it (exported with it and installed later), and those the start scene needs
    // loaded before it is read.
    let folder = dir.join(crate::pack::PACKS_FOLDER);
    if folder.is_dir() {
        let file = crate::project_cmds::ProjectFile::read(&project).map_err(|e| e.to_string())?;
        crate::pack::offer(&game, &folder, &file.packs, base.as_ref())?;
        crate::pack::load_for_scene(&game, &file.main_scene)?;
    }
    Ok(project)
}

//! Open documents whose files another program changed (`docs/automation.md`, "Files changed on
//! disk"). The scene, each prefab open on its own (the innermost, and those it was opened from,
//! which wait underneath), the open graphs and the open timeline each keep what their file held
//! when they were opened or last saved ([`OnDisk`]): its time and size, and a hash of its bytes, so
//! the editor's own saves never count and two writes within one tick of a coarse clock still do.
//! So do the files saved with the scene: the Terrains' height maps the session holds
//! ([`crate::terrain_cmds`]) and the files plugins keep until saving ([`crate::plugins::held`]).
//!
//! - `edit.changedOnDisk` lists the open documents whose files changed since.
//! - `edit.reloadFromDisk` reads one again in place of what is open. Its undo steps go: they were
//!   made on what it held before, and would not apply to what it holds now.
//! - `edit.keepMine` keeps what is open: the file as it is now counts as seen, so the next save
//!   writes over it.
//! - Saving a document to its own file is refused while the file changed since, unless forced
//!   ([`crate::CommandError::ChangedOnDisk`]).

use std::path::{Path, PathBuf};

use bayleaf_core::files::{OnDisk, Since};
use bayleaf_scene::Scene;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Doc, Level, Mutates, Prompt, Session, Snapshot, always, not_playing, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, enabled, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled, run };
    vec![
        spec(
            "edit.changedOnDisk",
            "Files Changed on Disk",
            "none; returns {changed: [{kind, id?, depth?, path, dirty, underneath, version}]}: the open documents (kind scene, prefab, \
             graph with its id, or timeline) and the files saved with the scene (kind terrain: a height map the session holds; kind \
             pluginFile: a file a plugin keeps until saving, which always has unsaved changes) whose files another program changed \
             since they were opened, read or last saved. dirty: it has unsaved changes here; underneath: the scene, or a prefab (with \
             its depth, 0 the first opened), waits under the prefab open in front of it, and is looked at again after going back; \
             version: the same text for the same file contents, while this program runs. Asks each file's time and size, and reads \
             it only when they differ or are too new to trust",
            always,
            changed_on_disk,
        ),
        spec(
            "edit.reloadFromDisk",
            "Reload from Disk",
            "{kind, id?, path?, discard?}: reads the document (kind scene, prefab (the innermost one open), graph with its id, or \
             timeline) again from its file, in place of what is open; its undo and redo steps go. Kind terrain or pluginFile with the \
             path edit.changedOnDisk gives: lets go of the height map (its sculpting's undo steps go) or the plugin's kept file, so \
             the file is read as it is. Refuses unsaved changes unless discard. Returns {kind, path, warnings}",
            not_playing,
            reload_from_disk,
        ),
        spec(
            "edit.keepMine",
            "Keep Mine",
            "{kind, id?, path?}: keeps the document (or with kind terrain or pluginFile, the height map or kept file at path) as it \
             is open although its file changed on disk: the file as it is now counts as seen, it has unsaved changes, and the next \
             save writes over the file",
            not_playing,
            keep_mine,
        ),
    ]
}

/// An open document that has a file, or a file saved with the scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// The scene (also while it waits under an open prefab).
    Scene,
    /// The innermost prefab open on its own.
    Prefab,
    /// A prefab open on its own that waits under another opened from it, by its depth (0: the
    /// first opened).
    Underneath(usize),
    /// An open graph, by its id.
    Graph(u64),
    /// The open timeline.
    Timeline,
    /// A Terrain's height map the session holds, by its full path; saved with the scene.
    Terrain(PathBuf),
    /// A file a plugin keeps until the scene is saved, by its full path.
    PluginFile(PathBuf),
}

impl Held {
    fn kind(&self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Prefab | Self::Underneath(_) => "prefab",
            Self::Graph(_) => "graph",
            Self::Timeline => "timeline",
            Self::Terrain(_) => "terrain",
            Self::PluginFile(_) => "pluginFile",
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::Graph(id) => json!({ "kind": self.kind(), "id": id }),
            Self::Underneath(depth) => json!({ "kind": self.kind(), "depth": depth }),
            Self::Terrain(path) | Self::PluginFile(path) => json!({ "kind": self.kind(), "path": path }),
            _ => json!({ "kind": self.kind() }),
        }
    }
}

/// An open document whose file another program changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub held: Held,
    pub path: PathBuf,
    /// It has unsaved changes here.
    pub dirty: bool,
    /// The scene, waiting under an open prefab: it is read again after going back.
    pub underneath: bool,
    /// The same for the same file contents, while this program runs.
    pub version: u64,
}

impl Changed {
    fn json(&self) -> Value {
        let mut out = self.held.json();
        out["path"] = json!(self.path);
        out["dirty"] = json!(self.dirty);
        out["underneath"] = json!(self.underneath);
        out["version"] = json!(format!("{:016x}", self.version));
        out
    }
}

/// One spelling per file, to tell whether a save goes to a document's own file.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || canonical(a) == canonical(b)
}

/// The file's name, as messages name it.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The scene file at `path`, and what it held.
pub(crate) fn read_scene(path: &Path) -> Result<(Scene, OnDisk), CommandError> {
    let (bytes, disk) = OnDisk::read(path).map_err(|e| CommandError::Failed(format!("cannot read {}: {e}", path.display())))?;
    let text = String::from_utf8(bytes).map_err(|e| CommandError::Failed(format!("cannot read {}: {e}", path.display())))?;
    Ok((Scene::from_text(&text)?, disk))
}

/// Writes `scene` to `path` through a temporary file, so a failed write keeps the old file; what
/// the file holds now.
pub(crate) fn write_scene_file(scene: &Scene, path: &Path) -> Result<OnDisk, CommandError> {
    let text = scene.to_text();
    let tmp = path.with_extension("bscene.tmp");
    std::fs::write(&tmp, &text).map_err(|e| CommandError::Failed(format!("cannot write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| CommandError::Failed(format!("cannot replace {}: {e}", path.display())))?;
    Ok(OnDisk::written(path, text.as_bytes()))
}

/// Refuses to write over `path` when another program changed it since `disk` was taken.
pub(crate) fn refuse_changed(disk: &mut Option<OnDisk>, path: &Path) -> Result<(), CommandError> {
    match disk.as_mut().map(|d| d.check(path)) {
        Some(Since::Changed(_)) => Err(CommandError::ChangedOnDisk(crate::msg!(
            "{file} changed on disk since it was opened or last saved: another program wrote it. Read it again (edit.reloadFromDisk), or save with force to write over it",
            file = file_name(path)
        ))),
        _ => Ok(()),
    }
}

/// What each open document with a file knows its file held, with the file.
fn known(session: &mut Session) -> Vec<(PathBuf, &mut Option<OnDisk>)> {
    let base = session.script_dir();
    let mut out: Vec<(PathBuf, &mut Option<OnDisk>)> = Vec::new();
    if let Some(path) = session.scene_path.clone() {
        out.push((path, &mut session.scene_disk));
    }
    for edit in &mut session.prefab_edits {
        out.push((base.join(&edit.source), &mut edit.disk));
    }
    for doc in session.graph.iter_mut().chain(session.other_graphs.iter_mut()) {
        if let Some(path) = doc.path.clone() {
            out.push((path, &mut doc.disk));
        }
    }
    if let Some(doc) = session.timeline.as_mut()
        && let Some(path) = doc.path.clone()
    {
        out.push((path, &mut doc.disk));
    }
    out
}

/// Writes `bytes` to a project file for a command of the engine's own (names mended after a
/// move): an open document whose file it is, and that held what its document knows, knows the
/// new bytes, so the write does not count as another program's. One whose file another program
/// changed before stays changed.
pub(crate) fn write_own(session: &mut Session, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut kept: Vec<&mut Option<OnDisk>> = Vec::new();
    for (file, disk) in known(session) {
        if same_file(&file, path) && disk.as_mut().is_some_and(|d| d.check(path) == Since::Same) {
            kept.push(disk);
        }
    }
    std::fs::write(path, bytes)?;
    for disk in kept {
        *disk = Some(OnDisk::written(path, bytes));
    }
    Ok(())
}

/// The open documents whose files another program changed since they were opened or last saved.
/// A file that is gone is not one: saving writes it again.
pub fn changed(session: &mut Session) -> Vec<Changed> {
    let mut out = Vec::new();
    if let (Some(path), Some(disk)) = (session.scene_path.clone(), session.scene_disk.as_mut())
        && let Since::Changed(version) = disk.check(&path)
    {
        let (dirty, underneath) = match session.prefab_edits.first() {
            Some(edit) => (edit.underneath_dirty(), true),
            None => (session.dirty, false),
        };
        out.push(Changed { held: Held::Scene, path, dirty, underneath, version });
    }
    let base = session.script_dir();
    // Each prefab open on its own: the innermost, and those it was opened from, which wait
    // underneath it with whether they have unsaved changes (kept by the edit in front of each).
    let open = session.prefab_edits.len();
    for depth in 0..open {
        let dirty = match session.prefab_edits.get(depth + 1) {
            Some(front) => front.underneath_dirty(),
            None => session.dirty,
        };
        let edit = &mut session.prefab_edits[depth];
        let Some(disk) = edit.disk.as_mut() else { continue };
        let path = base.join(&edit.source);
        if let Since::Changed(version) = disk.check(&path) {
            let innermost = depth + 1 == open;
            let held = if innermost { Held::Prefab } else { Held::Underneath(depth) };
            out.push(Changed { held, path, dirty, underneath: !innermost, version });
        }
    }
    let mut graphs: Vec<Changed> = session
        .graph
        .iter_mut()
        .chain(session.other_graphs.iter_mut())
        .filter_map(|doc| {
            let path = doc.path.clone()?;
            match doc.disk.as_mut()?.check(&path) {
                Since::Changed(version) => Some(Changed { held: Held::Graph(doc.id), path, dirty: doc.dirty, underneath: false, version }),
                _ => None,
            }
        })
        .collect();
    graphs.sort_by_key(|c| match c.held {
        Held::Graph(id) => id,
        _ => 0,
    });
    out.extend(graphs);
    if let Some(doc) = session.timeline.as_mut()
        && let (Some(path), Some(disk)) = (doc.path.clone(), doc.disk.as_mut())
        && let Since::Changed(version) = disk.check(&path)
    {
        out.push(Changed { held: Held::Timeline, path, dirty: doc.dirty, underneath: false, version });
    }
    for (path, dirty, version) in crate::terrain_cmds::changed_maps(session) {
        out.push(Changed { held: Held::Terrain(path.clone()), path, dirty, underneath: false, version });
    }
    // A kept file always differs from its file: it has unsaved changes.
    for (path, version) in crate::plugins::held::changed(session) {
        out.push(Changed { held: Held::PluginFile(path.clone()), path, dirty: true, underneath: false, version });
    }
    out
}

/// Refuses saving the scene (or with `prefab`, the prefab open on its own) while a file saved with
/// it, a height map or a file a plugin keeps, changed on disk since it was read or kept.
pub(crate) fn refuse_changed_with_scene(session: &Session, prefab: bool) -> Result<(), CommandError> {
    if prefab {
        crate::terrain_cmds::refuse_changed(session, Some(&crate::terrain_cmds::kept_paths(session)))?;
        crate::plugins::held::refuse_changed(session, Some(&crate::plugins::held::prefab_paths(session)))
    } else {
        crate::terrain_cmds::refuse_changed(session, None)?;
        crate::plugins::held::refuse_changed(session, None)
    }
}

/// Reads again each open document whose file changed and that has no unsaved changes, saying so
/// in the console: what a session an agent drives does before each of its commands, so it never
/// edits an old copy of a file the editor saved. Gives those read again, and those that wait
/// because they have unsaved changes here (their next save is refused unless forced).
pub fn follow(session: &mut Session) -> (Vec<Changed>, Vec<Changed>) {
    if session.is_playing() {
        return (Vec::new(), Vec::new());
    }
    let (mut read, mut waiting) = (Vec::new(), Vec::new());
    for changed in changed(session) {
        if changed.dirty || changed.underneath {
            waiting.push(changed);
            continue;
        }
        match reload(session, &changed.held) {
            Ok(_) => read.push(changed),
            Err(error) => {
                session.log(Level::Error, error.to_string());
                waiting.push(changed);
            }
        }
    }
    (read, waiting)
}

fn changed_on_disk(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = parse(params)?;
    let changed: Vec<Value> = changed(session).iter().map(Changed::json).collect();
    Ok(json!({ "changed": changed }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeldParams {
    kind: String,
    #[serde(default)]
    id: Option<u64>,
    /// A prefab's depth, as `edit.changedOnDisk` gives it for one waiting underneath.
    #[serde(default)]
    depth: Option<usize>,
    /// A height map's or a kept file's path, as `edit.changedOnDisk` gives it (or relative to the
    /// project folder).
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    discard: bool,
}

impl HeldParams {
    fn held(&self, session: &Session) -> Result<Held, CommandError> {
        if self.id.is_some() && self.kind != "graph" {
            return Err(CommandError::BadParams("only a graph is named by an id".to_owned()));
        }
        if self.path.is_some() && !matches!(self.kind.as_str(), "terrain" | "pluginFile") {
            return Err(CommandError::BadParams("only a height map (terrain) or a plugin's kept file (pluginFile) is named by a path".to_owned()));
        }
        if self.depth.is_some() && self.kind != "prefab" {
            return Err(CommandError::BadParams("only a prefab is named by a depth".to_owned()));
        }
        let path = || {
            let given = self.path.as_ref().ok_or_else(|| CommandError::BadParams(format!("a {} is named by its path (edit.changedOnDisk)", self.kind)))?;
            Ok::<PathBuf, CommandError>(session.script_dir().join(given))
        };
        let held = match (self.kind.as_str(), self.id) {
            ("scene", None) => Held::Scene,
            ("prefab", None) => match self.depth {
                Some(depth) if depth + 1 < session.prefab_edits.len() => Held::Underneath(depth),
                Some(depth) if depth + 1 > session.prefab_edits.len() => {
                    return Err(CommandError::BadParams(format!("no prefab is open at depth {depth}")));
                }
                _ => Held::Prefab,
            },
            ("graph", Some(id)) => Held::Graph(id),
            ("timeline", None) => Held::Timeline,
            ("terrain", None) => {
                let given = path()?;
                let held = crate::terrain_cmds::held_paths(session);
                Held::Terrain(
                    held.into_iter()
                        .find(|p| same_file(p, &given))
                        .ok_or_else(|| CommandError::BadParams(format!("no height map {} is held", given.display())))?,
                )
            }
            ("pluginFile", None) => {
                let given = path()?;
                let kept = crate::plugins::held::unsaved(session);
                Held::PluginFile(
                    kept.into_iter().find(|p| same_file(p, &given)).ok_or_else(|| CommandError::BadParams(format!("no plugin keeps {}", given.display())))?,
                )
            }
            ("graph", None) => return Err(CommandError::BadParams("a graph is named by its id (graph.list)".to_owned())),
            _ => return Err(CommandError::BadParams("kind is scene, prefab, graph, timeline, terrain or pluginFile".to_owned())),
        };
        // The document must be open, with a file.
        held_path(session, &held)?;
        Ok(held)
    }
}

/// The file of `held`, and whether it has unsaved changes; refused for one not open or without a
/// file, and for the scene, or a prefab, while a prefab is open in front of it.
fn held_path(session: &Session, held: &Held) -> Result<(PathBuf, bool), CommandError> {
    let no_file = || CommandError::Said(crate::msg!("it has no file yet"));
    match held {
        Held::Scene => {
            session.no_prefab_open("the scene waits underneath")?;
            Ok((session.scene_path.clone().ok_or_else(no_file)?, session.dirty))
        }
        Held::Prefab => {
            let edit = session.prefab_edits.last().ok_or_else(|| CommandError::Said(crate::msg!("no prefab is open")))?;
            Ok((session.script_dir().join(&edit.source), session.dirty))
        }
        Held::Graph(id) => {
            let doc = session.graph_by_id(*id).ok_or_else(|| CommandError::BadParams(format!("no open graph has id {id}")))?;
            Ok((doc.path.clone().ok_or_else(no_file)?, doc.dirty))
        }
        Held::Timeline => {
            let doc = session.timeline.as_ref().ok_or_else(|| CommandError::Failed(crate::timeline_cmds::NO_TIMELINE.to_owned()))?;
            Ok((doc.path.clone().ok_or_else(no_file)?, doc.dirty))
        }
        Held::Underneath(_) => Err(CommandError::Said(crate::msg!("the prefab waits underneath the one open in front of it: go back to it first"))),
        Held::Terrain(path) => {
            let dirty =
                crate::terrain_cmds::map_dirty(session, path).ok_or_else(|| CommandError::BadParams(format!("no height map {} is held", path.display())))?;
            Ok((path.clone(), dirty))
        }
        Held::PluginFile(path) => {
            if !crate::plugins::held::is_kept(session, path) {
                return Err(CommandError::BadParams(format!("no plugin keeps {}", path.display())));
            }
            Ok((path.clone(), true))
        }
    }
}

fn reload_from_disk(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: HeldParams = parse(params)?;
    let held = p.held(session)?;
    let (path, dirty) = held_path(session, &held)?;
    if dirty && !p.discard {
        return Err(CommandError::Said(crate::msg!(
            "{file} has unsaved changes here: reload it with discard to lose them, or keep them (edit.keepMine)",
            file = file_name(&path)
        )));
    }
    let warnings = reload(session, &held)?;
    let mut out = held.json();
    out["path"] = json!(path);
    out["warnings"] = json!(warnings);
    Ok(out)
}

/// Reads `held` again from its file in place of what is open, dropping its undo and redo steps,
/// and says so in the console. The problems with files inside it are returned.
fn reload(session: &mut Session, held: &Held) -> Result<Vec<String>, CommandError> {
    let (path, _) = held_path(session, held)?;
    let path = session.allowed(&path, Access::Read)?;
    let warnings = match held {
        Held::Scene => {
            let (scene, disk) = read_scene(&path)?;
            session.replace_scene(scene, Some(path.clone()), Some(disk))
        }
        Held::Prefab => crate::prefab_cmds::reload(session)?,
        Held::Graph(id) => {
            let id = *id;
            let doc = session.graph_by_id(id).ok_or_else(|| CommandError::BadParams(format!("no open graph has id {id}")))?;
            let catalog = doc.catalog().ok_or_else(|| CommandError::Said(crate::msg!("unknown graph domain")))?;
            let (graph, dropped, disk) = crate::graph_cmds::read_graph(&path, catalog)?;
            let dirty = !dropped.is_empty();
            if let Some(doc) = session.graph.iter_mut().chain(session.other_graphs.iter_mut()).find(|g| g.id == id) {
                doc.graph = graph;
                doc.dirty = dirty;
                doc.disk = Some(disk);
            }
            session.forget(|s| matches!(s, Snapshot::Graph(graph, _) if *graph == id));
            if !dirty {
                session.mark_saved(Doc::Graph(id));
            }
            dropped
        }
        Held::Timeline => {
            crate::timeline_cmds::reload(session)?;
            Vec::new()
        }
        // Refused by held_path.
        Held::Underneath(_) => Vec::new(),
        Held::Terrain(_) => {
            crate::terrain_cmds::reload_map(session, &path)?;
            Vec::new()
        }
        Held::PluginFile(_) => {
            crate::plugins::held::reload_file(session, &path)?;
            Vec::new()
        }
    };
    session.say(Level::Info, crate::msg!("{file} changed on disk and was reloaded", file = file_name(&path)));
    Ok(warnings)
}

fn keep_mine(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: HeldParams = parse(params)?;
    if p.discard {
        return Err(CommandError::BadParams("keepMine keeps the changes here; it takes no discard".to_owned()));
    }
    let held = p.held(session)?;
    let (path, _) = held_path(session, &held)?;
    let path = session.allowed(&path, Access::Read)?;
    match held {
        Held::Terrain(_) => {
            crate::terrain_cmds::keep_map(session, &path)?;
            let mut out = held.json();
            out["path"] = json!(path);
            return Ok(out);
        }
        Held::PluginFile(_) => {
            crate::plugins::held::keep_mine(session, &path)?;
            let mut out = held.json();
            out["path"] = json!(path);
            return Ok(out);
        }
        _ => {}
    }
    let (_, disk) = OnDisk::read(&path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    // What is open no longer matches its file: it has unsaved changes, and no undo or redo takes
    // it back to a saved state.
    let unsaved = session.fresh_serial();
    match held {
        Held::Scene => {
            session.scene_disk = Some(disk);
            session.dirty = true;
            session.saved.insert(Doc::Scene, unsaved);
        }
        Held::Prefab => {
            if let Some(edit) = session.prefab_edits.last_mut() {
                edit.disk = Some(disk);
            }
            session.dirty = true;
            session.saved.insert(Doc::Scene, unsaved);
        }
        Held::Graph(id) => {
            if let Some(doc) = session.graph.iter_mut().chain(session.other_graphs.iter_mut()).find(|g| g.id == id) {
                doc.disk = Some(disk);
                doc.dirty = true;
            }
            session.saved.insert(Doc::Graph(id), unsaved);
        }
        Held::Timeline => {
            if let Some(doc) = session.timeline.as_mut() {
                doc.disk = Some(disk);
                doc.dirty = true;
            }
            session.saved.insert(Doc::Timeline, unsaved);
        }
        // Refused by held_path, or kept above.
        Held::Underneath(_) | Held::Terrain(_) | Held::PluginFile(_) => {}
    }
    let mut out = held.json();
    out["path"] = json!(path);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use crate::{CommandError, CommandRegistry, Session};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bayleaf-disk-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Another program writes `bytes` to `path`, keeping the file's time and so also within one
    /// tick of a coarse clock (16 ms on Windows, 2 s on FAT) of the editor's own write.
    fn written_by_another(path: &Path, bytes: &[u8]) {
        let time = std::fs::metadata(path).unwrap().modified().unwrap();
        std::fs::write(path, bytes).unwrap();
        std::fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    /// The text of a scene file holding one object named `name`.
    fn scene_text(registry: &CommandRegistry, name: &str) -> String {
        let mut other = Session::default();
        registry.execute(&mut other, "scene.object.create", &json!({ "name": name })).unwrap();
        other.scene().to_text()
    }

    fn changed(registry: &CommandRegistry, session: &mut Session) -> Vec<Value> {
        registry.execute(session, "edit.changedOnDisk", &Value::Null).unwrap()["changed"].as_array().unwrap().clone()
    }

    fn names(session: &Session) -> Vec<String> {
        let scene = session.scene();
        scene.children(None).iter().filter_map(|id| scene.name(*id).map(str::to_owned)).collect()
    }

    #[test]
    fn an_outside_write_is_seen_even_in_the_same_tick_and_the_editor_s_own_save_is_not() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("seen");
        let file = dir.join("main.bscene");
        std::fs::write(&file, scene_text(&registry, "Ours")).unwrap();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.open", &json!({ "path": file })).unwrap();
        assert!(changed(&registry, &mut session).is_empty(), "just opened");
        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Mine" })).unwrap();
        registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
        assert!(changed(&registry, &mut session).is_empty(), "the editor's own save is no outside change");

        // Same size and time as the editor's save: only the bytes tell.
        let ours = std::fs::read_to_string(&file).unwrap();
        written_by_another(&file, ours.replace("Mine", "Them").as_bytes());
        let seen = changed(&registry, &mut session);
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!((seen[0]["kind"].as_str(), seen[0]["dirty"].as_bool()), (Some("scene"), Some(false)));
        assert!(changed(&registry, &mut session)[0]["version"] == seen[0]["version"], "the same file, the same version");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_scene_without_unsaved_changes_reloads_and_its_undo_steps_go() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("reload");
        let file = dir.join("main.bscene");
        std::fs::write(&file, scene_text(&registry, "Ours")).unwrap();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.open", &json!({ "path": file })).unwrap();
        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Saved" })).unwrap();
        registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
        assert!(session.can_undo());

        written_by_another(&file, scene_text(&registry, "Theirs").as_bytes());
        let (read, waiting) = super::follow(&mut session);
        assert_eq!((read.len(), waiting.len()), (1, 0));
        assert_eq!(names(&session), ["Theirs"]);
        assert!(!session.is_dirty() && !session.can_undo() && !session.can_redo(), "a reload is a fresh start: no undo back into the old copy");
        assert!(session.console().iter().any(|l| l.text == "main.bscene changed on disk and was reloaded"), "the console says so");
        assert!(changed(&registry, &mut session).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn saving_over_a_changed_file_is_refused_unless_forced() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("refused");
        let file = dir.join("main.bscene");
        std::fs::write(&file, scene_text(&registry, "Ours")).unwrap();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.open", &json!({ "path": file })).unwrap();
        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Mine" })).unwrap();
        let theirs = scene_text(&registry, "Theirs");
        written_by_another(&file, theirs.as_bytes());

        // Unsaved changes here: nothing is read again by itself, and nothing written over.
        let (read, waiting) = super::follow(&mut session);
        assert_eq!((read.len(), waiting.len()), (0, 1));
        assert!(matches!(registry.execute(&mut session, "scene.save", &Value::Null), Err(CommandError::ChangedOnDisk(_))));
        assert!(matches!(registry.execute(&mut session, "scene.saveAs", &json!({ "path": file })), Err(CommandError::ChangedOnDisk(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs, "their work stays");
        assert!(registry.execute(&mut session, "edit.reloadFromDisk", &json!({ "kind": "scene" })).is_err(), "unsaved changes need discard");
        assert!(session.is_dirty());

        registry.execute(&mut session, "scene.save", &json!({ "force": true })).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Mine"));
        assert!(changed(&registry, &mut session).is_empty() && !session.is_dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keep_mine_lets_the_next_save_write_over_and_reload_with_discard_takes_theirs() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("keep");
        let file = dir.join("main.bscene");
        std::fs::write(&file, scene_text(&registry, "Ours")).unwrap();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.open", &json!({ "path": file })).unwrap();
        written_by_another(&file, scene_text(&registry, "Theirs").as_bytes());
        registry.execute(&mut session, "edit.keepMine", &json!({ "kind": "scene" })).unwrap();
        assert!(session.is_dirty(), "what is open no longer matches the file");
        assert!(changed(&registry, &mut session).is_empty());
        registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Ours"));

        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Mine" })).unwrap();
        written_by_another(&file, scene_text(&registry, "Theirs").as_bytes());
        registry.execute(&mut session, "edit.reloadFromDisk", &json!({ "kind": "scene", "discard": true })).unwrap();
        assert_eq!(names(&session), ["Theirs"]);
        assert!(!session.is_dirty() && !session.can_undo());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn graphs_timelines_and_prefabs_are_seen_refused_and_reloaded_too() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("documents");
        let mut session = Session::default();
        let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);

        // A graph.
        let material = dir.join("look.bmaterial");
        let graph = run(&mut session, "graph.new", json!({ "domain": "material" })).unwrap()["id"].as_u64().unwrap();
        run(&mut session, "graph.save", json!({ "path": material })).unwrap();
        let mut other = Session::default();
        run(&mut other, "graph.new", json!({ "domain": "material" })).unwrap();
        run(&mut other, "graph.node.add", json!({ "kind": "number", "position": [0, 0] })).unwrap();
        let theirs = other.graph().unwrap().graph.to_json();
        written_by_another(&material, theirs.as_bytes());
        run(&mut session, "graph.node.add", json!({ "kind": "number", "position": [5, 5] })).unwrap();
        let seen = changed(&registry, &mut session);
        assert_eq!((seen[0]["kind"].as_str(), seen[0]["id"].as_u64()), (Some("graph"), Some(graph)));
        assert!(matches!(run(&mut session, "graph.save", Value::Null), Err(CommandError::ChangedOnDisk(_))));
        run(&mut session, "edit.reloadFromDisk", json!({ "kind": "graph", "id": graph, "discard": true })).unwrap();
        assert_eq!(session.graph_by_id(graph).unwrap().graph.to_json(), theirs);
        assert!(!session.graph_by_id(graph).unwrap().dirty);

        // A timeline.
        let animation = dir.join("intro.btimeline");
        run(&mut session, "timeline.new", json!({ "cutscene": true, "path": animation })).unwrap();
        let mut other = Session::default();
        let theirs = dir.join("other.btimeline");
        run(&mut other, "timeline.new", json!({ "cutscene": true, "length": 4, "path": theirs })).unwrap();
        written_by_another(&animation, &std::fs::read(&theirs).unwrap());
        assert!(changed(&registry, &mut session).iter().any(|c| c["kind"] == "timeline" && c["dirty"] == false));
        assert!(matches!(run(&mut session, "timeline.save", json!({})), Err(CommandError::ChangedOnDisk(_))));
        run(&mut session, "edit.reloadFromDisk", json!({ "kind": "timeline" })).unwrap();
        assert!((session.timeline().unwrap().timeline.length - 4.0).abs() < 1e-6, "their length");
        run(&mut session, "timeline.save", json!({})).unwrap();

        // A prefab open on its own.
        run(&mut session, "scene.saveAs", json!({ "path": dir.join("main.bscene") })).unwrap();
        let made = run(&mut session, "scene.object.create", json!({ "name": "Box" })).unwrap();
        run(&mut session, "scene.prefab.create", json!({ "id": made["id"], "path": "box.bprefab" })).unwrap();
        run(&mut session, "prefab.open", json!({ "path": "box.bprefab" })).unwrap();
        let prefab = dir.join("box.bprefab");
        let text = std::fs::read_to_string(&prefab).unwrap();
        written_by_another(&prefab, text.replace("\"Box\"", "\"Bin\"").as_bytes());
        let seen = changed(&registry, &mut session);
        assert!(seen.iter().any(|c| c["kind"] == "prefab"), "{seen:?}");
        assert!(matches!(run(&mut session, "prefab.save", Value::Null), Err(CommandError::ChangedOnDisk(_))));
        assert!(run(&mut session, "edit.reloadFromDisk", json!({ "kind": "scene" })).is_err(), "the scene waits under the prefab");
        run(&mut session, "edit.reloadFromDisk", json!({ "kind": "prefab" })).unwrap();
        assert_eq!(names(&session), ["Bin"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A prefab opened from another waits underneath it: its file is looked at too, listed with its
    /// depth, and read again once the prefab in front of it closes.
    #[test]
    fn a_prefab_waiting_under_another_is_seen_and_read_again_after_going_back() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("nested");
        let mut session = Session::default();
        let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
        run(&mut session, "scene.saveAs", json!({ "path": dir.join("main.bscene") })).unwrap();
        for (name, file) in [("Box", "box.bprefab"), ("Lid", "lid.bprefab")] {
            let made = run(&mut session, "scene.object.create", json!({ "name": name })).unwrap();
            run(&mut session, "scene.prefab.create", json!({ "id": made["id"], "path": file })).unwrap();
        }
        run(&mut session, "prefab.open", json!({ "path": "box.bprefab" })).unwrap();
        run(&mut session, "prefab.open", json!({ "path": "lid.bprefab" })).unwrap();
        let outer = dir.join("box.bprefab");
        let text = std::fs::read_to_string(&outer).unwrap();
        written_by_another(&outer, text.replace("\"Box\"", "\"Bin\"").as_bytes());

        let seen = changed(&registry, &mut session);
        let waiting = seen.iter().find(|c| c["kind"] == "prefab").unwrap_or_else(|| panic!("the outer prefab is seen: {seen:?}"));
        assert_eq!((waiting["depth"].as_u64(), waiting["underneath"].as_bool(), waiting["dirty"].as_bool()), (Some(0), Some(true), Some(false)));
        let (read, _) = super::follow(&mut session);
        assert!(read.is_empty(), "not read while the lid stands in front of it");
        assert!(run(&mut session, "edit.reloadFromDisk", json!({ "kind": "prefab", "depth": 0 })).is_err(), "it waits underneath");
        assert_eq!(names(&session), ["Lid"]);

        run(&mut session, "prefab.close", Value::Null).unwrap();
        let (read, waiting) = super::follow(&mut session);
        assert_eq!((read.len(), waiting.len()), (1, 0), "back in front: read again, having no unsaved changes");
        assert_eq!(names(&session), ["Bin"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A rename mends the names in the files that name it, the open scene's too: the engine's own
    /// write, which is no outside change.
    #[test]
    fn a_file_mended_after_a_rename_is_no_outside_change() {
        let registry = CommandRegistry::with_builtins();
        let dir = folder("mended");
        std::fs::remove_dir_all(&dir).ok();
        let mut session = Session::default();
        registry.execute(&mut session, "project.new", &json!({ "path": dir })).unwrap();
        let scene = session.scene_path().unwrap().to_path_buf();
        assert!(std::fs::read_to_string(&scene).unwrap().contains("ground.bmaterial"), "the starter scene names the material");
        registry.execute(&mut session, "graph.open", &json!({ "path": dir.join("materials/ground.bmaterial") })).unwrap();
        registry.execute(&mut session, "asset.rename", &json!({ "path": "materials/ground.bmaterial", "name": "Grass" })).unwrap();
        assert!(std::fs::read_to_string(&scene).unwrap().contains("Grass.bmaterial"), "the scene file was mended");
        assert!(changed(&registry, &mut session).is_empty(), "{:?}", changed(&registry, &mut session));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_reload_outside_the_allowed_folders_is_refused() {
        let registry = CommandRegistry::with_builtins();
        let (dir, allowed) = (folder("confined"), folder("confined-root"));
        let file = dir.join("main.bscene");
        std::fs::write(&file, scene_text(&registry, "Ours")).unwrap();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.open", &json!({ "path": file })).unwrap();
        written_by_another(&file, scene_text(&registry, "Theirs").as_bytes());
        let roots = std::slice::from_ref(&allowed);
        session.set_confinement(Some(crate::confine::Confinement::new(roots, roots).unwrap()));
        assert!(registry.execute(&mut session, "edit.reloadFromDisk", &json!({ "kind": "scene" })).is_err());
        assert!(registry.execute(&mut session, "edit.keepMine", &json!({ "kind": "scene" })).is_err());
        assert_eq!(names(&session), ["Ours"], "nothing was read");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&allowed).ok();
    }
}

//! Where a file is used: every file of the project that names it, and where in that file (an
//! object's component field, a graph node's setting, a project setting). `asset.usages` lists them,
//! `asset.unused` lists the files nothing names, and the Project panel shows both.
//!
//! The index reads each file that can name others (the project's JSON files, glTF models, OBJ models
//! and their materials files) with the readers `crate::uses` walks with, and keeps what it found
//! with the file's size and time; looking again reads only the files that changed, so a big
//! project is read once and then only listed.
//!
//! Renaming or moving files and folders (`asset.rename`, `asset.move`) mends every file that names
//! them in the same command: each string naming a moved path is written with its new path, and
//! nothing else in the file changes (its format, version, layout and line endings stay as they
//! were). A model names its files beside it; such a name is written again relative to the model,
//! and one that would have to leave the model's folder is not mended but listed. The open scene and
//! graphs are mended in memory alike. Files outside the write roots that would need mending refuse
//! the move before anything moves.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::uses::{Step, inside, plain, relative_to};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Most files the index keeps; past it, a project is indexed in part.
pub const MAX_INDEXED: usize = 200_000;
/// Most usages one `asset.usages` lists, and most files one `asset.unused` lists.
pub const MAX_LISTED: usize = 10_000;
/// A file larger than this is not read for the files it names.
const MAX_READ_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "asset.usages",
            label: "Find Usages",
            menu: "",
            shortcut: "",
            params: "{path}: a file or folder of the project (relative to the project folder or absolute; it need not be there); returns {path, usages: [{file, where, kind, named, object?, node?}], truncated}: every project file that names it (for a folder, a file in it), relative to the project folder, with where (an object and its component field, a graph node and its setting, a project setting), the naming file's kind, the file named, and the object's id or the node's id when it is one. At most 10000",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: usages_command,
        },
        CommandSpec {
            id: "asset.unused",
            label: "Unused Files",
            menu: "",
            shortcut: "",
            params: "{folder?}: the files of the project (or of the folder, relative to the project folder) that no other file names: scenes, prefabs, materials, models, images, sounds, fonts and the other kinds a file can name. Left out: scripts (Rust and visual), game text, and scenes when the build takes every scene (Project Settings > Game names none). Returns {unused: [path], truncated}, relative to the project folder, at most 10000",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: unused_command,
        },
    ]
}

/// Whether `text` names a file of a kind a project file may name: those [`crate::uses`] follows,
/// and fonts and game text.
pub fn can_be_named(text: &str) -> bool {
    if text.is_empty() || text.len() > 1024 {
        return false;
    }
    let Some((_, extension)) = text.rsplit_once('.') else { return false };
    let extension = extension.to_ascii_lowercase();
    let extension = extension.as_str();
    crate::uses::NAMED_EXTENSIONS.contains(&extension)
        || bayleaf_render::assets::font::FONT_EXTENSIONS.contains(&extension)
        || bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&extension)
        || bayleaf_render::assets::MODEL_EXTENSIONS.contains(&extension)
        || bayleaf_scene::components::SOUND_EXTENSIONS.contains(&extension)
        || extension == bayleaf_scene::text::TEXT_EXTENSION
}

fn extension_of(file: &str) -> String {
    Path::new(file).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Whether a file of this name is read for the files it names.
pub(crate) fn reads_names(file: &str) -> bool {
    let extension = extension_of(file);
    names_beside(file) || crate::uses::JSON_EXTENSIONS.contains(&extension.as_str())
}

/// Whether a file names others relative to its own folder (a model and its materials file).
pub(crate) fn names_beside(file: &str) -> bool {
    matches!(extension_of(file).as_str(), "gltf" | "obj" | "mtl")
}

/// The folder of a project path (`""` at the top).
fn folder_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// `name` beside a file in `folder`, made plain; `None` outside the project.
fn beside(folder: &str, name: &str) -> Option<String> {
    plain(&if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") })
}

/// `target` as a file in `folder` names it: relative, beside it or below it; `None` when it would
/// have to leave the folder, as a model's files may not.
pub(crate) fn below(folder: &str, target: &str) -> Option<String> {
    if folder.is_empty() {
        return Some(target.to_owned());
    }
    target.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/')).filter(|rest| !rest.is_empty()).map(str::to_owned)
}

/// What kind of file a project file is, as the Project panel names it.
pub fn kind_of(path: &Path) -> &'static str {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("btileset") => "Tile Set",
        Some("btimeline") => "Keyframe Animation",
        Some("bterrain") => "Height Map",
        Some("benum") => "Enum",
        Some("mtl") => "Model Materials",
        _ => crate::asset_cmds::asset_kind(path),
    }
}

/// Where in a file a name is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Place {
    /// Said in words: `Crate > mesh.material`, `node 4 (texture) > image`, `settings.text.font`.
    pub text: String,
    /// The scene or prefab object naming it, by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// The graph node naming it, by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<u32>,
}

/// A file a file names, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The file named, relative to the project folder.
    pub file: String,
    pub place: Place,
}

/// The steps as a path: `settings.text.font`, `scripts[0].path`.
fn dotted(steps: &[Step]) -> String {
    let mut text = String::new();
    for step in steps {
        match step {
            Step::Key(key) => {
                if !text.is_empty() {
                    text.push('.');
                }
                text.push_str(key);
            }
            Step::Index(index) => text.push_str(&format!("[{index}]")),
        }
    }
    text
}

/// Where the steps lead in a JSON file, in words: a scene's or prefab's object and its component
/// field, a graph's node and its setting, else the path of keys.
fn describe(doc: &Value, steps: &[Step]) -> Place {
    let format = doc["format"].as_str().unwrap_or_default();
    match steps {
        [Step::Key(list), Step::Index(index), rest @ ..]
            if list == "objects" && (format == bayleaf_scene::doc::FORMAT || format == crate::prefab_cmds::PREFAB_FORMAT) =>
        {
            let object = &doc["objects"][*index];
            let name = object["components"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("object");
            let rest = match rest {
                [Step::Key(components), more @ ..] if components == "components" => more,
                other => other,
            };
            let text = if rest.is_empty() { name.to_owned() } else { format!("{name} > {}", dotted(rest)) };
            Place { text, object: object["id"].as_str().map(str::to_owned), node: None }
        }
        [Step::Key(list), Step::Index(index), rest @ ..] if list == "nodes" && format == bayleaf_graph::FORMAT => {
            let node = &doc["nodes"][*index];
            let id = node["id"].as_u64().and_then(|id| u32::try_from(id).ok());
            let kind = node["kind"].as_str().unwrap_or("node");
            let rest = match rest {
                [Step::Key(values), more @ ..] if values == "values" => more,
                other => other,
            };
            let head = match id {
                Some(id) => format!("node {id} ({kind})"),
                None => format!("node ({kind})"),
            };
            let text = if rest.is_empty() { head } else { format!("{head} > {}", dotted(rest)) };
            Place { text, object: None, node: id }
        }
        _ => Place { text: dotted(steps), object: None, node: None },
    }
}

/// The files `file` (relative to `project`) names, each with where, in the order found; a name
/// outside the project, and the file itself, are left out.
pub fn names_in(project: &Path, file: &str) -> Vec<Named> {
    let full = inside(project, file);
    if std::fs::metadata(&full).is_ok_and(|m| m.len() > MAX_READ_BYTES) {
        return Vec::new();
    }
    let folder = folder_of(file);
    let extension = extension_of(file);
    let read_json = || std::fs::read(&full).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let mut named: Vec<Named> = Vec::new();
    match extension.as_str() {
        "gltf" => {
            if let Some(value) = read_json() {
                for (place, uri) in crate::uses::gltf_names_at(&value) {
                    if let Some(target) = beside(folder, &uri.replace("%20", " ")) {
                        named.push(Named { file: target, place: Place { text: place, ..Place::default() } });
                    }
                }
            }
        }
        "obj" | "mtl" => {
            if let Ok(bytes) = std::fs::read(&full) {
                for (line, name) in crate::uses::obj_names_at(&String::from_utf8_lossy(&bytes)) {
                    if let Some(target) = beside(folder, &name) {
                        named.push(Named { file: target, place: Place { text: format!("line {line}"), ..Place::default() } });
                    }
                }
            }
        }
        e if crate::uses::JSON_EXTENSIONS.contains(&e) => {
            if let Some(value) = read_json() {
                let mut found = Vec::new();
                crate::uses::json_names_at(&value, &mut Vec::new(), true, &can_be_named, &mut found);
                for f in found {
                    if let Some(target) = plain(&f.text) {
                        named.push(Named { file: target, place: describe(&value, &f.steps) });
                    }
                }
            }
        }
        _ => {}
    }
    named.retain(|n| n.file != file);
    named
}

/// What the index keeps of one file.
#[derive(Clone, Debug)]
struct Indexed {
    len: u64,
    modified: Option<SystemTime>,
    /// It could be read (inside the read roots when it was looked at).
    read: bool,
    names: Arc<[Named]>,
}

/// One file naming another, as the index found it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// The file naming it, relative to the project folder.
    pub file: String,
    /// The file named (the one asked about, or a file in the folder asked about).
    pub named: String,
    /// The naming file's kind.
    pub kind: &'static str,
    #[serde(rename = "where")]
    pub place: Place,
}

/// Every file of a project and the files each names, kept between looks: looking again reads only
/// the files whose size or time changed.
#[derive(Clone, Debug, Default)]
pub struct UsageIndex {
    project: PathBuf,
    files: BTreeMap<String, Indexed>,
    /// By file named, each file naming it with the place of that name among its names; shared, so
    /// a copy of the index for another thread to look with is cheap.
    by_named: Arc<BTreeMap<String, Vec<(String, usize)>>>,
    /// The project held more files than the index keeps.
    truncated: bool,
    /// Files that may name others but could not be read (outside the read roots).
    unread: usize,
    /// How many files were read, for the tests.
    #[cfg(test)]
    reads: usize,
}

impl UsageIndex {
    /// Looks at the project's files again, reading those new or changed since the last look; a file
    /// `readable` refuses is listed but not read. Build folders and hidden ones are left out.
    pub fn refresh(&mut self, project: &Path, readable: &dyn Fn(&Path) -> bool) {
        if self.project != project {
            *self = Self { project: project.to_path_buf(), ..Self::default() };
        }
        let mut old = std::mem::take(&mut self.files);
        let mut changed = false;
        let (mut truncated, mut unread) = (false, 0);
        let mut pending = vec![project.to_path_buf()];
        'folders: while let Some(folder) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                // The type without following links, so a link cannot lead the walk round in a circle.
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    if !crate::export::skipped_folder(&path) {
                        pending.push(path);
                    }
                    continue;
                }
                if !kind.is_file() || bayleaf_render::assets::import::is_settings_file(&path) {
                    continue;
                }
                if self.files.len() >= MAX_INDEXED {
                    truncated = true;
                    break 'folders;
                }
                let Some(relative) = relative_to(project, &path) else { continue };
                let meta = entry.metadata().ok();
                let (len, modified) = (meta.as_ref().map_or(0, std::fs::Metadata::len), meta.and_then(|m| m.modified().ok()));
                let kept = old.remove(&relative).filter(|known| known.len == len && known.modified == modified && known.read);
                let indexed = match kept {
                    Some(known) => known,
                    None => {
                        changed = true;
                        let names = reads_names(&relative);
                        let read = !names || readable(&path);
                        if !read {
                            unread += 1;
                        }
                        let found = if names && read {
                            #[cfg(test)]
                            {
                                self.reads += 1;
                            }
                            names_in(project, &relative)
                        } else {
                            Vec::new()
                        };
                        Indexed { len, modified, read, names: found.into() }
                    }
                };
                self.files.insert(relative, indexed);
            }
        }
        changed |= !old.is_empty();
        self.truncated = truncated;
        self.unread = unread;
        if changed || self.by_named.is_empty() {
            let mut by_named: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
            for (file, indexed) in &self.files {
                for (at, named) in indexed.names.iter().enumerate() {
                    by_named.entry(named.file.clone()).or_default().push((file.clone(), at));
                }
            }
            self.by_named = Arc::new(by_named);
        }
    }

    /// The project folder last looked at.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Whether the project held more files than the index keeps.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Files that may name others but were outside the read roots, so not read.
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// Reads `file` (relative to the project folder) again at the next look, whatever its size and
    /// time say: a file written again within the file system's time step, at the same size (a
    /// name changed for one as long), would otherwise look unchanged.
    pub fn forget(&mut self, file: &str) {
        self.files.remove(file);
    }

    /// Whether the index holds `file` (relative to the project folder).
    pub fn holds(&self, file: &str) -> bool {
        self.files.contains_key(file)
    }

    /// Every file naming `target` (a file, or a folder: then each file in it), in order of the
    /// naming file and then of its names.
    pub fn usages_of(&self, target: &str) -> Vec<Usage> {
        let prefix = format!("{target}/");
        let exact = self.by_named.get_key_value(target).into_iter();
        let inner = self.by_named.range(prefix.clone()..).take_while(|(named, _)| named.starts_with(&prefix));
        let mut usages: Vec<Usage> = Vec::new();
        for (named, naming) in exact.chain(inner) {
            for (file, at) in naming {
                let Some(place) = self.files.get(file).and_then(|f| f.names.get(*at)).map(|n| n.place.clone()) else { continue };
                usages.push(Usage { file: file.clone(), named: named.clone(), kind: kind_of(&inside(&self.project, file)), place });
            }
        }
        usages.sort_by(|a, b| a.file.cmp(&b.file));
        usages
    }

    /// How many files name `target` (a file, or anything in a folder).
    pub fn naming_count(&self, target: &str) -> usize {
        self.usages_of(target).iter().map(|u| u.file.as_str()).collect::<BTreeSet<_>>().len()
    }

    /// Whether another file names `file`.
    pub fn is_named(&self, file: &str) -> bool {
        self.by_named.contains_key(file)
    }

    /// The files no other file names, of the kinds a file may name, in order; `keep` leaves out more.
    pub fn unused(&self, keep: impl Fn(&str) -> bool) -> Vec<String> {
        self.files.keys().filter(|file| can_be_named(file) && !self.is_named(file) && keep(file)).cloned().collect()
    }

    /// Every file the index holds, in order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
}

/// Which files [`UsageIndex::unused`] leaves out for the project in `project`: scripts (named
/// only by the scenes running them, and by name while playing), game text (all of it is read),
/// and scenes when the build takes every scene.
pub fn unused_in(index: &UsageIndex, project: &Path) -> Vec<String> {
    let every_scene = crate::project_cmds::project_file_in(project)
        .and_then(|file| crate::project_cmds::ProjectFile::read(&file).ok())
        .is_none_or(|p| p.settings.game.scenes.is_none());
    index.unused(|file| {
        let extension = extension_of(file);
        let script = extension == "wasm" || extension == bayleaf_script::VISUAL_EXTENSION;
        let scene = extension == bayleaf_scene::doc::EXTENSION;
        !(script || extension == bayleaf_scene::text::TEXT_EXTENSION || (scene && every_scene))
    })
}

/// The session's index of the project in `project`, looked at again (files the read roots refuse
/// are not read).
pub(crate) fn refreshed<'a>(session: &'a mut Session, project: &Path) -> &'a UsageIndex {
    let mut index = std::mem::take(&mut session.usages);
    let whole = session.allowed(project, Access::Read).is_ok();
    index.refresh(project, &|path| whole || session.allowed(path, Access::Read).is_ok());
    session.usages = index;
    &session.usages
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsagesParams {
    path: PathBuf,
}

fn usages_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: UsagesParams = parse(params)?;
    let project = session.script_dir();
    // A file that is not there may still be named (what names a missing file is worth knowing).
    let path = session.allowed(&project.join(&p.path), Access::Read)?;
    let project = session.allowed(&project, Access::Read)?;
    let relative = relative_to(&canonical(&project), &canonical(&path))
        .ok_or_else(|| CommandError::Said(crate::msg!("{path} is not inside the project", path = path.display())))?;
    let index = refreshed(session, &project);
    let mut usages = index.usages_of(&relative);
    let truncated = usages.len() > MAX_LISTED || index.truncated();
    usages.truncate(MAX_LISTED);
    Ok(json!({ "path": relative, "usages": usages.iter().map(usage_json).collect::<Vec<_>>(), "truncated": truncated }))
}

/// A usage as agents read it: `{file, where, kind, named, object?, node?}`.
pub fn usage_json(usage: &Usage) -> Value {
    let mut out = json!({ "file": usage.file, "where": usage.place.text, "kind": usage.kind, "named": usage.named });
    if let Some(object) = &usage.place.object {
        out["object"] = json!(object);
    }
    if let Some(node) = usage.place.node {
        out["node"] = json!(node);
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnusedParams {
    #[serde(default)]
    folder: Option<PathBuf>,
}

fn unused_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: UnusedParams = parse(params)?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let project = session.allowed(&project, Access::Read)?;
    let within = match &p.folder {
        Some(folder) => {
            let full = session.allowed(&project.join(folder), Access::Read)?;
            if !full.is_dir() {
                return Err(CommandError::BadParams(format!("{} is not a folder", full.display())));
            }
            let relative = relative_to(&canonical(&project), &canonical(&full));
            if relative.is_none() && canonical(&full) != canonical(&project) {
                return Err(CommandError::BadParams(format!("{} is outside the project folder", full.display())));
            }
            relative
        }
        None => None,
    };
    let index = refreshed(session, &project);
    let mut unused: Vec<String> = unused_in(index, &project);
    if let Some(folder) = within {
        let prefix = format!("{folder}/");
        unused.retain(|f| f.starts_with(&prefix));
    }
    let truncated = unused.len() > MAX_LISTED || index.truncated();
    unused.truncate(MAX_LISTED);
    Ok(json!({ "unused": unused, "truncated": truncated }))
}

/// The path with links and `..` resolved where it exists; for a path not there yet, its folder's.
fn canonical(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => canonical(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Files and folders moving, each from and to, relative to the project folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moves(Vec<(String, String)>);

impl Moves {
    /// Where `path` (relative to the project folder) goes: its own new path, or its folder's;
    /// `None` when it stays.
    pub fn apply(&self, path: &str) -> Option<String> {
        self.0.iter().find_map(|(from, to)| {
            if path == from {
                return Some(to.clone());
            }
            let rest = path.strip_prefix(from.as_str())?.strip_prefix('/')?;
            Some(format!("{to}/{rest}"))
        })
    }

    /// The new name for a text in a project file that names a moved file by its project path.
    fn renamed(&self, text: &str) -> Option<String> {
        if !can_be_named(text) {
            return None;
        }
        plain(text).and_then(|path| self.apply(&path))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What mending after a move will do: the files to mend, before and after the move.
#[derive(Debug, Default)]
pub(crate) struct MendPlan {
    project: PathBuf,
    moves: Moves,
    /// Each file to mend: where it is now, and where it will be.
    files: Vec<(String, String)>,
    /// Files that could not be read to tell whether they name a moved file.
    unread: usize,
}

/// A name mending could not write again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Left {
    /// The file naming it, relative to the project folder.
    pub file: String,
    /// The name as written.
    pub named: String,
    pub why: String,
}

/// What mending did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// The files written with new names, relative to the project folder, in order.
    pub files: Vec<String>,
    pub left: Vec<Left>,
    /// Files outside the read roots, which were not looked at.
    pub unread: usize,
}

impl Mended {
    /// Adds what mending did to a command's result: `mended` (the files), `notMended` and `notRead`
    /// when there are any.
    pub fn into_result(self, result: &mut Value) {
        result["mended"] = json!(self.files);
        if !self.left.is_empty() {
            result["notMended"] = json!(self.left);
        }
        if self.unread > 0 {
            result["notRead"] = json!(self.unread);
        }
    }
}

/// Plans mending for files and folders moving (`pairs`, full paths, from and to): the files naming
/// them, and the models among them that name files beside them. Every file to mend must be inside
/// the write roots, or the move is refused here, before anything moves. Outside a project there is
/// nothing to mend.
pub(crate) fn plan(session: &mut Session, pairs: &[(PathBuf, PathBuf)]) -> Result<MendPlan, CommandError> {
    let Some(project) = session.project_dir().map(Path::to_path_buf) else { return Ok(MendPlan::default()) };
    let top = canonical(&project);
    // Where a file goes is spelled as given (a new name may differ from the old one only in case).
    let given = |to: &Path| match (to.parent(), to.file_name()) {
        (Some(parent), Some(name)) => canonical(parent).join(name),
        _ => to.to_path_buf(),
    };
    let moves = Moves(pairs.iter().filter_map(|(from, to)| Some((relative_to(&top, &canonical(from))?, relative_to(&top, &given(to))?))).collect());
    if moves.is_empty() {
        return Ok(MendPlan::default());
    }
    let index = refreshed(session, &project);
    let mut files: BTreeSet<String> = BTreeSet::new();
    for (from, _) in &moves.0 {
        files.extend(index.usages_of(from).into_iter().map(|u| u.file));
    }
    // A moved model's names of the files beside it may need writing again.
    files.extend(index.files().filter(|f| names_beside(f) && moves.apply(f).is_some()).map(str::to_owned));
    let unread = index.unread();
    let files: Vec<(String, String)> = files.into_iter().map(|f| (f.clone(), moves.apply(&f).unwrap_or(f))).collect();
    for (before, after) in &files {
        session.allowed(&inside(&project, before), Access::Write)?;
        session.allowed(&inside(&project, after), Access::Write)?;
    }
    Ok(MendPlan { project, moves, files, unread })
}

/// Mends the planned files once the moves are made, and the open scene and graphs in memory. A
/// file that cannot be read or written again is listed, not refused: the files have moved.
pub(crate) fn mend(session: &mut Session, plan: &MendPlan) -> Mended {
    let mut mended = Mended { unread: plan.unread, ..Mended::default() };
    if plan.moves.is_empty() {
        return mended;
    }
    for (before, after) in &plan.files {
        let path = inside(&plan.project, after);
        let text = match std::fs::read(&path).map(String::from_utf8) {
            Ok(Ok(text)) => text,
            Ok(Err(_)) => {
                mended.left.push(Left { file: after.clone(), named: String::new(), why: "it is not text".to_owned() });
                continue;
            }
            Err(e) => {
                mended.left.push(Left { file: after.clone(), named: String::new(), why: format!("it cannot be read: {e}") });
                continue;
            }
        };
        let written = match extension_of(after).as_str() {
            "gltf" => mend_gltf(&text, before, after, &plan.moves, &mut mended.left),
            "obj" | "mtl" => mend_obj(&text, before, after, &plan.moves, &mut mended.left),
            _ => rewrite_json(&text, |name, under| if under == Some("name") { None } else { plan.moves.renamed(name) }),
        };
        if let Some(new_text) = written {
            match crate::disk_changes::write_own(session, &path, new_text.as_bytes()) {
                Ok(()) => {
                    session.usages.forget(after);
                    mended.files.push(after.clone());
                }
                Err(e) => mended.left.push(Left { file: after.clone(), named: String::new(), why: format!("it cannot be written: {e}") }),
            }
        }
    }
    mend_open(session, &plan.moves);
    mended
}

/// A model's name of a file beside it (`name`, as written in the model at `before`, now at
/// `after`) as it is written once the files moved; `None` when it stays as it is.
fn beside_renamed(name: &str, before: &str, after: &str, moves: &Moves, left: &mut Vec<Left>) -> Option<String> {
    let target = beside(folder_of(before), name)?;
    let moved = moves.apply(&target);
    if moved.is_none() && folder_of(before) == folder_of(after) {
        return None;
    }
    let target = moved.unwrap_or(target);
    // The name as written still finds the file from where the model is now.
    if beside(folder_of(after), name).as_deref() == Some(target.as_str()) {
        return None;
    }
    match below(folder_of(after), &target) {
        Some(relative) => Some(relative),
        None => {
            left.push(Left {
                file: after.to_owned(),
                named: name.to_owned(),
                why: format!("a model names its files only beside it or in folders below it, and {target} is not"),
            });
            None
        }
    }
}

/// A glTF model's text with its buffers' and images' file names mended.
fn mend_gltf(text: &str, before: &str, after: &str, moves: &Moves, left: &mut Vec<Left>) -> Option<String> {
    rewrite_json(text, |uri, under| {
        if under != Some("uri") || uri.is_empty() || uri.starts_with("data:") {
            return None;
        }
        beside_renamed(&uri.replace("%20", " "), before, after, moves, left).map(|n| n.replace(' ', "%20"))
    })
}

/// An OBJ model's or materials file's text with the files it names mended, each line's ending kept.
fn mend_obj(text: &str, before: &str, after: &str, moves: &Moves, left: &mut Vec<Left>) -> Option<String> {
    let named: BTreeMap<usize, String> = crate::uses::obj_names_at(text).into_iter().collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for (number, line) in text.split_inclusive('\n').enumerate() {
        let new_name = named.get(&(number + 1)).and_then(|name| Some((name, beside_renamed(name, before, after, moves, left)?)));
        match new_name.and_then(|(name, new)| line.rfind(name.as_str()).map(|at| (at, name.len(), new))) {
            Some((at, len, new)) => {
                out.push_str(&line[..at]);
                out.push_str(&new);
                out.push_str(&line[at + len..]);
                changed = true;
            }
            None => out.push_str(line),
        }
    }
    changed.then_some(out)
}

/// `text` (JSON) with each string `change` gives a new text for written anew, and nothing else
/// changed: its layout, the order of its keys and its line endings stay. `change` gets the string
/// and, for a value right under an object's key, that key (`None` for a key itself, or a list's
/// item). `None` when nothing changes or the text is not JSON enough to read its strings.
pub fn rewrite_json(text: &str, mut change: impl FnMut(&str, Option<&str>) -> Option<String>) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut last, mut i, mut changed) = (0, 0, false);
    // The key the next value stands under.
    let mut under: Option<String> = None;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
                let end = i + 1;
                let token = text.get(start..end)?;
                let decoded: String = serde_json::from_str(token).ok()?;
                let next = bytes[end..].iter().find(|b| !b.is_ascii_whitespace());
                let is_key = next == Some(&b':');
                let new = if is_key { change(&decoded, None) } else { change(&decoded, under.as_deref()) };
                under = is_key.then_some(decoded);
                if let Some(new) = new {
                    out.push_str(text.get(last..start)?);
                    out.push_str(&serde_json::to_string(&new).ok()?);
                    last = end;
                    changed = true;
                }
                i = end;
            }
            b'{' | b'[' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n' => {
                under = None;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if !changed {
        return None;
    }
    out.push_str(text.get(last..)?);
    Some(out)
}

/// A JSON value with every string naming a moved file written anew (an object's `name` excepted);
/// whether anything changed.
fn mend_value(value: &mut Value, moves: &Moves, under: Option<&str>) -> bool {
    rewrite_value(value, under, &mut |text| moves.renamed(text))
}

/// A JSON value with each string (and object key) `change` gives a new text for written anew, an
/// object's `name` excepted; whether anything changed. `under` is the key the value stands under.
pub(crate) fn rewrite_value(value: &mut Value, under: Option<&str>, change: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    match value {
        Value::String(text) if under != Some("name") => match change(text) {
            Some(new) => {
                *text = new;
                true
            }
            None => false,
        },
        Value::Array(items) => items.iter_mut().fold(false, |changed, item| rewrite_value(item, None, change) | changed),
        Value::Object(map) => {
            let mut changed = false;
            for (key, mut item) in std::mem::take(map) {
                changed |= rewrite_value(&mut item, Some(&key), change);
                let new_key = change(&key);
                changed |= new_key.is_some();
                map.insert(new_key.unwrap_or(key), item);
            }
            changed
        }
        _ => false,
    }
}

/// The open scene's objects and settings and the open graphs' nodes follow moved files, in memory,
/// as their files were mended: nothing is marked changed that was not.
fn mend_open(session: &mut Session, moves: &Moves) {
    let ids: Vec<bayleaf_core::StableId> = session.scene.to_doc().objects.iter().map(|o| o.id).collect();
    for id in ids {
        for (component, mut value) in session.scene.components(id).unwrap_or_default() {
            if component != "name" && mend_value(&mut value, moves, None) {
                let _ = session.scene.set_component(id, component, value);
            }
        }
    }
    if let Ok(mut settings) = serde_json::to_value(session.scene.settings())
        && mend_value(&mut settings, moves, None)
        && let Ok(settings) = serde_json::from_value(settings)
    {
        let _ = session.scene.set_settings(settings);
    }
    for doc in session.graph.iter_mut().chain(session.other_graphs.iter_mut()) {
        for node in &mut doc.graph.nodes {
            for (key, value) in node.values.iter_mut() {
                mend_value(value, moves, Some(key));
            }
        }
    }
}

#[cfg(test)]
mod tests;

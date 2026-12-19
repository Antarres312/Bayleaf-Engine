//! Files a project uses from outside its folder. A game takes only the project's own files, so a
//! material, scene, prefab or model that names an image, model, sound, font or script elsewhere (by
//! a full path, or by a path that climbs above the project folder) works in the editor and is
//! missing from the exported game. The export check warns of each one (`project.export.check`),
//! and Copy Into Project (`project.files.bringIn`) copies them into `assets/imported` and names the
//! copies instead. Both read names with the readers of `crate::uses`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::export::{Finding, Fix, Severity};
use crate::uses::{Outside, inside, outside, outside_named_by, relative_to};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// The command that copies outside files into the project.
pub const BRING_IN: &str = "project.files.bringIn";
/// Where copied files go, relative to the project folder.
pub const IMPORTED_FOLDER: &str = "assets/imported";
/// Most files one look at the open scene and graphs reports.
const MAX_NAMES: usize = 10_000;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: BRING_IN,
        label: "Copy Into Project",
        menu: "",
        shortcut: "",
        params: "{path?}: copies the files the project names outside its folder (a full path, or a path above the project folder: an exported game would not have them) into assets/imported, keeping each file's name (a number added when the name is taken; a file already there with the same contents is used again; a model brings the files it names beside it), and names the copies instead in every project file, the open graphs and the open scene (one undo step; save the scene to keep it). A file a model names goes beside the model. A full path that leads into the project is written relative to it, with nothing copied. With path (the outside file, a full path) only that file, copied even when nothing names it yet. Returns {copied: [{from, to, new}] (to relative to the project folder; new is false when nothing had to be copied), changed: [path] (project files written), scene (the open scene changed), missing: [{file, by}] (named files that are not there, left as they are), notChanged?: [{file, why}]}",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: crate::not_playing,
        run: bring_in,
    }]
}

/// A file named from outside the project, with the project files naming it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Used {
    pub outside: Outside,
    /// The files naming it, relative to the project folder, in order.
    pub by: Vec<String>,
}

/// The files that `files` (relative to `project`) name outside the project, each once, by full
/// path, with the files naming it.
pub fn used_by(project: &Path, files: impl IntoIterator<Item = String>) -> Vec<Used> {
    let mut used: BTreeMap<String, Used> = BTreeMap::new();
    for file in files {
        if !crate::usages::reads_names(&file) {
            continue;
        }
        for named in outside_named_by(project, &file) {
            let entry = used.entry(named.path.clone()).or_insert_with(|| Used { outside: named, by: Vec::new() });
            if !entry.by.contains(&file) {
                entry.by.push(file.clone());
            }
        }
    }
    used.into_values().collect()
}

/// What the export check says of the files the game's `files` (relative to `project`) name outside
/// the project: a warning each, naming the file that names it, with the command that mends it.
pub(crate) fn export_findings(project: &Path, files: impl IntoIterator<Item = String>) -> Vec<Finding> {
    used_by(project, files)
        .into_iter()
        .map(|used| {
            let path = &used.outside.path;
            let first = used.by.first().cloned().unwrap_or_default();
            let by = match used.by.len() {
                0 | 1 => format!("{first} names"),
                2 => format!("{first} and 1 other file name"),
                n => format!("{first} and {} other files name", n - 1),
            };
            let fix = Some(Fix { command: BRING_IN, params: json!({ "path": path }) });
            let (message, fix) = match &used.outside.inside {
                Some(relative) => (
                    format!(
                        "{by} {relative} by its full path, {path}: the exported game finds files only by their place in the project, so it will not have it. Copy Into Project ({BRING_IN}) names it from the project folder instead."
                    ),
                    fix,
                ),
                None if bayleaf_core::files::is_file(Path::new(path)) => (
                    format!(
                        "{by} {path}, which is outside the project: the exported game will not have it. Copy Into Project ({BRING_IN}) copies it into {IMPORTED_FOLDER} and names the copy instead."
                    ),
                    fix,
                ),
                None => (format!("{by} {path}, which is outside the project and is not there: the exported game will not have it."), None),
            };
            Finding { severity: Severity::Warning, message, file: Some(first), fix }
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    path: Option<PathBuf>,
}

/// One name to write anew: in a project file on disk, or in the open graphs or scene.
#[derive(Clone, Debug)]
struct Name {
    /// The naming file, relative to the project folder (the open scene's file for its names).
    by: String,
    outside: Outside,
}

/// Where a file named from outside goes, and how the files naming it name it there.
#[derive(Clone, Debug)]
struct Destination {
    /// The project folder it is copied into, relative to the project folder.
    folder: String,
    /// The file in the project, relative to the project folder, once known.
    to: Option<String>,
    /// It was copied by this command.
    new: bool,
}

/// The folder a copy of a file `by` names goes into: a model's own folder (it names files only
/// beside it or below), else the folder for copies.
fn folder_for(by: &str) -> String {
    if crate::usages::names_beside(by) { by.rsplit_once('/').map_or_else(String::new, |(folder, _)| folder.to_owned()) } else { IMPORTED_FOLDER.to_owned() }
}

/// A file in `folder` named like `source` with the same contents, if there is one: a copy made
/// before, used again.
fn identical_in(folder: &Path, source: &Path) -> Option<PathBuf> {
    let stem = source.file_stem()?.to_string_lossy().into_owned();
    let extension = source.extension().map(|e| e.to_string_lossy().into_owned());
    let bytes = std::fs::read(source).ok()?;
    for n in 1..1000 {
        let name = if n == 1 { stem.clone() } else { format!("{stem} {n}") };
        let candidate = folder.join(match &extension {
            Some(e) => format!("{name}.{e}"),
            None => name,
        });
        if !candidate.exists() {
            return None;
        }
        if std::fs::metadata(&candidate).is_ok_and(|m| m.len() == bytes.len() as u64) && std::fs::read(&candidate).is_ok_and(|b| b == bytes) {
            return Some(candidate);
        }
    }
    None
}

/// The outside names a JSON value holds (an open scene object's component, a graph node's values).
fn names_in_value(project: &Path, value: &Value, out: &mut Vec<Outside>) {
    let mut found = Vec::new();
    crate::uses::json_names_at(value, &mut Vec::new(), true, &crate::usages::can_be_named, &mut found);
    out.extend(found.into_iter().filter_map(|f| outside(project, f.text.clone(), &f.text)));
}

/// Where each file named from outside goes, by its full path and the folder its copy goes into.
type Destinations = BTreeMap<(String, String), Destination>;

fn bring_in(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let project = session.allowed(&project, Access::Read)?;
    // The one file asked for, by its full path.
    let wanted = match &p.path {
        Some(path) => {
            let text = path.to_string_lossy();
            let found = outside(&project, text.clone().into_owned(), &text)
                .ok_or_else(|| CommandError::BadParams(format!("{} is in the project already", path.display())))?;
            Some(found.path)
        }
        None => None,
    };
    let is_wanted = |o: &Outside| wanted.as_ref().is_none_or(|w| *w == o.path);
    let mut names = names_on_disk(session, &project);
    names.retain(|name| is_wanted(&name.outside));
    let mut memory = names_in_memory(session, &project);
    memory.retain(|name| is_wanted(&name.outside));
    memory.truncate(MAX_NAMES);
    let (mut destinations, missing) = destinations_for(names.iter().chain(memory.iter()), wanted.as_deref())?;

    // Everything is checked before anything is copied or written.
    let mut beside: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for ((from, _), destination) in destinations.iter().filter(|(_, d)| d.to.is_none()) {
        let source = session.allowed(Path::new(from), Access::Read)?;
        session.allowed(&inside(&project, &destination.folder), Access::Write)?;
        beside.insert(from.clone(), crate::import::files_beside(session, &source)?);
    }
    let to_write: BTreeSet<&str> =
        names.iter().filter(|n| destinations.contains_key(&(n.outside.path.clone(), folder_for(&n.by)))).map(|n| n.by.as_str()).collect();
    for file in &to_write {
        session.allowed(&inside(&project, file), Access::Write)?;
    }

    copy_all(session, &project, &mut destinations, beside)?;
    let (changed, not_changed) = write_files(session, &project, &names, &destinations);
    let scene_changed = rewrite_open(session, &project, &destinations, &changed);

    let copied: BTreeSet<(&str, &str, bool)> = destinations.iter().filter_map(|((from, _), d)| Some((from.as_str(), d.to.as_deref()?, d.new))).collect();
    let copied: Vec<Value> = copied.into_iter().map(|(from, to, new)| json!({ "from": from, "to": to, "new": new })).collect();
    let mut result = json!({ "copied": copied, "changed": changed, "scene": scene_changed, "missing": missing });
    if !not_changed.is_empty() {
        result["notChanged"] = json!(not_changed);
    }
    Ok(result)
}

/// The outside names in the project's files on disk; the open scene's file is left out, as the
/// open scene is written when it is saved.
fn names_on_disk(session: &mut Session, project: &Path) -> Vec<Name> {
    let scene_file = session.scene_path().and_then(|path| relative_to(project, path));
    let files: Vec<String> = crate::usages::refreshed(session, project).files().filter(|f| crate::usages::reads_names(f)).map(str::to_owned).collect();
    let mut names = Vec::new();
    for file in files.into_iter().filter(|f| Some(f) != scene_file.as_ref()) {
        names.extend(outside_named_by(project, &file).into_iter().map(|outside| Name { by: file.clone(), outside }));
    }
    names
}

/// The outside names in the open graphs and the open scene, each with the file it is from (a
/// graph or scene not saved yet has none).
fn names_in_memory(session: &Session, project: &Path) -> Vec<Name> {
    let mut memory = Vec::new();
    for doc in session.graph.iter().chain(session.other_graphs.iter()) {
        let by = doc.path.as_deref().and_then(|path| relative_to(project, path)).unwrap_or_default();
        let mut found = Vec::new();
        for value in doc.graph.nodes.iter().flat_map(|node| node.values.values()) {
            names_in_value(project, value, &mut found);
        }
        memory.extend(found.into_iter().map(|outside| Name { by: by.clone(), outside }));
    }
    let mut found = Vec::new();
    for object in session.scene.to_doc().objects {
        for (_, value) in session.scene.components(object.id).unwrap_or_default().into_iter().filter(|(component, _)| *component != "name") {
            names_in_value(project, &value, &mut found);
        }
    }
    if let Ok(settings) = serde_json::to_value(session.scene.settings()) {
        names_in_value(project, &settings, &mut found);
    }
    let by = session.scene_path().and_then(|path| relative_to(project, path)).unwrap_or_default();
    memory.extend(found.into_iter().map(|outside| Name { by: by.clone(), outside }));
    memory
}

/// Where each named file goes, and the named files that are not there. The file asked for goes
/// even when nothing names it yet.
fn destinations_for<'a>(names: impl Iterator<Item = &'a Name>, wanted: Option<&str>) -> Result<(Destinations, Vec<Value>), CommandError> {
    let mut destinations = Destinations::new();
    let mut missing: Vec<Value> = Vec::new();
    let mut missing_seen: BTreeSet<(String, String)> = BTreeSet::new();
    for name in names {
        let folder = folder_for(&name.by);
        let key = (name.outside.path.clone(), folder.clone());
        // A full path into the project is named from the project folder; nothing is copied. A
        // model names files only beside it or below.
        let relative = name.outside.inside.as_ref().filter(|r| !crate::usages::names_beside(&name.by) || crate::usages::below(&folder, r).is_some());
        if let Some(relative) = relative {
            destinations.entry(key).or_insert(Destination { folder: String::new(), to: Some(relative.clone()), new: false });
        } else if !Path::new(&name.outside.path).is_file() {
            if missing_seen.insert((name.outside.path.clone(), name.by.clone())) {
                missing.push(json!({ "file": name.outside.path, "by": name.by }));
            }
        } else {
            destinations.entry(key).or_insert(Destination { folder, to: None, new: false });
        }
    }
    if let Some(path) = wanted
        && !destinations.keys().any(|(from, _)| from == path)
    {
        if !Path::new(path).is_file() {
            return Err(CommandError::BadParams(format!("{path} is not a file")));
        }
        destinations.insert((path.to_owned(), IMPORTED_FOLDER.to_owned()), Destination { folder: IMPORTED_FOLDER.to_owned(), to: None, new: false });
    }
    Ok((destinations, missing))
}

/// Copies each file not in the project yet into its folder, or uses a copy made before; a failure
/// takes away everything made.
fn copy_all(session: &Session, project: &Path, destinations: &mut Destinations, mut beside: BTreeMap<String, Vec<PathBuf>>) -> Result<(), CommandError> {
    let mut created: Vec<PathBuf> = Vec::new();
    let mut copied = Ok(());
    for ((from, _), destination) in destinations.iter_mut().filter(|(_, d)| d.to.is_none()) {
        let extra = beside.remove(from).unwrap_or_default();
        copied = copy_one(session, project, from, destination, extra, &mut created);
        if copied.is_err() {
            break;
        }
    }
    if copied.is_err() {
        for path in created.iter().rev() {
            if path.is_dir() {
                let _ = std::fs::remove_dir(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    copied
}

/// Copies one file (and a model's files beside it, and its import settings) into its folder,
/// made as needed, unless the same file is there already; every path made goes into `created`.
fn copy_one(
    session: &Session,
    project: &Path,
    from: &str,
    destination: &mut Destination,
    extra: Vec<PathBuf>,
    created: &mut Vec<PathBuf>,
) -> Result<(), CommandError> {
    let source = PathBuf::from(from);
    let folder = inside(project, &destination.folder);
    let made: Vec<PathBuf> = folder.ancestors().take_while(|d| !d.exists()).map(Path::to_path_buf).collect();
    for dir in made.into_iter().rev() {
        std::fs::create_dir(&dir).map_err(|e| CommandError::Said(crate::msg!("cannot make {dir}: {e}", dir = dir.display(), e = e)))?;
        created.push(dir);
    }
    let (path, new) = match identical_in(&folder, &source).filter(|_| extra.is_empty()) {
        Some(path) => (path, false),
        None => (crate::import::copy_into(session, &source, extra, &folder, created)?, true),
    };
    // Import settings beside the file go with it.
    let settings = bayleaf_render::assets::import::settings_path(&source);
    let settings_to = bayleaf_render::assets::import::settings_path(&path);
    if new && settings.is_file() && !settings_to.exists() {
        let settings_to = session.allowed(&settings_to, Access::Write)?;
        std::fs::copy(&settings, &settings_to).map_err(|e| CommandError::Said(crate::msg!("cannot copy {what}: {e}", what = settings.display(), e = e)))?;
        created.push(settings_to);
    }
    destination.to = relative_to(project, &path);
    destination.new = new;
    Ok(())
}

/// The new name for a file named from outside (`path`, its full path) in a file `by`: from the
/// project folder, or for a model, from its folder.
fn new_name(destinations: &Destinations, by: &str, path: &str) -> Option<String> {
    let folder = folder_for(by);
    let to = destinations.get(&(path.to_owned(), folder.clone()))?.to.clone()?;
    if crate::usages::names_beside(by) { crate::usages::below(&folder, &to) } else { Some(to) }
}

/// Writes the project files on disk with the new names, nothing else in them changed; the files
/// written, and those that could not be, with why.
fn write_files(session: &mut Session, project: &Path, names: &[Name], destinations: &Destinations) -> (Vec<String>, Vec<Value>) {
    let mut by_file: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for name in names {
        if let Some(new) = new_name(destinations, &name.by, &name.outside.path) {
            by_file.entry(name.by.as_str()).or_default().insert(name.outside.written.clone(), new);
        }
    }
    let (mut changed, mut not_changed) = (Vec::new(), Vec::new());
    for (file, renames) in &by_file {
        match rewrite_file(session, &inside(project, file), file, renames) {
            Ok(true) => {
                session.usages.forget(file);
                changed.push((*file).to_owned());
            }
            Ok(false) => {}
            Err(why) => not_changed.push(json!({ "file": file, "why": why })),
        }
    }
    (changed, not_changed)
}

/// Writes one project file with the names in `renames` (as written, to new); whether it changed.
fn rewrite_file(session: &mut Session, path: &Path, file: &str, renames: &BTreeMap<String, String>) -> Result<bool, String> {
    let text = match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(text)) => text,
        _ => return Err("it cannot be read as text".to_owned()),
    };
    let extension = Path::new(file).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let written = match extension.as_str() {
        "gltf" => crate::usages::rewrite_json(&text, |uri, under| if under == Some("uri") { renames.get(uri).map(|n| n.replace(' ', "%20")) } else { None }),
        "obj" | "mtl" => rewrite_lines(&text, renames),
        _ => crate::usages::rewrite_json(&text, |name, under| if under == Some("name") { None } else { renames.get(name).cloned() }),
    };
    let Some(new_text) = written else { return Ok(false) };
    crate::disk_changes::write_own(session, path, new_text.as_bytes()).map_err(|e| format!("it cannot be written: {e}"))?;
    Ok(true)
}

/// The open graphs and scene name the copies, in memory. A graph whose file was written (in
/// `changed`) stays as saved as it was; one changed only in memory has changes to save. The scene
/// changes as one undo step; whether it changed.
fn rewrite_open(session: &mut Session, project: &Path, destinations: &Destinations, changed: &[String]) -> bool {
    let mut change_json = |text: &str| -> Option<String> { new_name(destinations, "", &outside(project, text.to_owned(), text)?.path) };
    for doc in session.graph.iter_mut().chain(session.other_graphs.iter_mut()) {
        let mut touched = false;
        for node in &mut doc.graph.nodes {
            for (key, value) in node.values.iter_mut() {
                touched |= crate::usages::rewrite_value(value, Some(key), &mut change_json);
            }
        }
        let file = doc.path.as_deref().and_then(|path| relative_to(project, path));
        if touched && !file.is_some_and(|f| changed.contains(&f)) {
            doc.dirty = true;
        }
    }
    let ids: Vec<bayleaf_core::StableId> = session.scene.to_doc().objects.iter().map(|o| o.id).collect();
    let mut scene_changed = false;
    for id in ids {
        for (component, mut value) in session.scene.components(id).unwrap_or_default() {
            if component != "name" && crate::usages::rewrite_value(&mut value, None, &mut change_json) {
                scene_changed |= session.scene.set_component(id, component, value).is_ok();
            }
        }
    }
    if let Ok(mut settings) = serde_json::to_value(session.scene.settings())
        && crate::usages::rewrite_value(&mut settings, None, &mut change_json)
        && let Ok(settings) = serde_json::from_value(settings)
    {
        scene_changed |= session.scene.set_settings(settings).is_ok();
    }
    if scene_changed {
        session.redo.clear();
        session.record_scene_step(BRING_IN, false, None);
        session.dirty = true;
        session.scene.capture_reflections(None);
        session.scene.refresh_pictures(None);
    }
    scene_changed
}

/// An OBJ model's or materials file's text with the names in `renames` (as written, to new)
/// written anew, each line's ending kept; `None` when nothing changes.
fn rewrite_lines(text: &str, renames: &BTreeMap<String, String>) -> Option<String> {
    let named: BTreeMap<usize, String> = crate::uses::obj_names_at(text).into_iter().collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for (number, line) in text.split_inclusive('\n').enumerate() {
        let swap = named
            .get(&(number + 1))
            .and_then(|name| Some((name, renames.get(name)?)))
            .and_then(|(name, new)| Some((line.rfind(name.as_str())?, name.len(), new)));
        match swap {
            Some((at, len, new)) => {
                out.push_str(&line[..at]);
                out.push_str(new);
                out.push_str(&line[at + len..]);
                changed = true;
            }
            None => out.push_str(line),
        }
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use crate::{CommandRegistry, Session};

    /// A new project in a folder of its own, with an image beside it (outside it), and the
    /// material its main scene uses, open.
    struct Setup {
        registry: CommandRegistry,
        session: Session,
        base: PathBuf,
        project: PathBuf,
        image: String,
        material: String,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    fn setup(name: &str) -> Setup {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let base = std::env::temp_dir().join(format!("bayleaf-outside-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (project, elsewhere) = (base.join("Game"), base.join("elsewhere"));
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("logo.png"), include_bytes!("../../../assets/brand/bayleaf-logo.png")).unwrap();
        let image = elsewhere.join("logo.png").to_string_lossy().replace('\\', "/");
        registry.execute(&mut session, "project.new", &json!({ "path": project })).unwrap();
        let used = registry.execute(&mut session, "asset.uses", &json!({ "path": "scenes/main.bscene" })).unwrap();
        let material = used["uses"].as_array().unwrap().iter().filter_map(Value::as_str).find(|u| u.ends_with(".bmaterial")).unwrap().to_owned();
        Setup { registry, session, base, project, image, material }
    }

    /// The material names the image outside the project, through the graph commands.
    fn name_image_in_material(s: &mut Setup, written: &str) {
        s.registry.execute(&mut s.session, "graph.open", &json!({ "path": s.project.join(&s.material) })).unwrap();
        let node = s.registry.execute(&mut s.session, "graph.node.add", &json!({ "kind": "texture", "position": [0, 0] })).unwrap()["node"].as_u64().unwrap();
        s.registry.execute(&mut s.session, "graph.node.set", &json!({ "node": node, "name": "image", "value": written })).unwrap();
        s.registry.execute(&mut s.session, "graph.save", &json!({})).unwrap();
    }

    /// The check's warnings that name `part`.
    fn warnings_naming(report: &Value, part: &str) -> Vec<Value> {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["severity"] == "warning" && f["message"].as_str().is_some_and(|m| m.contains(part)))
            .cloned()
            .collect()
    }

    /// The image the material's texture node names now.
    fn named_image(s: &Setup) -> String {
        let graph: Value = serde_json::from_str(&std::fs::read_to_string(s.project.join(&s.material)).unwrap()).unwrap();
        graph["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "texture").unwrap()["values"]["image"].as_str().unwrap().to_owned()
    }

    #[test]
    fn an_image_outside_the_project_is_warned_of_and_copied_in_on_request() {
        let mut s = setup("copied");
        let image = s.image.clone();
        name_image_in_material(&mut s, &image);

        let report = s.registry.execute(&mut s.session, "project.export.check", &json!({ "platform": "web" })).unwrap();
        let warned = warnings_naming(&report, "logo.png");
        assert_eq!(warned.len(), 1, "one warning for the outside image: {report}");
        assert!(warned[0]["message"].as_str().unwrap().contains(&s.material), "it names the file naming the image: {report}");
        assert_eq!(warned[0]["fix"]["command"], super::BRING_IN, "it names the command that mends it: {report}");

        let brought = s.registry.execute(&mut s.session, super::BRING_IN, &json!({})).unwrap();
        let to = brought["copied"][0]["to"].as_str().unwrap().to_owned();
        assert!(s.project.join(&to).is_file(), "the image is in the project: {brought}");
        assert!(brought["changed"].as_array().unwrap().iter().any(|c| c == s.material.as_str()), "{brought}");
        let named = named_image(&s);
        assert!(
            !bayleaf_core::files::names_absolute(&named) && s.project.join(&named).is_file(),
            "the material names the copy from the project folder: {named}"
        );
        assert!(Path::new(&image).is_file(), "the outside file stays where it was");

        let report = s.registry.execute(&mut s.session, "project.export.check", &json!({ "platform": "web" })).unwrap();
        assert!(warnings_naming(&report, "outside the project").is_empty(), "the warning is gone: {report}");
        // The open graph follows, with nothing left to save.
        let open = s.session.graph.as_ref().unwrap();
        assert!(!open.dirty && open.graph.nodes.iter().any(|n| n.values.get("image").and_then(Value::as_str) == Some(named.as_str())));

        // Asked again, the copy made before is used again, not copied twice.
        let again = s.registry.execute(&mut s.session, super::BRING_IN, &json!({ "path": image })).unwrap();
        assert_eq!(again["copied"][0]["to"], to.as_str(), "{again}");
        assert_eq!(again["copied"][0]["new"], false, "{again}");
    }

    /// A drive path an older editor wrote with a stray `\` is the same file as the plain one.
    #[test]
    fn a_path_written_with_doubled_separators_names_the_same_outside_file() {
        let mut s = setup("doubled");
        let image = s.image.clone();
        let odd = match image.split_once(":/") {
            Some((drive, rest)) => format!("{drive}:/\\/{rest}"),
            None => format!("/\\{image}"),
        };
        name_image_in_material(&mut s, &odd);
        let report = s.registry.execute(&mut s.session, "project.export.check", &json!({})).unwrap();
        let warned = warnings_naming(&report, "logo.png");
        assert_eq!(warned.len(), 1, "{report}");
        assert_eq!(warned[0]["fix"]["params"]["path"], image.as_str(), "it reads as the plain path: {report}");
        s.registry.execute(&mut s.session, super::BRING_IN, &json!({})).unwrap();
        assert!(s.project.join(named_image(&s)).is_file());
    }

    #[test]
    fn copying_in_a_file_outside_the_read_roots_is_refused_and_copies_nothing() {
        let mut s = setup("refused");
        let image = s.image.clone();
        name_image_in_material(&mut s, &image);
        let project = s.project.clone();
        s.session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&project), std::slice::from_ref(&project)).unwrap()));
        assert!(s.registry.execute(&mut s.session, super::BRING_IN, &json!({})).is_err(), "the image is outside the read roots");
        assert!(s.registry.execute(&mut s.session, super::BRING_IN, &json!({ "path": image })).is_err());
        assert!(!s.project.join(super::IMPORTED_FOLDER).exists(), "nothing was copied");
        assert_eq!(named_image(&s), image, "nothing was written");
    }

    #[test]
    fn the_open_scene_names_the_copy_in_one_undo_step() {
        let mut s = setup("scene");
        let image = s.image.clone();
        let made = s
            .registry
            .execute(
                &mut s.session,
                "scene.object.create",
                &json!({ "name": "Sign", "components": { "sprite": { "color": [1, 1, 1, 1], "size": [1, 1], "image": image } } }),
            )
            .unwrap();
        let id = bayleaf_core::StableId::parse_hex(made["id"].as_str().unwrap()).unwrap();
        let sprite = |s: &Setup| s.session.scene().component(id, "sprite").unwrap()["image"].as_str().unwrap().to_owned();
        let steps = s.session.history().len();
        let brought = s.registry.execute(&mut s.session, super::BRING_IN, &json!({})).unwrap();
        assert_eq!(brought["scene"], true, "{brought}");
        assert!(s.project.join(sprite(&s)).is_file(), "the sprite names the copy");
        assert_eq!(s.session.history().len(), steps + 1, "one undo step");
        s.registry.execute(&mut s.session, "edit.undo", &json!({})).unwrap();
        assert_eq!(sprite(&s), image, "undo names the outside file again");
    }
}

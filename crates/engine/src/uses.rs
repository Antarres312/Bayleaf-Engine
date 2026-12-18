//! What a project file uses (`asset.uses`): every file it names, and every file those name in turn.
//! A scene names prefabs, materials, models, interfaces, animations, data files and scripts in its
//! objects' components (a script's file properties among them) and its lighting and post-processing
//! in its settings; a material or visual script names the files its nodes use; a glTF model names
//! its buffers and images, an OBJ model its materials file and that file its images; and a file
//! brought into the project with import settings takes its settings file (`.bimport`) along.
//!
//! The export check and content packs (`crate::packs`) build on this. A file a script names only
//! while the game runs (a text it puts together) cannot be seen here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// File extensions a project file may name another by.
pub const NAMED_EXTENSIONS: &[&str] = &[
    "bscene",
    bayleaf_render::assets::picture::EXTENSION,
    "bui",
    "bstyle",
    "blight",
    "bpost",
    "bprefab",
    "bmaterial",
    "bscript",
    "banim",
    "bbehaviour",
    "btimeline",
    "btileset",
    "bbake",
    "bnav",
    "bterrain",
    "wasm",
    "binput",
    "bdata",
    "bshape",
    "benum",
    "glb",
    "gltf",
    "obj",
    "fbx",
    "png",
    "jpg",
    "jpeg",
    "exr",
    "wav",
    "flac",
    "ogg",
    "mp3",
    "aif",
    "aiff",
    "opus",
    "m4a",
    "aac",
];

/// The project's own files written as JSON, which name other files anywhere in them.
pub(crate) const JSON_EXTENSIONS: &[&str] = &[
    "bproject",
    "bscene",
    "bui",
    "bstyle",
    "blight",
    "bpost",
    "bprefab",
    "bmaterial",
    "bscript",
    "banim",
    "bbehaviour",
    "btimeline",
    "btileset",
    "binput",
    "bdata",
    "bshape",
    "benum",
];

/// Most files one walk follows; a project past it is cut short, not refused.
const MAX_WALKED: usize = 200_000;
/// A JSON file larger than this is not read for the files it names.
const MAX_READ_BYTES: u64 = 256 * 1024 * 1024;
/// Most missing files one walk lists; past it, more are not listed.
pub const MAX_MISSING: usize = 10_000;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "asset.uses",
        label: "Files Used",
        menu: "",
        shortcut: "",
        params: "{path}: a project file (relative to the project folder or absolute); returns {path, uses: [path], missing: [{file, by}]}: every file it uses, through the files it names and those they name (a scene's objects, prefabs, materials, models, interfaces, animations, data files, script properties and visual script nodes that name a file), relative to the project folder, and the named files that are not there with the file naming each (at most 10000). A file a script names only while playing is not seen",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: always,
        run: uses_command,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    path: PathBuf,
}

fn uses_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    let project = session.script_dir();
    let path = session.allowed(&project.join(&p.path), Access::Read)?;
    if !path.is_file() {
        return Err(CommandError::Said(crate::msg!("{path} is not a file", path = path.display())));
    }
    let project = session.allowed(&project, Access::Read)?;
    let relative = relative_to(&project, &path).ok_or_else(|| CommandError::Said(crate::msg!("{path} is not inside the project", path = path.display())))?;
    let walked = walk(&project, std::slice::from_ref(&relative), |_| true);
    let uses: Vec<&String> = walked.files.iter().filter(|f| **f != relative).collect();
    let missing: Vec<Value> = walked.missing.iter().map(|m| json!({ "file": m.file, "by": m.by })).collect();
    Ok(json!({ "path": relative, "uses": uses, "missing": missing }))
}

/// `path` relative to `project`, with `/` between its parts; `None` outside it.
pub fn relative_to(project: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(project).ok()?;
    let parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `relative` (with `/`) inside `project`.
pub fn inside(project: &Path, relative: &str) -> PathBuf {
    relative.split('/').filter(|part| !part.is_empty()).fold(project.to_path_buf(), |path, part| path.join(part))
}

/// A named path made plain: `\` as `/`, `.` and `..` worked out, relative to the project; `None`
/// for one outside it (absolute, or above it).
pub fn plain(named: &str) -> Option<String> {
    // A drive path (`C:/…`) is outside on every system, and doubled separators read as one.
    if bayleaf_core::files::names_absolute(named) {
        return None;
    }
    let named = bayleaf_core::files::tidy_named(named);
    let path = Path::new(&named);
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if named.starts_with('/') || parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Whether text names a file by one of [`NAMED_EXTENSIONS`].
fn names_a_file(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    !text.is_empty() && text.len() <= 1024 && NAMED_EXTENSIONS.iter().any(|e| lower.ends_with(&format!(".{e}")))
}

/// One step into a JSON value: an object's key or a list's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Key(String),
    Index(usize),
}

/// A text in a JSON value that names a file, and the way to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The steps from the top of the file to the value (to the object holding it, for a key).
    pub steps: Vec<Step>,
    pub text: String,
    /// It is an object's key, not a value.
    pub key: bool,
}

/// Every text in a JSON value that `names` says names a file, with the way to it, in order; with
/// `keys`, objects' keys too (a table by file). An object's or element's `name` is a name, not a
/// file.
pub fn json_names_at(value: &Value, steps: &mut Vec<Step>, keys: bool, names: &dyn Fn(&str) -> bool, out: &mut Vec<Found>) {
    match value {
        Value::String(text) if names(text) => out.push(Found { steps: steps.clone(), text: text.clone(), key: false }),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                steps.push(Step::Index(index));
                json_names_at(item, steps, keys, names, out);
                steps.pop();
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                if keys && names(key) {
                    out.push(Found { steps: steps.clone(), text: key.clone(), key: true });
                }
                if key.as_str() == "name" {
                    continue;
                }
                steps.push(Step::Key(key.clone()));
                json_names_at(item, steps, keys, names, out);
                steps.pop();
            }
        }
        _ => {}
    }
}

/// Every text in a JSON file that names a project file by its extension.
fn json_names(value: &Value, out: &mut Vec<String>) {
    let mut found = Vec::new();
    json_names_at(value, &mut Vec::new(), false, &names_a_file, &mut found);
    out.extend(found.into_iter().map(|f| f.text));
}

/// The files a glTF model's buffers and images name, beside it (not those built into it), each
/// with where it is named (`buffers[0].uri`) and the text as written.
pub fn gltf_names_at(value: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for list in ["buffers", "images"] {
        for (index, item) in value[list].as_array().into_iter().flatten().enumerate() {
            if let Some(uri) = item["uri"].as_str().filter(|u| !u.is_empty() && !u.starts_with("data:")) {
                out.push((format!("{list}[{index}].uri"), uri.to_owned()));
            }
        }
    }
    out
}

/// The files a glTF model's buffers and images name, beside it (not those built into it).
fn gltf_names(value: &Value, out: &mut Vec<String>) {
    out.extend(gltf_names_at(value).into_iter().map(|(_, uri)| uri.replace("%20", " ")));
}

/// The files an OBJ model (`mtllib`) or its materials file (`map_…`, `bump`, `disp`, `norm`) names,
/// beside it, each with its line (counted from 1) and the text as written. A map's options come
/// before its file, so the file is the line's last word.
pub fn obj_names_at(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let key = key.to_ascii_lowercase();
        if key == "mtllib" {
            let rest: Vec<&str> = words.collect();
            if !rest.is_empty() {
                out.push((number + 1, rest.join(" ")));
            }
        } else if (key.starts_with("map_") || matches!(key.as_str(), "bump" | "disp" | "norm" | "refl"))
            && let Some(last) = words.next_back()
        {
            out.push((number + 1, last.to_owned()));
        }
    }
    out
}

/// The files an OBJ model or its materials file names, beside it.
fn obj_names(text: &str, out: &mut Vec<String>) {
    out.extend(obj_names_at(text).into_iter().map(|(_, name)| name));
}

/// The project files `file` (relative to `project`) names directly, relative to the project and
/// plain ([`plain`]), in the order found, each once; a named path outside the project is left out.
pub fn named_by(project: &Path, file: &str) -> Vec<String> {
    let full = inside(project, file);
    let extension = Path::new(file).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    let beside = |name: &str| if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
    let too_large = bayleaf_core::files::len(&full).is_ok_and(|len| len > MAX_READ_BYTES);
    let mut named = Vec::new();
    if !too_large {
        match extension.as_str() {
            "gltf" => {
                if let Some(value) = bayleaf_core::files::read(&full).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                    let mut found = Vec::new();
                    gltf_names(&value, &mut found);
                    named.extend(found.iter().map(|n| beside(n)));
                }
            }
            "obj" | "mtl" => {
                if let Ok(bytes) = bayleaf_core::files::read(&full) {
                    let mut found = Vec::new();
                    obj_names(&String::from_utf8_lossy(&bytes), &mut found);
                    named.extend(found.iter().map(|n| beside(n)));
                }
            }
            e if JSON_EXTENSIONS.contains(&e) => {
                if let Some(value) = bayleaf_core::files::read(&full).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                    json_names(&value, &mut named);
                }
            }
            _ => {}
        }
    }
    // Import settings go with the file they are for.
    let settings = bayleaf_render::assets::import::settings_path(&full);
    if bayleaf_core::files::is_file(&settings) {
        named.push(format!("{file}.{}", bayleaf_render::assets::import::SETTINGS_EXTENSION));
    }
    let mut seen = BTreeSet::new();
    named.into_iter().filter_map(|n| plain(&n)).filter(|n| n != file && seen.insert(n.clone())).collect()
}

/// A file a project file names outside the project. The game takes only the project's files, so
/// it would not have it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Outside {
    /// The file named: a full path, with `/`.
    pub path: String,
    /// The name as the file writes it.
    pub written: String,
    /// When the full path leads back into the project, the file there, relative to the project
    /// folder: the game still lacks it, as it finds files only by their place in the project.
    pub inside: Option<String>,
}

/// The full path of a name not made from the project folder: an absolute one, or one that climbs
/// above the project folder (`joined`: as written, or for a model's name, joined to the model's
/// folder); `None` for a name inside the project. A name written with doubled separators
/// (`C:/\/Folder/…`) reads as the plain one.
pub fn outside_path(project: &Path, joined: &str) -> Option<PathBuf> {
    if plain(joined).is_some() {
        return None;
    }
    let tidy = bayleaf_core::files::tidy_named(joined);
    let full = if bayleaf_core::files::names_absolute(&tidy) { PathBuf::from(&tidy) } else { project.join(&tidy) };
    Some(bayleaf_core::files::plain(&full))
}

/// What a name [`outside_path`] gives a full path for stands for (`written`: the name as written).
pub fn outside(project: &Path, written: String, joined: &str) -> Option<Outside> {
    let full = outside_path(project, joined)?;
    let inside = relative_to(&bayleaf_core::files::plain(project), &full);
    Some(Outside { path: full.to_string_lossy().replace('\\', "/"), written, inside })
}

/// The files `file` (relative to `project`) names outside the project, each once, in the order
/// found: absolute names and names that climb above the project folder. The same readers as
/// [`named_by`]; a JSON file's names of fonts and game text count too.
pub fn outside_named_by(project: &Path, file: &str) -> Vec<Outside> {
    let full = inside(project, file);
    if bayleaf_core::files::len(&full).is_ok_and(|len| len > MAX_READ_BYTES) {
        return Vec::new();
    }
    let extension = Path::new(file).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    // A model names its files beside it; an absolute name stands as it is.
    let beside = |name: &str| {
        if folder.is_empty() || bayleaf_core::files::names_absolute(name) { name.to_owned() } else { format!("{folder}/{name}") }
    };
    let read_json = || bayleaf_core::files::read(&full).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    // Each name as written, and as a path from the project folder.
    let mut names: Vec<(String, String)> = Vec::new();
    match extension.as_str() {
        "gltf" => {
            if let Some(value) = read_json() {
                names.extend(gltf_names_at(&value).into_iter().map(|(_, uri)| (uri.clone(), beside(&uri.replace("%20", " ")))));
            }
        }
        "obj" | "mtl" => {
            if let Ok(bytes) = bayleaf_core::files::read(&full) {
                names.extend(obj_names_at(&String::from_utf8_lossy(&bytes)).into_iter().map(|(_, name)| (name.clone(), beside(&name))));
            }
        }
        e if JSON_EXTENSIONS.contains(&e) => {
            if let Some(value) = read_json() {
                let mut found = Vec::new();
                json_names_at(&value, &mut Vec::new(), true, &crate::usages::can_be_named, &mut found);
                names.extend(found.into_iter().map(|f| (f.text.clone(), f.text)));
            }
        }
        _ => {}
    }
    let mut seen = BTreeSet::new();
    names.into_iter().filter_map(|(written, joined)| outside(project, written, &joined)).filter(|o| seen.insert(o.written.clone())).collect()
}

/// A named file that is not there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Missing {
    /// The file named, relative to the project.
    pub file: String,
    /// The file naming it.
    pub by: String,
}

/// What a walk from some files found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walked {
    /// The files reached, the starting ones among them (when they are there), relative to the project.
    pub files: BTreeSet<String>,
    /// Named files that are not there, in order, at most [`MAX_MISSING`].
    pub missing: Vec<Missing>,
    /// For each file reached through another, the first file found naming it.
    pub through: BTreeMap<String, String>,
}

/// Every file `roots` use, following what each names while `follow` says to step into it (a file
/// not followed is still counted as used, but what it names is not walked).
pub fn walk(project: &Path, roots: &[String], follow: impl Fn(&str) -> bool) -> Walked {
    let mut walked = Walked::default();
    // Kept apart from the list, so a file naming very many missing files takes no longer to walk
    // than one naming as many that are there.
    let mut missing: BTreeSet<Missing> = BTreeSet::new();
    let mut pending: Vec<String> = Vec::new();
    for root in roots {
        if bayleaf_core::files::is_file(inside(project, root)) {
            if walked.files.insert(root.clone()) {
                pending.push(root.clone());
            }
        } else if missing.len() < MAX_MISSING {
            missing.insert(Missing { file: root.clone(), by: String::new() });
        }
    }
    while let Some(file) = pending.pop() {
        if walked.files.len() > MAX_WALKED {
            break;
        }
        for named in named_by(project, &file) {
            if walked.files.contains(&named) {
                continue;
            }
            if !bayleaf_core::files::is_file(inside(project, &named)) {
                if missing.len() < MAX_MISSING {
                    missing.insert(Missing { file: named, by: file.clone() });
                }
                continue;
            }
            walked.files.insert(named.clone());
            walked.through.insert(named.clone(), file.clone());
            if follow(&named) {
                pending.push(named);
            }
        }
    }
    walked.missing = missing.into_iter().collect();
    walked
}

#[cfg(test)]
mod tests {
    use super::{named_by, plain, walk};

    #[test]
    fn named_paths_are_made_plain_and_kept_inside_the_project() {
        assert_eq!(plain("models\\crate.obj").as_deref(), Some("models/crate.obj"));
        assert_eq!(plain("./a/../b/c.png").as_deref(), Some("b/c.png"));
        for outside in ["../up.png", "/etc/passwd.png", "a/../../b.png", ""] {
            assert_eq!(plain(outside), None, "{outside:?}");
        }
    }

    #[test]
    fn a_scene_uses_what_its_files_name_in_turn_and_tells_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("bayleaf-uses-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["scenes", "materials", "models", "art"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
        write(
            "scenes/main.bscene",
            r#"{"objects": [{"name": "decoy.png", "components": {"mesh": {"material": "materials/stone.bmaterial"}, "model": {"path": "models/crate.obj"}, "scripts": [{"path": "spin.bscript", "properties": {"target": "scenes/next.bscene"}}]}}], "settings": {"lighting": "gone.blight"}}"#,
        );
        write("materials/stone.bmaterial", r#"{"nodes": [{"values": {"image": "art/stone.png"}}]}"#);
        write("art/stone.png", "");
        write("models/crate.obj", "mtllib crate.mtl\nv 0 0 0\n");
        write("models/crate.mtl", "newmtl a\nmap_Kd -s 1 1 1 ../art/crate.png\n");
        write("art/crate.png", "");
        write("art/crate.png.bimport", "{}");
        write("spin.bscript", r#"{"nodes": [{"values": {"sound": "art/hit.wav"}}]}"#);
        write("scenes/next.bscene", r#"{"objects": []}"#);

        assert_eq!(named_by(&dir, "models/crate.obj"), ["models/crate.mtl"]);
        let walked = walk(&dir, &["scenes/main.bscene".to_owned()], |_| true);
        let files: Vec<&str> = walked.files.iter().map(String::as_str).collect();
        for used in [
            "materials/stone.bmaterial",
            "art/stone.png",
            "models/crate.obj",
            "models/crate.mtl",
            "art/crate.png",
            "art/crate.png.bimport",
            "spin.bscript",
            "scenes/next.bscene",
        ] {
            assert!(files.contains(&used), "{used} is used: {files:?}");
        }
        assert!(!files.iter().any(|f| f.contains("decoy")), "an object's name is not a file");
        let missing: Vec<(&str, &str)> = walked.missing.iter().map(|m| (m.file.as_str(), m.by.as_str())).collect();
        assert_eq!(missing, [("art/hit.wav", "spin.bscript"), ("gone.blight", "scenes/main.bscene")]);

        // A file not followed is used, but what it names is not walked.
        let short = walk(&dir, &["scenes/main.bscene".to_owned()], |f| !f.ends_with(".bmaterial"));
        assert!(short.files.contains("materials/stone.bmaterial") && !short.files.contains("art/stone.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_naming_very_many_missing_files_lists_a_bounded_number() {
        let dir = std::env::temp_dir().join(format!("bayleaf-uses-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let names: Vec<String> = (0..super::MAX_MISSING + 500).map(|n| format!("gone/m{n:06}.png")).collect();
        std::fs::write(dir.join("s.bscene"), serde_json::json!({ "objects": [], "names": names }).to_string()).unwrap();
        let walked = walk(&dir, &["s.bscene".to_owned()], |_| true);
        assert!(!walked.missing.is_empty() && walked.missing.len() < names.len(), "{} of {} listed", walked.missing.len(), names.len());
        assert!(walked.missing.windows(2).all(|w| w[0] < w[1]), "in order, each once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn asset_uses_lists_a_new_projects_scene_needs_and_stays_inside_the_roots() {
        use serde_json::json;
        let registry = crate::CommandRegistry::with_builtins();
        let mut session = crate::Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-uses-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
        let used = registry.execute(&mut session, "asset.uses", &json!({"path": "scenes/main.bscene"})).unwrap();
        let uses: Vec<&str> = used["uses"].as_array().unwrap().iter().filter_map(|u| u.as_str()).collect();
        assert!(uses.iter().any(|u| u.ends_with(".bscript")) && uses.iter().any(|u| u.ends_with(".bmaterial")), "{used}");
        assert!(used["missing"].as_array().unwrap().is_empty(), "{used}");

        let inside = dir.join("scenes");
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap()));
        assert!(registry.execute(&mut session, "asset.uses", &json!({"path": dir.join("scripts").join("spin.bscript")})).is_err(), "outside the read roots");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_export_check_finds_a_missing_file_a_scene_uses_through_a_material() {
        use serde_json::json;
        let registry = crate::CommandRegistry::with_builtins();
        let mut session = crate::Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-uses-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
        let used = registry.execute(&mut session, "asset.uses", &json!({"path": "scenes/main.bscene"})).unwrap();
        let material = used["uses"].as_array().unwrap().iter().filter_map(|u| u.as_str()).find(|u| u.ends_with(".bmaterial")).unwrap().to_owned();
        let text = std::fs::read_to_string(dir.join(&material)).unwrap();
        let mut graph: serde_json::Value = serde_json::from_str(&text).unwrap();
        graph["nodes"].as_array_mut().unwrap().push(json!({"id": 999, "kind": "texture", "position": [0.0, 0.0], "values": {"image": "art/gone.png"}}));
        std::fs::write(dir.join(&material), graph.to_string()).unwrap();

        let report = registry.execute(&mut session, "project.export.check", &json!({})).unwrap();
        let found =
            report["findings"].as_array().unwrap().iter().any(|f| f["message"].as_str().is_some_and(|m| m.contains("art/gone.png") && m.contains(&material)));
        assert!(found, "the missing image is found through the material: {report}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

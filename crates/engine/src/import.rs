//! Bringing files into a project: `asset.import` copies models, images, sounds and fonts from outside
//! (a drop from the system, or an agent) into a folder of the project, checking first that each
//! can be read, so nothing half-imported stays behind. Models and images get import settings beside
//! them, starting with the project's import defaults (`asset.importSettings.get`/`.set`,
//! `.applyDefaults`). A file of a kind a plugin of the project imports goes through its importer
//! (`crate::plugins::importers`). `scene.file.place` puts a model or sound in the scene
//! as an object, and `scene.image.apply` makes an image an object's look.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_render::assets::import::{ImportSettings, settings_path};
use bayleaf_scene::components::SOUND_EXTENSIONS;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Most files one `asset.import` brings in.
pub const MAX_IMPORTED: usize = 256;

/// What a file brought in is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Model,
    Image,
    Sound,
    Font,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            e if bayleaf_render::assets::MODEL_EXTENSIONS.contains(&e) => Some(Kind::Model),
            e if bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&e) => Some(Kind::Image),
            e if SOUND_EXTENSIONS.contains(&e) => Some(Kind::Sound),
            e if bayleaf_render::assets::font::FONT_EXTENSIONS.contains(&e) => Some(Kind::Font),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Model => "model",
            Kind::Image => "image",
            Kind::Sound => "sound",
            Kind::Font => "font",
        }
    }
}

/// Why a file cannot be brought in, by its extension.
fn not_importable(path: &Path) -> String {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    match extension.as_str() {
        "dae" | "blend" | "3ds" | "stl" | "ply" => {
            format!("{name}: .{extension} models are not read yet; export the model as glTF (.glb), OBJ or FBX and bring that in")
        }
        "woff" | "woff2" | "ttc" | "otc" | "fon" | "fnt" | "pfb" => {
            format!("{name}: .{extension} fonts are not read yet; bring in the font as TrueType (.ttf) or OpenType (.otf)")
        }
        "ktx2" | "hdr" | "webp" | "tga" | "bmp" | "tif" | "tiff" | "gif" | "dds" | "psd" => {
            format!("{name}: .{extension} images are not read yet; save it as PNG, JPEG or OpenEXR")
        }
        "" => format!("{name}: a file without an extension cannot be brought in"),
        _ => format!(
            "{name}: .{extension} files cannot be brought in; models are glTF (.glb, .gltf), OBJ or FBX, images PNG, JPEG or OpenEXR, fonts TrueType (.ttf) or OpenType (.otf), sounds {}",
            SOUND_EXTENSIONS.iter().map(|e| e.to_ascii_uppercase()).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// Reads the file as the engine would, so a broken one is refused before anything is copied.
fn check_readable(path: &Path, kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Model => bayleaf_render::assets::load_model(path).map(|_| ()),
        Kind::Image => bayleaf_render::assets::load_image(path).map(|_| ()),
        Kind::Sound => check_sound(path),
        Kind::Font => bayleaf_render::assets::font::read_font(path).and_then(|bytes| bayleaf_render::assets::font::font_info(&bytes)).map(|_| ()),
    }
}

#[cfg(feature = "audio")]
fn check_sound(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if meta.len() > bayleaf_render::assets::MAX_FILE_BYTES {
        return Err(format!("{} is larger than {} MiB", path.display(), bayleaf_render::assets::MAX_FILE_BYTES >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    bayleaf_audio::Clip::decode(&bytes, &extension, 48_000).map(|_| ()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether a sound can be played straight from its file.
#[cfg(feature = "audio")]
fn streamable(path: &Path) -> Result<(), String> {
    bayleaf_audio::can_stream(path).map(|_| ())
}

/// Without sound built in, nothing plays, so streaming is not refused.
#[cfg(not(feature = "audio"))]
fn streamable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Without sound built in, a sound is only checked for being a readable file of a fitting size.
#[cfg(not(feature = "audio"))]
fn check_sound(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if meta.len() > bayleaf_render::assets::MAX_FILE_BYTES {
        return Err(format!("{} is larger than {} MiB", path.display(), bayleaf_render::assets::MAX_FILE_BYTES >> 20));
    }
    Ok(())
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, params, mutates, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled: always, run };
    vec![
        spec(
            "asset.import",
            "Import Files",
            "{files: [path], folder?}: copies models (.glb, .gltf, .obj or .fbx with the files it names), images (.png, .jpg), sounds and fonts (.ttf, .otf) into a folder of the project (relative to the project folder; the project folder when left out), each read first, so a file that cannot be read says why and nothing is copied. A file of a kind a plugin of the project imports (project.plugins.list: importers) is copied in and imported by it, which writes what it makes of it as project files. A name already taken gets a number. Models, images, sounds, fonts and plugin-imported files get import settings beside them. A file already in the project stays where it is. Returns {imported: [{path, kind, source, importer?, made?}]}, paths relative to the project folder; kind is \"plugin\" for a plugin's import, made the files it wrote",
            Mutates::No,
            asset_import,
        ),
        spec(
            "asset.importSettings.get",
            "Import Settings",
            "{path}: how a model, image, sound or font of the project is read: {settings: {model?: {scale, upAxis: \"y\" | \"z\", objects?}, image?: {mipmaps, colorSpace, compression, sharp}, sound?: {stream}, font?: {ranges: [\"digits\" | \"latin\" | \"latinExtended\" | \"greek\" | \"cyrillic\"], text?, atlasSize: 256 | 512 | 1024 | 2048 | 4096, atlas: \"distance\" | \"coverage\"}, plugin?: {importer, settings, made}}, saved}; saved is false while it has only the defaults. A file a plugin imports has plugin: its importer, its settings (the fields the importer's manifest describes) and the files its last import made",
            Mutates::No,
            import_settings_get,
        ),
        spec(
            "asset.importSettings.set",
            "Set Import Settings",
            "{path, settings: {model?: {scale, upAxis, objects?}, image?: {mipmaps, colorSpace, compression, sharp?}, sound?: {stream}, font?: {ranges?, text?, atlasSize?, atlas?}, plugin?: {settings}}}: saves how a model, image, sound or font is read, beside it; scenes using it read it again (a font's atlas is baked again when next drawn, or now with asset.font.rebuild). A file a plugin imports takes plugin.settings (fields left out keep theirs) and is imported again with them. Returns {path} of the settings file, and for a plugin's import {path, made}",
            Mutates::No,
            import_settings_set,
        ),
        spec(
            "asset.importSettings.applyDefaults",
            "Apply Import Defaults",
            "{folder?, kinds?: [\"image\" | \"model\" | \"sound\" | \"font\"]}: writes the project's import defaults (settings.import, Project Settings > Import) into the import settings of every image, model, sound and font in a folder of the project and the folders in it (relative to the project folder; the whole project when left out), for the kinds given (every kind when left out); scenes using them read them again. An image keeps no block compression unless its sides are multiples of 4, and a sound that cannot stream does not. Returns {changed: [{path, note?}]}, paths relative to the project folder, of the files whose settings changed",
            Mutates::No,
            apply_defaults,
        ),
        spec(
            "scene.file.place",
            "Place File",
            "{path, parent?, index?, position?: [x, y, z], asObjects?}: a model, a sound, a font or a tile set of the project as a new object named after it (a Mesh drawing the model, an Audio Source playing the sound, a Text Label in the font, a Sprite with a Sprite Animation playing a sprite sheet's clips, sized by its pixels per unit, or a Tile Map of a tile set without clips), at position (world units; the origin when left out). A glTF model with asObjects (by default its import settings' objects) becomes an object for each of its nodes under that one, linked to the file as a prefab copy is: scene.prefab.update reads the file again; its nodes' custom properties set them up (docs/automation.md). Returns {id, notes?}, notes saying what of the properties could not be used",
            Mutates::Scene,
            file_place,
        ),
        spec(
            "scene.image.apply",
            "Apply Image",
            "{id, image}: an image of the project becomes the object's look: a sprite shows it; a mesh gets a new material beside the image that shows it (named after it). Returns {material?}: the material made",
            Mutates::Scene,
            image_apply,
        ),
        spec(
            "scene.mesh.materialGraph",
            "Material Graph from Model",
            "{id, part?}: the own material of the model the object's mesh draws (of part `part`, counted from 0; the first when left out) becomes a material graph beside the model, which the mesh then uses; the material's images are written beside it as PNG files. Returns {material, images, leftOut}: leftOut names what the graph cannot do yet (a normal map, occlusion, cutting out by alpha, hidden back faces, unlit); its images read the texture coordinates the model gives them (the first set or the second, moved by its texture transform)",
            Mutates::Scene,
            crate::model_material::mesh_material_graph,
        ),
    ]
}

/// `path` as scenes name it: relative to the project folder, with `/`.
pub(crate) fn relative(session: &Session, path: &Path) -> String {
    let base = session.script_dir();
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (base, path) = (canonical(&base), canonical(path));
    path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/").trim_start_matches("//?/").to_owned()
}

/// Whether `path` lies inside the project folder.
fn in_project(session: &Session, path: &Path) -> bool {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    session.project_dir().is_some_and(|project| canonical(path).starts_with(canonical(project)))
}

/// A path in `folder` named `stem` (and `extension`, if any) that is not taken: "Crate", then
/// "Crate 2", "Crate 3"...
pub(crate) fn free_path(folder: &Path, stem: &str, extension: Option<&str>) -> Result<PathBuf, CommandError> {
    let name = |n: usize| {
        let stem = if n == 1 { stem.to_owned() } else { format!("{stem} {n}") };
        match extension {
            Some(e) => format!("{stem}.{e}"),
            None => stem,
        }
    };
    (1..1000)
        .map(|n| folder.join(name(n)))
        .find(|p| !p.exists() && !settings_path(p).exists())
        .ok_or_else(|| CommandError::Said(crate::msg!("{folder} has too many files named {stem}", folder = folder.display(), stem = stem)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportParams {
    files: Vec<PathBuf>,
    #[serde(default)]
    folder: PathBuf,
}

/// One file to bring in, once checked: where from, the files beside it it needs, and its kind.
struct Planned {
    source: PathBuf,
    /// The engine's own kind, or `None` for a plugin's import.
    kind: Option<Kind>,
    /// For a model: the files it names, relative to its folder.
    beside: Vec<PathBuf>,
    /// The plugin's importer that brings it in.
    importer: Option<crate::plugins::importers::Found>,
}

fn asset_import(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ImportParams = parse(params)?;
    if p.files.is_empty() {
        return Err(CommandError::BadParams("name at least one file".to_owned()));
    }
    if p.files.len() > MAX_IMPORTED {
        return Err(CommandError::BadParams(format!("at most {MAX_IMPORTED} files at once")));
    }
    let folder = session.allowed(&session.script_dir().join(&p.folder), Access::Write)?;
    if !folder.is_dir() {
        return Err(CommandError::BadParams(format!("{} is not a folder", folder.display())));
    }
    // Everything is checked before anything is copied.
    let mut planned = Vec::new();
    for file in &p.files {
        // A relative path starts at the project folder, like every other path agents give.
        let source = session.allowed(&session.script_dir().join(file), Access::Read)?;
        if !source.is_file() {
            return Err(CommandError::BadParams(format!("{} is not a file", source.display())));
        }
        let Some(kind) = Kind::of(&source) else {
            // A plugin of the project may import it: its importer reads it once it is copied in.
            let importer = crate::plugins::importers::find(session, &source)?.ok_or_else(|| CommandError::Failed(not_importable(&source)))?;
            planned.push(Planned { source, kind: None, beside: Vec::new(), importer: Some(importer) });
            continue;
        };
        check_readable(&source, kind).map_err(CommandError::Failed)?;
        let beside = if kind == Kind::Model { bayleaf_render::assets::model_files(&source).map_err(CommandError::Failed)? } else { Vec::new() };
        let source_folder = source.parent().unwrap_or(Path::new("."));
        for extra in &beside {
            session.allowed(&source_folder.join(extra), Access::Read)?;
        }
        planned.push(Planned { source, kind: Some(kind), beside, importer: None });
    }
    let mut created: Vec<PathBuf> = Vec::new();
    let mut written: Vec<String> = Vec::new();
    let mut imported = Vec::new();
    let result = (|| -> Result<(), CommandError> {
        for plan in &planned {
            let path = if in_project(session, &plan.source) {
                // Already in the project: it stays, and gains settings if it has none.
                plan.source.clone()
            } else {
                copy_in(session, plan, &folder, &mut created)?
            };
            if let Some(found) = &plan.importer {
                // What the plugin made goes with it if a later file fails.
                let mut made = Vec::new();
                let had_settings = settings_path(&path).is_file();
                // A file already in the project keeps the settings it has.
                let (settings, _, _) = crate::plugins::importers::settings_of(found, &path)?;
                let done = crate::plugins::importers::import(session, found, &path, &settings, &mut made);
                if !had_settings {
                    created.push(settings_path(&path));
                }
                // The files it wrote may have been there before (the plugin chose where): they
                // are never taken away, only named if the import fails.
                written.extend(made);
                let done = done?;
                imported.push(
                    json!({ "path": relative(session, &path), "kind": "plugin", "source": plan.source, "importer": done["importer"], "made": done["made"] }),
                );
                continue;
            }
            let kind = plan.kind.unwrap_or(Kind::Model);
            let mut entry = json!({ "path": relative(session, &path), "kind": kind.word(), "source": plan.source });
            // It starts with the project's import defaults.
            if let Some((settings, note)) = project_defaults_for(session, &path)
                && !settings_path(&path).exists()
            {
                let at = session.allowed(&settings_path(&path), Access::Write)?;
                std::fs::write(&at, settings.to_text()).map_err(|e| CommandError::Said(crate::msg!("cannot write {at}: {e}", at = at.display(), e = e)))?;
                created.push(at);
                if let Some(note) = note {
                    entry["note"] = json!(note);
                }
            }
            imported.push(entry);
        }
        Ok(())
    })();
    if let Err(problem) = result {
        // Nothing half-imported stays: newest first, so folders are empty when their turn comes.
        for path in created.iter().rev() {
            if path.is_dir() {
                let _ = std::fs::remove_dir(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
        if !written.is_empty() {
            return Err(CommandError::Failed(format!("{problem} (a plugin's importer had written {}, which stay)", written.join(", "))));
        }
        return Err(problem);
    }
    Ok(json!({ "imported": imported }))
}

/// Copies one checked file (and what it names beside it) into `folder`; a model with files beside
/// it gets a folder of its own, so their names cannot clash with others.
fn copy_in(session: &Session, plan: &Planned, folder: &Path, created: &mut Vec<PathBuf>) -> Result<PathBuf, CommandError> {
    let failed = |what: &Path, e: std::io::Error| CommandError::Said(crate::msg!("cannot copy {what}: {e}", what = what.display(), e = e));
    let stem = plan.source.file_stem().map_or_else(|| "Imported".to_owned(), |s| s.to_string_lossy().into_owned());
    let file_name = plan.source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let extension = plan.source.extension().map(|e| e.to_string_lossy().into_owned());
    if plan.beside.is_empty() {
        let to = session.allowed(&free_path(folder, &stem, extension.as_deref())?, Access::Write)?;
        std::fs::copy(&plan.source, &to).map_err(|e| failed(&plan.source, e))?;
        created.push(to.clone());
        return Ok(to);
    }
    let own = session.allowed(&free_path(folder, &stem, None)?, Access::Write)?;
    std::fs::create_dir(&own).map_err(|e| failed(&own, e))?;
    created.push(own.clone());
    let to = own.join(&file_name);
    std::fs::copy(&plan.source, &to).map_err(|e| failed(&plan.source, e))?;
    created.push(to.clone());
    let source_folder = plan.source.parent().unwrap_or(Path::new("."));
    for extra in &plan.beside {
        let target = session.allowed(&own.join(extra), Access::Write)?;
        // Folders the model names its files in, made as needed.
        let mut missing: Vec<PathBuf> = target.parent().into_iter().flat_map(Path::ancestors).take_while(|d| !d.exists()).map(Path::to_path_buf).collect();
        missing.reverse();
        for dir in missing {
            std::fs::create_dir(&dir).map_err(|e| failed(&dir, e))?;
            created.push(dir);
        }
        let from = source_folder.join(extra);
        std::fs::copy(&from, &target).map_err(|e| failed(&from, e))?;
        created.push(target);
    }
    Ok(to)
}

/// The files a model at `source` names beside it (none for another kind of file), each checked
/// for reading.
pub(crate) fn files_beside(session: &Session, source: &Path) -> Result<Vec<PathBuf>, CommandError> {
    if Kind::of(source) != Some(Kind::Model) {
        return Ok(Vec::new());
    }
    let beside = bayleaf_render::assets::model_files(source).map_err(CommandError::Failed)?;
    let source_folder = source.parent().unwrap_or(Path::new("."));
    for extra in &beside {
        session.allowed(&source_folder.join(extra), Access::Read)?;
    }
    Ok(beside)
}

/// Copies `source` from outside the project into `folder` as `asset.import` copies a file (a model
/// with the files it names beside it, `beside` from [`files_beside`]), under a name not taken;
/// every path made goes into `created`, so a caller that fails later can take them away.
pub(crate) fn copy_into(session: &Session, source: &Path, beside: Vec<PathBuf>, folder: &Path, created: &mut Vec<PathBuf>) -> Result<PathBuf, CommandError> {
    copy_in(session, &Planned { source: source.to_path_buf(), kind: Kind::of(source), beside, importer: None }, folder, created)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

/// A model or image of the project, checked for reading (or writing its settings).
fn settings_target(session: &Session, path: &Path, access: Access) -> Result<PathBuf, CommandError> {
    let file = session.allowed(&session.script_dir().join(path), Access::Read)?;
    if !file.is_file() {
        return Err(CommandError::BadParams(format!("{} is not a file", file.display())));
    }
    if ImportSettings::defaults_for(&file).is_none() {
        return Err(CommandError::BadParams(format!("{} has no import settings: only models, images, sounds and fonts do", file.display())));
    }
    session.allowed(&settings_path(&file), access)?;
    Ok(file)
}

/// A file of the project a plugin imports, checked for reading (or writing its settings), with
/// its importer; `None` for a file of the engine's own kinds.
fn plugin_target(session: &Session, path: &Path, access: Access) -> Result<Option<(PathBuf, crate::plugins::importers::Found)>, CommandError> {
    let file = session.allowed(&session.script_dir().join(path), Access::Read)?;
    if !file.is_file() || ImportSettings::defaults_for(&file).is_some() {
        return Ok(None);
    }
    let Some(found) = crate::plugins::importers::find(session, &file)? else { return Ok(None) };
    session.allowed(&settings_path(&file), access)?;
    Ok(Some((file, found)))
}

fn import_settings_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    if let Some((file, found)) = plugin_target(session, &p.path, Access::Read)? {
        let (settings, made, saved) = crate::plugins::importers::settings_of(&found, &file)?;
        return Ok(json!({ "settings": { "plugin": { "importer": found.id, "settings": settings, "made": made } }, "saved": saved }));
    }
    let file = settings_target(session, &p.path, Access::Read)?;
    let settings = ImportSettings::read_for(&file).map_err(CommandError::Failed)?;
    Ok(json!({ "settings": settings, "saved": settings_path(&file).is_file() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    path: PathBuf,
    settings: Value,
}

fn import_settings_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    if let Some((file, found)) = plugin_target(session, &p.path, Access::Write)? {
        let given = p.settings.as_object().ok_or_else(|| CommandError::BadParams("settings must be an object".to_owned()))?;
        if let Some(other) = given.keys().find(|k| *k != "plugin") {
            return Err(CommandError::BadParams(format!("{} is imported by a plugin: it has no {other:?} import settings", file.display())));
        }
        let (mut settings, mut made, _) = crate::plugins::importers::settings_of(&found, &file)?;
        if let Some(plugin) = given.get("plugin") {
            let plugin = plugin.as_object().ok_or_else(|| CommandError::BadParams("plugin must be an object".to_owned()))?;
            if let Some(other) = plugin.keys().find(|k| *k != "settings") {
                return Err(CommandError::BadParams(format!("plugin import settings take only settings, not {other:?}")));
            }
            merge(&mut settings, plugin.get("settings").unwrap_or(&json!({})))?;
        }
        let done = crate::plugins::importers::import(session, &found, &file, &settings, &mut made)?;
        return Ok(json!({ "path": settings_path(&file), "made": done["made"] }));
    }
    let file = settings_target(session, &p.path, Access::Write)?;
    let mut settings = ImportSettings::defaults_for(&file).ok_or_else(|| CommandError::Said(crate::msg!("no import settings for this file")))?;
    let given = p.settings.as_object().ok_or_else(|| CommandError::BadParams("settings must be an object".to_owned()))?;
    // Only the section for the file's kind; it may leave out values, which keep the defaults.
    for (key, value) in given {
        match key.as_str() {
            "model" if settings.model.is_some() => {
                let mut current = serde_json::to_value(&settings.model).unwrap_or_default();
                merge(&mut current, value)?;
                settings.model = Some(serde_json::from_value(current).map_err(|e| CommandError::BadParams(format!("model: {e}")))?);
            }
            "image" if settings.image.is_some() => {
                let mut current = serde_json::to_value(&settings.image).unwrap_or_default();
                merge(&mut current, value)?;
                settings.image = Some(serde_json::from_value(current).map_err(|e| CommandError::BadParams(format!("image: {e}")))?);
            }
            "sound" if settings.sound.is_some() => {
                let mut current = serde_json::to_value(&settings.sound).unwrap_or_default();
                merge(&mut current, value)?;
                settings.sound = Some(serde_json::from_value(current).map_err(|e| CommandError::BadParams(format!("sound: {e}")))?);
            }
            "font" if settings.font.is_some() => {
                let mut current = serde_json::to_value(&settings.font).unwrap_or_default();
                merge(&mut current, value)?;
                settings.font = Some(serde_json::from_value(current).map_err(|e| CommandError::BadParams(format!("font: {e}")))?);
            }
            other => return Err(CommandError::BadParams(format!("{} has no {other:?} import settings", file.display()))),
        }
    }
    settings.validate().map_err(CommandError::BadParams)?;
    if let Some(image) = &settings.image
        && image.compression != bayleaf_render::assets::import::Compression::None
    {
        let bytes = std::fs::read(&file).map_err(|e| CommandError::Said(crate::msg!("cannot read {file}: {e}", file = file.display(), e = e)))?;
        let pixels = bayleaf_render::assets::decode_image(&bytes).map_err(|e| CommandError::Said(crate::msg!("{file}: {e}", file = file.display(), e = e)))?;
        if !pixels.width.is_multiple_of(4) || !pixels.height.is_multiple_of(4) {
            return Err(CommandError::BadParams(format!(
                "block compression needs sides that are multiples of 4; {} is {} x {}",
                file.display(),
                pixels.width,
                pixels.height
            )));
        }
    }
    if settings.sound.as_ref().is_some_and(|s| s.stream) {
        streamable(&file).map_err(CommandError::BadParams)?;
    }
    let path = settings_path(&file);
    std::fs::write(&path, settings.to_text()).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    Ok(json!({ "path": path }))
}

/// The project's import defaults for `file`, fitted to it: block compression only for an image whose
/// sides are multiples of 4, streaming only for a sound that can stream. With what did not fit.
fn project_defaults_for(session: &Session, file: &Path) -> Option<(ImportSettings, Option<&'static str>)> {
    use bayleaf_render::assets::import::Compression;
    let mut settings = crate::project_cmds::settings_of(session).import.settings_for(file)?;
    let mut note = None;
    if let Some(image) = settings.image.as_mut()
        && image.compression != Compression::None
    {
        let pixels = std::fs::read(file).ok().and_then(|bytes| bayleaf_render::assets::decode_image(&bytes).ok());
        if !pixels.is_some_and(|p| p.width.is_multiple_of(4) && p.height.is_multiple_of(4)) {
            image.compression = Compression::None;
            note = Some("kept without block compression, which needs sides that are multiples of 4");
        }
    }
    if let Some(sound) = settings.sound.as_mut()
        && sound.stream
        && streamable(file).is_err()
    {
        sound.stream = false;
        note = Some("decoded whole when first played, as this kind of sound cannot stream");
    }
    Some((settings, note))
}

/// Most files one `asset.importSettings.applyDefaults` looks at.
const MAX_APPLIED: usize = 10_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyDefaultsParams {
    #[serde(default)]
    folder: Option<PathBuf>,
    #[serde(default)]
    kinds: Option<Vec<String>>,
}

fn apply_defaults(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ApplyDefaultsParams = parse(params)?;
    if session.project_dir().is_none() {
        return Err(CommandError::Said(crate::msg!("open a project first: the defaults are the project's")));
    }
    let kinds: Vec<Kind> = match &p.kinds {
        None => vec![Kind::Image, Kind::Model, Kind::Sound, Kind::Font],
        Some(words) => words
            .iter()
            .map(|w| [Kind::Image, Kind::Model, Kind::Sound, Kind::Font].into_iter().find(|k| k.word() == w))
            .collect::<Option<_>>()
            .ok_or_else(|| CommandError::BadParams("kinds holds \"image\", \"model\", \"sound\" or \"font\"".to_owned()))?,
    };
    let base = session.script_dir();
    let folder = session.allowed(&p.folder.as_ref().map_or_else(|| base.clone(), |f| base.join(f)), Access::Read)?;
    if !folder.is_dir() {
        return Err(CommandError::BadParams(format!("{} is not a folder", folder.display())));
    }
    if !in_project(session, &folder) {
        return Err(CommandError::BadParams(format!("{} is not inside the project", folder.display())));
    }
    // Every file of the folder and the folders in it, hidden folders left out.
    let mut files = Vec::new();
    let mut waiting = vec![folder];
    while let Some(dir) = waiting.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| CommandError::Said(crate::msg!("cannot read {dir}: {e}", dir = dir.display(), e = e)))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                waiting.push(path);
            } else if Kind::of(&path).is_some_and(|k| kinds.contains(&k)) {
                files.push(path);
                if files.len() > MAX_APPLIED {
                    return Err(CommandError::BadParams(format!("more than {MAX_APPLIED} files: pick a smaller folder")));
                }
            }
        }
    }
    files.sort();
    let mut changed = Vec::new();
    for file in files {
        let Some((defaults, note)) = project_defaults_for(session, &file) else { continue };
        let current = ImportSettings::read_for(&file).map_err(CommandError::Failed)?.unwrap_or_else(|| defaults.clone());
        let wanted = ImportSettings {
            model: defaults.model.clone().or(current.model.clone()),
            image: defaults.image.clone().or(current.image.clone()),
            sound: defaults.sound.clone().or(current.sound.clone()),
            font: defaults.font.clone().or(current.font.clone()),
            plugin: current.plugin.clone(),
            ..defaults
        };
        let path = settings_path(&file);
        if wanted == current && path.is_file() {
            continue;
        }
        let at = session.allowed(&path, Access::Write)?;
        std::fs::write(&at, wanted.to_text()).map_err(|e| CommandError::Said(crate::msg!("cannot write {at}: {e}", at = at.display(), e = e)))?;
        let mut entry = json!({ "path": relative(session, &file) });
        if let Some(note) = note {
            entry["note"] = json!(note);
        }
        changed.push(entry);
    }
    Ok(json!({ "changed": changed }))
}

/// Sets each field of `from` on `into` (both objects).
fn merge(into: &mut Value, from: &Value) -> Result<(), CommandError> {
    let (Some(into), Some(from)) = (into.as_object_mut(), from.as_object()) else {
        return Err(CommandError::BadParams("each part of the settings must be an object".to_owned()));
    };
    for (key, value) in from {
        into.insert(key.clone(), value.clone());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceParams {
    path: PathBuf,
    #[serde(default)]
    parent: Option<StableId>,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    position: Option<[f64; 3]>,
    #[serde(default, rename = "asObjects")]
    as_objects: Option<bool>,
}

fn file_place(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PlaceParams = parse(params)?;
    let file = session.allowed(&session.script_dir().join(&p.path), Access::Read)?;
    if !file.is_file() {
        return Err(CommandError::BadParams(format!("{} is not a file", file.display())));
    }
    if p.position.is_some_and(|v| !v.iter().all(|c| c.is_finite() && c.abs() <= 1e12)) {
        return Err(CommandError::BadParams("position must be three finite numbers".to_owned()));
    }
    let name = file.file_stem().map_or_else(|| "Object".to_owned(), |s| s.to_string_lossy().into_owned());
    let named = relative(session, &file);
    let as_objects = p
        .as_objects
        .unwrap_or_else(|| bayleaf_render::assets::import::ImportSettings::read_for(&file).ok().flatten().and_then(|s| s.model).is_some_and(|m| m.objects));
    if as_objects && Kind::of(&file) == Some(Kind::Model) {
        // One object for each node, linked to the file as a prefab copy is to its file.
        let mut notes = Vec::new();
        let objects = crate::model_objects::objects(session, &named, &mut notes)?;
        let id = *session.scene.import(&objects, p.parent, p.index)?.first().ok_or_else(|| CommandError::Said(crate::msg!("the model has no nodes")))?;
        let linked = session.scene.set(id, bayleaf_scene::components::Prefab::new(named.clone())).map_err(CommandError::from);
        if let Err(problem) = linked.and_then(|()| crate::model_objects::place_root(session, id, p.position)) {
            let _ = session.scene.delete_object(id);
            return Err(problem);
        }
        if notes.is_empty() {
            return Ok(json!({ "id": id }));
        }
        for note in &notes {
            session.log_line(crate::Level::Info, note.clone());
        }
        return Ok(json!({ "id": id, "notes": notes }));
    }
    let parts: Vec<(&str, Value)> = match Kind::of(&file) {
        Some(Kind::Model) => vec![("mesh", json!({ "model": named }))],
        Some(Kind::Sound) => vec![("audioSource", json!({ "clip": named }))],
        Some(Kind::Font) => vec![("textLabel", json!({ "text": "Text", "size": 1.0, "color": [1.0, 1.0, 1.0, 1.0], "font": named }))],
        Some(Kind::Image) => return Err(CommandError::BadParams("an image is not placed on its own: apply it to an object with scene.image.apply".to_owned())),
        None if file.extension().is_some_and(|e| e.eq_ignore_ascii_case(bayleaf_scene::tiles::EXTENSION)) => {
            let set = bayleaf_scene::tiles::TileSet::load(&file)?;
            if set.clips.is_empty() {
                vec![("tileMap", json!({ "tileSet": named }))]
            } else {
                vec![("sprite", json!({ "size": placed_size(&set) })), ("spriteAnimation", json!({ "sheet": named }))]
            }
        }
        None => return Err(CommandError::BadParams(format!("{} is not a model, a sound or a tile set", file.display()))),
    };
    let id = session.scene.create_object(p.parent, &name)?;
    let made = (|| -> Result<(), CommandError> {
        if p.index.is_some() {
            session.scene.reparent(id, p.parent, p.index)?;
        }
        for (component, value) in &parts {
            session.scene.add_component(id, component)?;
            let mut current = session.scene.component(id, component)?;
            merge(&mut current, value)?;
            session.scene.set_component(id, component, current)?;
        }
        if let Some(position) = p.position {
            let mut transform = session.scene.component(id, "transform")?;
            transform["position"] = json!(position);
            session.scene.set_component(id, "transform", transform)?;
        }
        Ok(())
    })();
    if let Err(problem) = made {
        let _ = session.scene.delete_object(id);
        return Err(problem);
    }
    Ok(json!({ "id": id }))
}

/// A sprite sheet's frame in scene units: its pixels over its pixels per unit, or its longer side
/// one unit when that is not set.
fn placed_size(set: &bayleaf_scene::tiles::TileSet) -> [f32; 2] {
    let [w, h] = set.tile_size.map(|s| s as f32);
    let per_unit = if set.pixels_per_unit > 0.0 { set.pixels_per_unit } else { w.max(h) };
    [w / per_unit, h / per_unit]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyParams {
    id: StableId,
    image: PathBuf,
}

fn image_apply(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ApplyParams = parse(params)?;
    let image = session.allowed(&session.script_dir().join(&p.image), Access::Read)?;
    if Kind::of(&image) != Some(Kind::Image) || !image.is_file() {
        return Err(CommandError::BadParams(format!("{} is not an image of the project (.png or .jpg)", image.display())));
    }
    let named = relative(session, &image);
    if session.scene.component(p.id, "sprite").is_ok() {
        let mut sprite = session.scene.component(p.id, "sprite")?;
        sprite["image"] = json!(named);
        session.scene.set_component(p.id, "sprite", sprite)?;
        return Ok(json!({}));
    }
    let mut mesh = session
        .scene
        .component(p.id, "mesh")
        .map_err(|_| CommandError::BadParams("the object has neither a mesh nor a sprite to show the image".to_owned()))?;
    let stem = image.file_stem().map_or_else(|| "Image".to_owned(), |s| s.to_string_lossy().into_owned());
    let folder = image.parent().unwrap_or(Path::new("."));
    let material = session.allowed(&free_path(folder, &stem, Some(bayleaf_render::material::CATALOG.extension))?, Access::Write)?;
    std::fs::write(&material, image_material(&named)?)
        .map_err(|e| CommandError::Said(crate::msg!("cannot write {material}: {e}", material = material.display(), e = e)))?;
    let material_named = relative(session, &material);
    mesh["material"] = json!(material_named);
    if let Err(problem) = session.scene.set_component(p.id, "mesh", mesh) {
        let _ = std::fs::remove_file(&material);
        return Err(problem.into());
    }
    Ok(json!({ "material": material_named }))
}

/// A material graph showing `image` (as scenes name it) as the surface's colour.
fn image_material(image: &str) -> Result<String, CommandError> {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_render::material::CATALOG;
    let broken = |e: bayleaf_graph::GraphError| CommandError::Said(crate::msg!("cannot make the material: {e}", e = e));
    let mut graph = Graph::new(catalog);
    let output = graph.nodes.iter().find(|n| n.kind == "output").map(|n| n.id).ok_or_else(|| CommandError::Said(crate::msg!("the material has no output")))?;
    let texture = graph.add_node(catalog, "texture", [80.0, 40.0]).map_err(broken)?;
    graph.set_value(catalog, texture, "image", json!(image)).map_err(broken)?;
    graph.connect(catalog, Link { from: PinRef::new(texture, "color"), to: PinRef::new(output, "baseColor") }).map_err(broken)?;
    Ok(graph.to_json())
}

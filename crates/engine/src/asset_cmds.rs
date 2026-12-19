//! `asset.create`: new folders, scenes, material graphs, visual scripts and Rust scripts in the
//! project, for the Project panel's create menu and for agents. Never writes over a file.
//! `asset.delete`: a file or folder to the Recycle Bin (or gone for good, when asked).

use std::path::{Path, PathBuf};

use bayleaf_scene::Scene;
use bayleaf_scene::components::{Camera, DirectionalLight, Transform};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "asset.create",
            label: "Create Asset",
            menu: "",
            shortcut: "",
            params: "{kind: \"folder\" | \"scene\" | \"material\" | \"visualScript\" | \"script\" | \"inputMap\" | \"lighting\" | \"postProcessing\" | \"interface\" | \"interfaceStyle\" | \"dataShape\" | \"dataFile\" | \"enum\" | \"gameText\" | \"animationStates\" | \"behaviourTree\" | \"cameraPicture\" | \"materialVariant\", folder, name, shape?, base?}: makes it in the folder (relative to the project folder or absolute); returns {path}, and for a script {path, module}. A data file names shape (a .bshape, relative to the project folder) when given, as the Create menu entries data.shape.menus lists do. A material variant (a .bmaterial) names base, the material it is made from (relative to the project folder), and sets none of its properties yet (material.variant.set sets them)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_create,
        },
        CommandSpec {
            id: "asset.list",
            label: "List Assets",
            menu: "",
            shortcut: "",
            params: "{path?, recursive?}: what a folder of the project holds (the project folder when left out), as the Project panel lists it: hidden and build folders left out. Returns {entries: [{path, kind}], truncated}, paths relative to the project folder",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_list,
        },
        CommandSpec {
            id: "asset.delete",
            label: "Delete Asset",
            menu: "",
            shortcut: "",
            params: "{path | paths, permanent?}: moves a file or folder of the project (relative to the project folder or absolute) to the Recycle Bin, or with paths several at once (checked first: when one cannot go, none goes; one inside another listed goes with it); permanent: true deletes for good, for where there is no Recycle Bin. Never the project folder itself. A Rust script leaves the project's workspace with it. Returns {path, recycled}, or with paths {paths, recycled}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_delete,
        },
        CommandSpec {
            id: "asset.rename",
            label: "Rename Asset",
            menu: "",
            shortcut: "",
            params: "{path, name}: renames a file or folder of the project (relative to the project folder or absolute); a file keeps its extension when the name leaves it out; a Rust script's folder renames its crate, its built module and its workspace entry too. Never over another file. Every project file naming it (or a file in the folder) is mended to name the new path, the open scene and graphs too; a file naming it outside the write roots refuses the rename before anything changes. Records no undo step. Returns {path, mended, notMended?, notRead?}, as asset.move does",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_rename,
        },
        CommandSpec {
            id: "asset.move",
            label: "Move Assets",
            menu: "",
            shortcut: "",
            params: "{paths, folder}: moves files and folders of the project (each relative to the project folder or absolute) into the folder, keeping their names, in one call. All are checked first: when one cannot move (it is the project folder or the project file, holds the folder, is already in it, or a file of its name is there, or a file naming one is outside the write roots) none moves. A Rust script's folder takes its built module and its workspace entry along; a folder's colour and badge, a file's import settings, and the open scene and graphs follow. Every project file naming a moved file (or a file in a moved folder) is mended to name its new path, the open scene and graphs too. Records no undo step, as asset.rename does not. Returns {paths, mended, notMended?, notRead?}: where each went, in order; the files mended; names a model keeps beside it that could not be mended ({file, named, why}); and how many files outside the read roots were not looked at",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_move,
        },
        CommandSpec {
            id: "asset.duplicate",
            label: "Duplicate Assets",
            menu: "",
            shortcut: "",
            params: "{paths}: copies files and folders of the project (each relative to the project folder or absolute) beside themselves, a folder with everything in it, under the first free name of `name 2`, `name 3`, … (a file keeps its extension; its import settings are copied too). Never the project folder, the project file or a Rust script's folder. All are checked first: when one cannot be copied none is. Returns {paths}: the copies, in order",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: asset_duplicate,
        },
    ]
}

/// Most files and folders one `asset.move`, `asset.duplicate` or `asset.delete` takes.
const MAX_MANY: usize = 10_000;
/// Most files one folder copied by `asset.duplicate` may hold.
const MAX_COPIED: usize = 20_000;

/// The folder files may move and be copied in: the project folder, else the open scene's folder.
fn files_root(session: &Session) -> Result<PathBuf, CommandError> {
    session
        .project_dir()
        .map(Path::to_path_buf)
        .or_else(|| session.scene_path.as_deref().and_then(Path::parent).map(Path::to_path_buf))
        .ok_or_else(|| CommandError::BadParams("open a project or save the scene first: files move and copy only inside its folder".to_owned()))
}

/// The path with links and `..` resolved where it exists, so paths compare as the system sees them.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Checks one of the paths a command moves or copies: it exists inside `root`, is not `root` or a
/// folder holding it, and is not the project file. Returns it as a full path, inside the write roots.
fn checked_source(session: &Session, root: &Path, path: &Path) -> Result<PathBuf, CommandError> {
    let full = session.allowed(&session.script_dir().join(path), Access::Write)?;
    if !full.exists() {
        return Err(CommandError::BadParams(format!("{} does not exist", full.display())));
    }
    let (inside, top) = (canonical(&full), canonical(root));
    if !inside.starts_with(&top) {
        return Err(CommandError::BadParams(format!("{} is outside the project folder", full.display())));
    }
    if top.starts_with(&inside) {
        return Err(CommandError::BadParams("the project folder itself, or a folder holding it, stays where it is".to_owned()));
    }
    let project_file = full.extension().is_some_and(|e| e.eq_ignore_ascii_case(crate::project_cmds::PROJECT_EXTENSION));
    if project_file && inside.parent() == Some(top.as_path()) {
        return Err(CommandError::BadParams("the project file stays in the project folder".to_owned()));
    }
    Ok(full)
}

/// The paths of a list that are not inside another path of it (those go along with it), in order,
/// each once.
fn outermost(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let canon: Vec<PathBuf> = paths.iter().map(|p| canonical(p)).collect();
    let mut kept: Vec<PathBuf> = Vec::new();
    for (i, path) in paths.into_iter().enumerate() {
        let inside_other = canon.iter().enumerate().any(|(j, other)| j != i && canon[i] != *other && canon[i].starts_with(other));
        let repeated = canon[..i].contains(&canon[i]);
        if !inside_other && !repeated {
            kept.push(path);
        }
    }
    kept
}

/// The open scene and graph follow a file or folder moved or renamed from `from` to `to`.
fn follow_moved(session: &mut Session, from: &Path, to: &Path) {
    let follow = |open: &Path| open.strip_prefix(from).ok().map(|rest| if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) });
    if let Some(scene) = session.scene_path.clone().and_then(|s| follow(&s)) {
        session.set_scene_path(Some(scene));
    }
    for doc in session.graph.iter_mut().chain(session.other_graphs.iter_mut()) {
        if let Some(moved) = doc.path.as_deref().and_then(follow) {
            doc.path = Some(moved);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveParams {
    paths: Vec<PathBuf>,
    folder: PathBuf,
}

/// One planned move: the file or folder, where it goes, and a Rust script's built module beside it.
struct Planned {
    from: PathBuf,
    to: PathBuf,
    module: Option<(PathBuf, PathBuf)>,
}

fn asset_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MoveParams = parse(params)?;
    if p.paths.is_empty() || p.paths.len() > MAX_MANY {
        return Err(CommandError::BadParams(format!("name 1 to {MAX_MANY} files or folders to move")));
    }
    let root = files_root(session)?;
    let folder = session.allowed(&session.script_dir().join(&p.folder), Access::Write)?;
    if !folder.is_dir() {
        return Err(CommandError::BadParams(format!("{} is not a folder", folder.display())));
    }
    let into = canonical(&folder);
    if !into.starts_with(canonical(&root)) {
        return Err(CommandError::BadParams(format!("{} is outside the project folder", folder.display())));
    }
    // Every move is checked before any is made.
    let mut sources = Vec::new();
    for path in &p.paths {
        sources.push(checked_source(session, &root, path)?);
    }
    let workspace = session.project_dir().map(|d| d.join(crate::code_scripts::WORKSPACE_MANIFEST)).filter(|m| m.is_file());
    let mut plan: Vec<Planned> = Vec::new();
    for from in outermost(sources) {
        let shown = from.display();
        if into.starts_with(canonical(&from)) {
            return Err(CommandError::BadParams(format!("{shown} cannot go into itself or a folder inside it")));
        }
        if from.parent().map(canonical).as_deref() == Some(into.as_path()) {
            return Err(CommandError::BadParams(format!("{shown} is already in {}", folder.display())));
        }
        let name = from.file_name().ok_or_else(|| CommandError::BadParams(format!("{shown} has no name")))?;
        let to = session.allowed(&folder.join(name), Access::Write)?;
        if to.exists() || plan.iter().any(|m| m.to == to) {
            return Err(CommandError::Said(crate::msg!("{to} already exists; nothing was moved", to = to.display())));
        }
        // A Rust script's built module goes along with its folder.
        let module = from.join("Cargo.toml").is_file().then(|| from.with_extension("wasm")).filter(|m| m.is_file());
        let module = match module {
            Some(module) => {
                let moved = session.allowed(&to.with_extension("wasm"), Access::Write)?;
                if moved.exists() {
                    return Err(CommandError::Said(crate::msg!("{to} already exists; nothing was moved", to = moved.display())));
                }
                Some((module, moved))
            }
            None => None,
        };
        if from.is_file() {
            session.allowed(&bayleaf_render::assets::import::settings_path(&to), Access::Write)?;
        }
        if let Some(manifest) = workspace.as_deref()
            && from.is_dir()
        {
            session.allowed(manifest, Access::Write)?;
        }
        plan.push(Planned { from, to, module });
    }
    // The files naming what moves are found, and checked for writing, before anything moves.
    let pairs: Vec<(PathBuf, PathBuf)> =
        plan.iter().flat_map(|step| std::iter::once((step.from.clone(), step.to.clone())).chain(step.module.clone())).collect();
    let mending = crate::usages::plan(session, &pairs)?;
    let mut moved = Vec::new();
    for step in plan {
        move_one(session, &step, workspace.as_deref()).map_err(|e| {
            let what = crate::msg!(
                "cannot move {from}: {e}; {n} moved before it, and the files naming them were not mended",
                from = step.from.display(),
                e = e,
                n = moved.len()
            );
            CommandError::Said(what)
        })?;
        moved.push(step.to);
    }
    let mut result = json!({ "paths": moved });
    crate::usages::mend(session, &mending).into_result(&mut result);
    Ok(result)
}

/// Moves one checked file or folder, with what goes along with it.
fn move_one(session: &mut Session, step: &Planned, workspace: Option<&Path>) -> Result<(), String> {
    let styled = crate::folder_styles::before_change(session, &step.from);
    let was_file = step.from.is_file();
    std::fs::rename(&step.from, &step.to).map_err(|e| e.to_string())?;
    if let Some((module, moved)) = &step.module {
        std::fs::rename(module, moved).map_err(|e| format!("its module did not follow: {e}"))?;
    }
    if was_file {
        let settings = bayleaf_render::assets::import::settings_path(&step.from);
        if settings.is_file() {
            std::fs::rename(&settings, bayleaf_render::assets::import::settings_path(&step.to))
                .map_err(|e| format!("its import settings did not follow: {e}"))?;
        }
    } else if let Some(manifest) = workspace {
        crate::code_scripts::move_workspace_member(manifest, &step.from, &step.to)?;
    }
    if let Some(from) = styled {
        crate::folder_styles::carry(session, &from, &step.to);
    }
    follow_moved(session, &step.from, &step.to);
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DuplicateParams {
    paths: Vec<PathBuf>,
}

/// The first free name beside `path` for its copy: `Crate 2.bprefab`, `Crate 3.bprefab`, …; a
/// name that already ends in a number counts on from it.
fn copy_name(path: &Path, taken: &[PathBuf]) -> Option<PathBuf> {
    let folder = path.parent()?;
    let is_file = path.is_file();
    let name = path.file_name()?.to_string_lossy().into_owned();
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if is_file && dot > 0 => (name[..dot].to_owned(), name[dot..].to_owned()),
        _ => (name.clone(), String::new()),
    };
    let (base, from) = match stem.rsplit_once(' ') {
        Some((base, n)) if !base.trim().is_empty() && n.parse::<u32>().is_ok_and(|n| n < 100_000) => (base.to_owned(), n.parse::<u32>().unwrap_or(1) + 1),
        _ => (stem, 2),
    };
    (from..from + 10_000).map(|n| folder.join(format!("{base} {n}{extension}"))).find(|p| !p.exists() && !taken.contains(p))
}

/// Copies a folder and everything in it (links are left out); at most `left` files more.
fn copy_folder(from: &Path, to: &Path, left: &mut usize) -> Result<(), String> {
    std::fs::create_dir(to).map_err(|e| format!("cannot make {}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &target, left)?;
        } else if kind.is_file() {
            *left = left.checked_sub(1).ok_or_else(|| format!("{} holds more than {MAX_COPIED} files", from.display()))?;
            std::fs::copy(entry.path(), &target).map_err(|e| format!("cannot copy {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

fn asset_duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: DuplicateParams = parse(params)?;
    if p.paths.is_empty() || p.paths.len() > MAX_MANY {
        return Err(CommandError::BadParams(format!("name 1 to {MAX_MANY} files or folders to copy")));
    }
    let root = files_root(session)?;
    let mut sources = Vec::new();
    for path in &p.paths {
        sources.push(checked_source(session, &root, path)?);
    }
    let mut plan: Vec<(PathBuf, PathBuf)> = Vec::new();
    for from in outermost(sources) {
        if from.join("Cargo.toml").is_file() {
            return Err(CommandError::BadParams(format!("{} is a Rust script: make a new script instead of copying its crate", from.display())));
        }
        let taken: Vec<PathBuf> = plan.iter().map(|(_, to)| to.clone()).collect();
        let to = copy_name(&from, &taken).ok_or_else(|| CommandError::BadParams(format!("no free name for a copy of {}", from.display())))?;
        let to = session.allowed(&to, Access::Write)?;
        if from.is_file() {
            session.allowed(&bayleaf_render::assets::import::settings_path(&to), Access::Write)?;
        }
        plan.push((from, to));
    }
    let mut made = Vec::new();
    let mut left = MAX_COPIED;
    for (from, to) in plan {
        let copied = if from.is_dir() {
            copy_folder(&from, &to, &mut left)
        } else {
            std::fs::copy(&from, &to).map(|_| ()).map_err(|e| e.to_string()).and_then(|()| {
                let settings = bayleaf_render::assets::import::settings_path(&from);
                if settings.is_file() {
                    std::fs::copy(&settings, bayleaf_render::assets::import::settings_path(&to)).map(|_| ()).map_err(|e| e.to_string())
                } else {
                    Ok(())
                }
            })
        };
        copied.map_err(|e| CommandError::Said(crate::msg!("cannot copy {from}: {e}; {n} copied before it", from = from.display(), e = e, n = made.len())))?;
        made.push(to);
    }
    Ok(json!({ "paths": made }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    path: PathBuf,
    name: String,
}

fn asset_rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RenameParams = parse(params)?;
    let path = session.allowed(&session.script_dir().join(&p.path), Access::Write)?;
    if !path.exists() {
        return Err(CommandError::BadParams(format!("{} does not exist", path.display())));
    }
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if let Some(project) = session.project_dir()
        && canonical(project).starts_with(canonical(&path))
    {
        return Err(CommandError::BadParams("the project folder itself, or a folder holding it, is not renamed here".to_owned()));
    }
    // A styled folder's colour and badge go along to its new name.
    let styled = crate::folder_styles::before_change(session, &path);
    let name = p.name.trim();
    let mut mending = None;
    let renamed = if path.join("Cargo.toml").is_file() {
        // A Rust script: its crate, module and workspace entry follow the folder.
        let parent = path.parent().unwrap_or(&path);
        if let Some(new_name) = crate::code_scripts::crate_name(name) {
            let new_dir = session.allowed(&parent.join(&new_name), Access::Write)?;
            // The files naming its module are found, and checked for writing, before it is renamed.
            let module = path.with_extension("wasm");
            let pairs = [(path.clone(), new_dir.clone()), (module, new_dir.with_extension("wasm"))];
            mending = Some(crate::usages::plan(session, &pairs)?);
        }
        let renamed = crate::code_scripts::rename_script(&path, name).map_err(CommandError::BadParams)?;
        if let Some(manifest) = session.project_dir().map(|p| p.join(crate::code_scripts::WORKSPACE_MANIFEST)).filter(|m| m.is_file()) {
            crate::code_scripts::move_workspace_member(&manifest, &path, &renamed).map_err(CommandError::Failed)?;
        }
        renamed
    } else {
        if !valid_file_name(name) {
            return Err(CommandError::BadParams(r#"a name has 1 to 100 characters and none of / \ : * ? " < > |"#.to_owned()));
        }
        let extension = if path.is_file() { path.extension().map(|e| e.to_string_lossy().into_owned()) } else { None };
        let file = match extension {
            Some(e) if !name.to_ascii_lowercase().ends_with(&format!(".{}", e.to_ascii_lowercase())) => format!("{name}.{e}"),
            _ => name.to_owned(),
        };
        let renamed = path.with_file_name(file);
        if renamed == path {
            return Ok(json!({ "path": path }));
        }
        // A name that differs only in case is a rename on any file system; anything else must be new.
        if renamed.exists() && !canonical(&renamed).eq(&canonical(&path)) {
            return Err(CommandError::Said(crate::msg!("{renamed} already exists; pick another name", renamed = renamed.display())));
        }
        let renamed = session.allowed(&renamed, Access::Write)?;
        // The files naming it are found, and checked for writing, before it is renamed.
        mending = Some(crate::usages::plan(session, &[(path.clone(), renamed.clone())])?);
        std::fs::rename(&path, &renamed).map_err(|e| CommandError::Said(crate::msg!("cannot rename {path}: {e}", path = path.display(), e = e)))?;
        // Its import settings go with it.
        let settings = bayleaf_render::assets::import::settings_path(&path);
        if path.is_file() || renamed.is_file() {
            let moved = session.allowed(&bayleaf_render::assets::import::settings_path(&renamed), Access::Write)?;
            if settings.is_file() {
                std::fs::rename(&settings, &moved)
                    .map_err(|e| CommandError::Said(crate::msg!("cannot rename {settings}: {e}", settings = settings.display(), e = e)))?;
            }
        }
        renamed
    };
    if let Some(from) = styled {
        crate::folder_styles::carry(session, &from, &renamed);
    }
    // The open scene and graph follow their files.
    follow_moved(session, &path, &renamed);
    let mut result = json!({ "path": renamed });
    crate::usages::mend(session, &mending.unwrap_or_default()).into_result(&mut result);
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteParams {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    paths: Option<Vec<PathBuf>>,
    #[serde(default)]
    permanent: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListParams {
    #[serde(default)]
    path: String,
    #[serde(default)]
    recursive: bool,
}

/// Most entries one `asset.list` returns.
const MAX_LISTED: usize = 5000;

/// Folders never listed: build output and package caches.
const NOT_LISTED: &[&str] = &["target", "node_modules"];

/// What a file or folder is, as the Project panel names it.
pub(crate) fn asset_kind(path: &Path) -> &'static str {
    if path.is_dir() {
        return if path.join("Cargo.toml").is_file() { "Rust Script" } else { "Folder" };
    }
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("bscene") => "Scene",
        Some("bprefab") => "Prefab",
        Some("bmaterial") => "Material",
        Some("bscript") => "Visual Script",
        Some("banim") => "Animation States",
        Some("bbehaviour") => "Behaviour Tree",
        Some("wasm") => "Script",
        Some("binput") => "Input Map",
        Some("blight") => "Lighting",
        Some("bpost") => "Post-processing",
        Some("bpicture") => "Camera Picture",
        Some("bui") => "Interface",
        Some("bstyle") => "Interface Style",
        Some("bshape") => "Data Shape",
        Some("bdata") => "Data File",
        Some("btext") => "Game Text",
        Some("bproject") => "Project",
        Some(e) if bayleaf_render::assets::MODEL_EXTENSIONS.contains(&e) => "Model",
        Some(e) if bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&e) => "Image",
        Some(e) if bayleaf_render::assets::font::FONT_EXTENSIONS.contains(&e) => "Font",
        _ => "File",
    }
}

fn asset_list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ListParams = parse(params)?;
    let base = session.script_dir();
    let top = session.allowed(&base.join(&p.path), Access::Read)?;
    if !top.is_dir() {
        return Err(CommandError::BadParams(format!("{} is not a folder", top.display())));
    }
    let shown = |path: &Path| path.strip_prefix(&base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let (mut entries, mut truncated) = (Vec::new(), false);
    let mut pending = vec![top];
    while let Some(dir) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        let mut here: Vec<PathBuf> = read
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                !name.starts_with('.') && !(e.file_type().is_ok_and(|t| t.is_dir()) && NOT_LISTED.contains(&name.as_str()))
            })
            .map(|e| e.path())
            .filter(|p| !bayleaf_render::assets::import::is_settings_file(p))
            .collect();
        here.sort();
        for path in here {
            if entries.len() >= MAX_LISTED {
                truncated = true;
                break;
            }
            let kind = asset_kind(&path);
            if p.recursive && kind == "Folder" {
                pending.push(path.clone());
            }
            entries.push(json!({ "path": shown(&path), "kind": kind }));
        }
    }
    Ok(json!({ "entries": entries, "truncated": truncated }))
}

fn asset_delete(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: DeleteParams = parse(params)?;
    let paths = match (p.path, p.paths) {
        (Some(path), None) => {
            let path = checked_delete(session, &path)?;
            delete_one(session, &path, p.permanent)?;
            return Ok(json!({ "path": path, "recycled": !p.permanent }));
        }
        (None, Some(paths)) if !paths.is_empty() && paths.len() <= MAX_MANY => paths,
        (None, Some(_)) => return Err(CommandError::BadParams(format!("name 1 to {MAX_MANY} files or folders to delete"))),
        (Some(_), Some(_)) | (None, None) => return Err(CommandError::BadParams("give path, or paths for several, not both".to_owned())),
    };
    // Every path is checked before any is deleted.
    let mut checked = Vec::new();
    for path in &paths {
        checked.push(checked_delete(session, path)?);
    }
    let mut deleted = Vec::new();
    for path in outermost(checked) {
        delete_one(session, &path, p.permanent).map_err(|e| match e {
            CommandError::Said(said) => CommandError::Said(crate::msg!("{said}; {n} deleted before it", said = said, n = deleted.len())),
            other => other,
        })?;
        deleted.push(path);
    }
    Ok(json!({ "paths": deleted, "recycled": !p.permanent }))
}

/// Checks a path `asset.delete` was given: it exists, inside the write roots, and is not the
/// project folder or a folder holding it; also the workspace manifest a script leaves is writable.
/// Returns it as a full path.
fn checked_delete(session: &Session, path: &Path) -> Result<PathBuf, CommandError> {
    let path = session.allowed(&session.script_dir().join(path), Access::Write)?;
    if !path.exists() {
        return Err(CommandError::BadParams(format!("{} does not exist", path.display())));
    }
    if let Some(project) = session.project_dir()
        && canonical(project).starts_with(canonical(&path))
    {
        return Err(CommandError::BadParams("the project folder itself, or a folder holding it, is never deleted".to_owned()));
    }
    if let Some(manifest) = session.project_dir().map(|p| p.join(crate::code_scripts::WORKSPACE_MANIFEST)).filter(|m| m.is_file()) {
        session.allowed(&manifest, Access::Write)?;
    }
    Ok(path)
}

/// Deletes one checked file or folder, with its import settings, its folder style and its scripts'
/// workspace entries.
fn delete_one(session: &mut Session, path: &Path, permanent: bool) -> Result<(), CommandError> {
    // A deleted folder's colour and badge go with it.
    let styled = crate::folder_styles::before_change(session, path);
    // Scripts in the deleted path leave the workspace first, so the others still build.
    let workspace = session.project_dir().map(|p| p.join(crate::code_scripts::WORKSPACE_MANIFEST)).filter(|m| m.is_file());
    if let Some(manifest) = &workspace {
        session.allowed(manifest, Access::Write)?;
        crate::code_scripts::leave_workspace(manifest, path).map_err(CommandError::Failed)?;
    }
    let removed = if permanent {
        if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }.map_err(|e| e.to_string())
    } else {
        to_bin(path).map_err(|e| format!("{e}; with no Recycle Bin, delete with permanent: true"))
    };
    removed.map_err(|e| CommandError::Said(crate::msg!("cannot delete {path}: {e}", path = path.display(), e = e)))?;
    if let Some(folder) = styled {
        crate::folder_styles::forget(session, &folder);
    }
    // Its import settings go with it.
    let settings = bayleaf_render::assets::import::settings_path(path);
    if settings.is_file() && session.allowed(&settings, Access::Write).is_ok() {
        let _ = if permanent { std::fs::remove_file(&settings).map_err(|e| e.to_string()) } else { to_bin(&settings) };
    }
    Ok(())
}

/// Moves a file or folder to the system's Recycle Bin (or Trash).
#[cfg(not(target_arch = "wasm32"))]
fn to_bin(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

/// A browser has no Recycle Bin.
#[cfg(target_arch = "wasm32")]
fn to_bin(_path: &Path) -> Result<(), String> {
    Err("a browser has no Recycle Bin".to_owned())
}

/// What `asset.create` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    Folder,
    Scene,
    Material,
    VisualScript,
    /// A Rust script crate, built to WebAssembly.
    Script,
    /// An Input Map: input actions in maps (`.binput`), starting with a game's usual controls.
    InputMap,
    /// A lighting asset (`.blight`): the sky, the light around everything, fog and a sun.
    Lighting,
    /// A post-processing asset (`.bpost`): what a camera does to the drawn picture.
    PostProcessing,
    /// A game interface layout (`.bui`): a title and a button to start from.
    Interface,
    /// A style file for game interfaces (`.bstyle`).
    InterfaceStyle,
    /// A data shape (`.bshape`): the fields of data files, starting with one number.
    DataShape,
    /// An enum (`.benum`): two names to rename, for a property's or field's choices.
    Enum,
    /// A data file (`.bdata`), of the shape given, else with none chosen yet; `data.set` or the
    /// Inspector chooses one.
    DataFile,
    /// A text table (`.btext`): the game's own text in its languages, starting with one key.
    GameText,
    /// Animation states (`.banim`): a graph of a model's states and the fades between them.
    AnimationStates,
    /// A behaviour tree (`.bbehaviour`): a graph that decides what a character does.
    BehaviourTree,
    /// A Camera Picture (`.bpicture`): a picture a camera draws into, 512 pixels square to start.
    CameraPicture,
    /// A material variant (`.bmaterial`): another material, its `base`, with values of its own.
    MaterialVariant,
}

impl AssetKind {
    /// The file extension, or `None` for a folder or a script's crate folder.
    pub fn extension(self) -> Option<&'static str> {
        match self {
            AssetKind::Folder | AssetKind::Script => None,
            AssetKind::Scene => Some(bayleaf_scene::doc::EXTENSION),
            AssetKind::Material | AssetKind::MaterialVariant => Some(bayleaf_render::material::CATALOG.extension),
            AssetKind::VisualScript => Some(bayleaf_script::visual::CATALOG.extension),
            AssetKind::InputMap => Some(crate::input_cmds::INPUT_EXTENSION),
            AssetKind::Lighting => Some(bayleaf_scene::lighting::EXTENSION),
            AssetKind::PostProcessing => Some(bayleaf_scene::post::EXTENSION),
            AssetKind::Interface => Some(bayleaf_interface::LAYOUT_EXTENSION),
            AssetKind::InterfaceStyle => Some(bayleaf_interface::STYLE_EXTENSION),
            AssetKind::DataShape => Some(bayleaf_scene::data::SHAPE_EXTENSION),
            AssetKind::DataFile => Some(bayleaf_scene::data::DATA_EXTENSION),
            AssetKind::Enum => Some(bayleaf_scene::enums::EXTENSION),
            AssetKind::GameText => Some(bayleaf_scene::text::TEXT_EXTENSION),
            AssetKind::AnimationStates => Some(bayleaf_animation::states::CATALOG.extension),
            AssetKind::BehaviourTree => Some(bayleaf_behaviour::CATALOG.extension),
            AssetKind::CameraPicture => Some(bayleaf_render::assets::picture::EXTENSION),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    kind: AssetKind,
    folder: PathBuf,
    name: String,
    /// The shape a new data file names.
    #[serde(default)]
    shape: Option<String>,
    /// The material a new material variant is made from.
    #[serde(default)]
    base: Option<String>,
}

/// Whether `name` can name a file on every system: 1 to 100 characters, none of `/ \ : * ? " < > |`
/// or control characters, and not only dots or spaces.
pub fn valid_file_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= 100
        && !name.chars().all(|c| c == '.' || c == ' ')
        && !name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
}

fn asset_create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    if p.kind == AssetKind::Script {
        return crate::code_scripts::script_new(session, &json!({ "folder": p.folder, "name": p.name }));
    }
    if !valid_file_name(&p.name) {
        return Err(CommandError::BadParams(r#"a name has 1 to 100 characters and none of / \ : * ? " < > |"#.to_owned()));
    }
    let data = match (&p.shape, p.kind) {
        (None, _) => bayleaf_scene::data::DataFile::default(),
        (Some(shape), AssetKind::DataFile) => {
            let data = bayleaf_scene::data::DataFile::new(&shape.replace('\\', "/"));
            data.validate().map_err(CommandError::BadParams)?;
            crate::data_cmds::shape_of(session, &data).map_err(|why| CommandError::BadParams(format!("cannot make a data file of it: {why}")))?;
            data
        }
        (Some(_), _) => return Err(CommandError::BadParams("only a data file takes a shape".to_owned())),
    };
    if p.base.is_some() && p.kind != AssetKind::MaterialVariant {
        return Err(CommandError::BadParams("only a material variant takes a base".to_owned()));
    }
    let variant = if p.kind == AssetKind::MaterialVariant { Some(crate::material_props::new_variant(session, p.base.as_deref())?) } else { None };
    let folder = session.allowed(&session.script_dir().join(&p.folder), Access::Write)?;
    if !folder.is_dir() {
        return Err(CommandError::BadParams(format!("{} is not a folder", folder.display())));
    }
    let name = p.name.trim();
    let file = match p.kind.extension() {
        Some(extension) if !name.to_ascii_lowercase().ends_with(&format!(".{extension}")) => format!("{name}.{extension}"),
        _ => name.to_owned(),
    };
    let path = folder.join(file);
    if path.exists() {
        return Err(CommandError::Said(crate::msg!("{path} already exists; pick another name", path = path.display())));
    }
    let failed = |e: std::io::Error| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e));
    match p.kind {
        // Scripts were made above, by `script.new`.
        AssetKind::Folder | AssetKind::Script => std::fs::create_dir(&path).map_err(failed)?,
        AssetKind::Scene => starter_scene()?.save(&path)?,
        AssetKind::Material => std::fs::write(&path, bayleaf_graph::Graph::new(&bayleaf_render::material::CATALOG).to_json()).map_err(failed)?,
        AssetKind::VisualScript => std::fs::write(&path, bayleaf_graph::Graph::new(&bayleaf_script::visual::CATALOG).to_json()).map_err(failed)?,
        AssetKind::InputMap => std::fs::write(&path, crate::input_cmds::InputAsset::starter().to_text()).map_err(failed)?,
        AssetKind::Lighting => std::fs::write(&path, bayleaf_scene::lighting::Lighting::default().to_text()).map_err(failed)?,
        AssetKind::PostProcessing => std::fs::write(&path, bayleaf_scene::post::PostProcessing::default().to_text()).map_err(failed)?,
        AssetKind::Interface => std::fs::write(&path, bayleaf_interface::Layout::starter().to_text()).map_err(failed)?,
        AssetKind::InterfaceStyle => std::fs::write(&path, starter_style().to_text()).map_err(failed)?,
        AssetKind::DataShape => std::fs::write(&path, bayleaf_scene::data::DataShape::starter().to_text()).map_err(failed)?,
        AssetKind::DataFile => std::fs::write(&path, data.to_text()).map_err(failed)?,
        AssetKind::Enum => std::fs::write(&path, bayleaf_scene::enums::EnumList::starter().to_text()).map_err(failed)?,
        AssetKind::GameText => std::fs::write(&path, starter_text(session).to_text()).map_err(failed)?,
        AssetKind::AnimationStates => std::fs::write(&path, bayleaf_graph::Graph::new(&bayleaf_animation::states::CATALOG).to_json()).map_err(failed)?,
        AssetKind::BehaviourTree => std::fs::write(&path, bayleaf_graph::Graph::new(&bayleaf_behaviour::CATALOG).to_json()).map_err(failed)?,
        AssetKind::CameraPicture => std::fs::write(&path, bayleaf_render::assets::picture::PictureFile::default().to_text()).map_err(failed)?,
        AssetKind::MaterialVariant => std::fs::write(&path, variant.unwrap_or_default()).map_err(failed)?,
    }
    Ok(json!({ "path": path }))
}

/// A new text table: one key with its text in the project's default language, to change from.
fn starter_text(session: &Session) -> bayleaf_scene::text::TextTable {
    let mut table = bayleaf_scene::text::TextTable::default();
    let language = crate::project_cmds::settings_of(session).text.default_language;
    table.set("menu.start", &language, "Start");
    table
}

/// A new style file: one rule for buttons, to change from.
fn starter_style() -> bayleaf_interface::StyleSheet {
    let mut style = bayleaf_interface::StyleSheet::new();
    style.rules.push(bayleaf_interface::Rule {
        kind: Some(bayleaf_interface::Kind::Button),
        class: None,
        name: None,
        set: [("background", "#2d3440e6"), ("radius", "6px"), ("padding", "8px 16px")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
    });
    style
}

/// A new scene: a camera looking at the centre and a sun, so it shows something when played.
fn starter_scene() -> Result<Scene, CommandError> {
    let mut scene = Scene::new();
    let camera = scene.create_object(None, "Camera")?;
    scene.set(camera, Transform { position: [0.0, 2.0, 6.0], rotation: [-15.0, 0.0, 0.0], ..Transform::default() })?;
    scene.set(camera, Camera::default())?;
    let sun = scene.create_object(None, "Sun")?;
    scene.set(sun, Transform { rotation: [-50.0, 30.0, 0.0], ..Transform::default() })?;
    scene.set(sun, DirectionalLight::default())?;
    Ok(scene)
}

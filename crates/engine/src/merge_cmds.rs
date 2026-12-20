//! Merging scene and prefab files by object, and mending the conflicts a merge leaves
//! (`docs/version-control.md`).
//!
//! `merge.files` merges three versions of a file (`bayleaf_scene::merge`): what a version control
//! tool calls as its merge driver, through `bayleaf-cli merge`. A file it cannot decide everywhere
//! keeps our side of each conflict and lists them all, and does not open as a scene until they are
//! mended: `merge.conflicts` lists them (also for a file with a line merge's conflict markers) and
//! `merge.resolve` chooses a side for some or all. `merge.setup` sets a project up so the tool uses
//! the merge driver for its scenes and prefabs.

use std::path::{Path, PathBuf};

use bayleaf_scene::merge::{Conflict, Merged, Side};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// The name the version control tool knows the merge driver by, in `.gitattributes` and its
/// settings.
pub const DRIVER: &str = "bayleaf";
/// The files the merge driver merges.
pub const MERGED_FILES: [&str; 2] = ["*.bscene", "*.bprefab"];
/// Largest file merged or mended, in bytes.
const MAX_FILE: u64 = 256 * 1024 * 1024;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "merge.files",
            label: "Merge Scene Files",
            menu: "",
            shortcut: "",
            params: "{ours, theirs, base?, output?}: merges two versions of a scene or prefab file (ours, the one merged into, and theirs) against the version both started from (base; left out when there is none, and then every difference is a conflict), by object, component and field: a value changed on one side takes that side's, and one changed differently on both is a conflict. Writes the result to output (ours when left out): a file with conflicts holds our side of each and lists them, and is mended with merge.conflicts and merge.resolve before it opens. A prefab variant is not merged by object. Returns {output, conflicts} (how many)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: merge_files,
        },
        CommandSpec {
            id: "merge.conflicts",
            label: "Merge Conflicts",
            menu: "",
            shortcut: "",
            params: "{path}: the conflicts a merge left in a scene or prefab file: those merge.files listed in it, or, for a file with a line merge's conflict markers, those of merging its sides by object (with the base when the markers carry it). Returns {path, markers, conflicts: [{index, kind (object, parent, component, field or settings), object?, name?, place, path, baseUnknown, base?, ours?, theirs?}]}: a side's value is left out where that side has none; for kind object (kept on one side, deleted on the other) a side's value is the list of objects it keeps",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: conflicts_command,
        },
        CommandSpec {
            id: "merge.resolve",
            label: "Resolve Merge Conflicts",
            // The editor asks for the file and shows its conflicts to choose from.
            menu: "File/Mend Merge Conflicts…",
            shortcut: "",
            params: "{path, pick, conflicts?}: chooses a side, pick ours or theirs, for the conflicts at the indexes in conflicts (as merge.conflicts numbers them; every one when left out) and writes the file; with none left it is a plain scene or prefab file again. A choice that would leave the file unreadable (an object inside one deleted, an object inside its own child) is refused and nothing is written. Returns {path, resolved, remaining}",
            prompt: Prompt::Dialog,
            mutates: Mutates::No,
            enabled: always,
            run: resolve_command,
        },
        CommandSpec {
            id: "merge.setup",
            label: "Set Up Scene Merging",
            menu: "File/Set Up Scene Merging",
            shortcut: "",
            params: "{cli?}: sets the open project up so the version control tool merges its scenes and prefabs by object: adds the merge driver to the project's .gitattributes, and names the command that runs it (cli, the bayleaf-cli program: the one beside this program when left out) in the repository's settings with git config. Returns {attributes, added, driver, configured, note?}: configured is false, with the reason and the lines to run in note, when the settings could not be written",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: setup_command,
        },
    ]
}

fn in_project(session: &Session) -> Result<(), crate::Message> {
    if session.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first")) }
}

/// The text of `path`, which the session may read.
fn read(session: &Session, path: &Path) -> Result<(PathBuf, String), CommandError> {
    let path = session.allowed_in_project(path, Access::Read)?;
    let size = std::fs::metadata(&path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?.len();
    if size > MAX_FILE {
        return Err(CommandError::Said(crate::msg!("{path} is too large to merge", path = path.display())));
    }
    let text =
        bayleaf_core::files::read_to_string(&path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    Ok((path, text))
}

fn write(path: &Path, text: &str) -> Result<(), CommandError> {
    std::fs::write(path, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
}

/// A merge's own refusal, in plain English (as the scene crate words it).
fn said(error: String) -> CommandError {
    CommandError::Failed(error)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeParams {
    ours: PathBuf,
    theirs: PathBuf,
    #[serde(default)]
    base: Option<PathBuf>,
    #[serde(default)]
    output: Option<PathBuf>,
}

fn merge_files(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MergeParams = parse(params)?;
    let output = session.allowed_in_project(p.output.as_deref().unwrap_or(&p.ours), Access::Write)?;
    let (_, ours) = read(session, &p.ours)?;
    let (_, theirs) = read(session, &p.theirs)?;
    let base = match &p.base {
        Some(base) => Some(read(session, base)?.1),
        None => None,
    };
    let merged = bayleaf_scene::merge::merge(base.as_deref(), &ours, &theirs).map_err(said)?;
    write(&output, &merged.text())?;
    Ok(json!({ "output": output, "conflicts": merged.conflicts.len() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

/// The file at `path` with its conflicts, and whether it held conflict markers.
fn conflicted(session: &Session, path: &Path, access: Access) -> Result<(PathBuf, Merged, bool), CommandError> {
    if access == Access::Write {
        session.allowed_in_project(path, Access::Write)?;
    }
    let (path, text) = read(session, path)?;
    let markers = bayleaf_scene::merge::has_markers(&text);
    let merged = bayleaf_scene::merge::read_conflicted(&text).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))?;
    Ok((path, merged, markers))
}

fn conflicts_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let (path, merged, markers) = conflicted(session, &p.path, Access::Read)?;
    let rows: Vec<Value> = merged.conflicts.iter().enumerate().map(|(index, conflict)| row(&merged, index, conflict)).collect();
    Ok(json!({ "path": path, "markers": markers, "conflicts": rows }))
}

/// What a conflict is about, as `merge.conflicts` names it.
pub fn kind(conflict: &Conflict) -> &'static str {
    match (conflict.object, conflict.path.as_slice()) {
        (None, _) => "settings",
        (Some(_), []) => "object",
        (Some(_), [first]) if first == "parent" => "parent",
        (Some(_), [_, _]) => "component",
        _ => "field",
    }
}

/// The name of the object a conflict is about: in the file, or in the objects a side keeps.
fn name_of(merged: &Merged, conflict: &Conflict) -> Option<String> {
    let id = conflict.object?;
    merged.name_of(id).or_else(|| {
        [&conflict.ours, &conflict.theirs, &conflict.base]
            .into_iter()
            .flatten()
            .filter_map(Value::as_array)
            .flatten()
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id.to_hex().as_str()))
            .and_then(|o| o.get("components")?.get("name")?.as_str().map(str::to_owned))
    })
}

/// Where a conflict is, in words: `Crate > mesh > color`, `Scene settings > lighting`.
fn place(merged: &Merged, conflict: &Conflict) -> String {
    let head = match conflict.object {
        None => "Scene settings".to_owned(),
        Some(id) => name_of(merged, conflict).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("object {id}")),
    };
    let rest: Vec<&str> = conflict.path.iter().map(String::as_str).filter(|step| *step != "components").collect();
    if rest.is_empty() { head } else { format!("{head} > {}", rest.join(" > ")) }
}

fn row(merged: &Merged, index: usize, conflict: &Conflict) -> Value {
    let mut row = json!({
        "index": index,
        "kind": kind(conflict),
        "place": place(merged, conflict),
        "path": conflict.path,
        "baseUnknown": conflict.base_unknown,
    });
    if let Some(map) = row.as_object_mut() {
        if let Some(id) = conflict.object {
            map.insert("object".to_owned(), json!(id));
        }
        if let Some(name) = name_of(merged, conflict) {
            map.insert("name".to_owned(), json!(name));
        }
        let mut parents = serde_json::Map::new();
        for (key, value) in [("base", &conflict.base), ("ours", &conflict.ours), ("theirs", &conflict.theirs)] {
            if let Some(value) = value {
                map.insert(key.to_owned(), value.clone());
                // Where a side puts the object, by name.
                if kind(conflict) == "parent"
                    && let Some(name) = value.as_str().and_then(|id| bayleaf_core::StableId::parse_hex(id).ok()).and_then(|id| merged.name_of(id))
                {
                    parents.insert(key.to_owned(), json!(name));
                }
            }
        }
        if !parents.is_empty() {
            map.insert("parentNames".to_owned(), Value::Object(parents));
        }
    }
    row
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveParams {
    path: PathBuf,
    pick: Side,
    #[serde(default)]
    conflicts: Option<Vec<usize>>,
}

fn resolve_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ResolveParams = parse(params)?;
    let (path, merged, _) = conflicted(session, &p.path, Access::Write)?;
    let before = merged.conflicts.len();
    if before == 0 {
        return Err(CommandError::Said(crate::msg!("{path} has no conflicts from a merge", path = path.display())));
    }
    let mended = bayleaf_scene::merge::resolve(&merged, p.conflicts.as_deref(), p.pick).map_err(said)?;
    write(&path, &mended.text())?;
    Ok(json!({ "path": path, "resolved": before - mended.conflicts.len(), "remaining": mended.conflicts.len() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupParams {
    #[serde(default)]
    cli: Option<PathBuf>,
}

/// `bayleaf-cli` beside the running program, when it is there.
fn cli_beside() -> Option<PathBuf> {
    let cli = std::env::current_exe().ok()?.parent()?.join(format!("bayleaf-cli{}", std::env::consts::EXE_SUFFIX));
    cli.is_file().then_some(cli)
}

/// The command line the version control tool runs to merge: the base, ours (where the result
/// goes) and theirs.
pub fn driver_line(cli: &Path) -> String {
    format!("\"{}\" merge %O %A %B", cli.to_string_lossy().replace('\\', "/"))
}

fn setup_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetupParams = parse(params)?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let attributes = session.allowed(&project.join(".gitattributes"), Access::Write)?;
    let cli = p.cli.or_else(cli_beside).unwrap_or_else(|| PathBuf::from("bayleaf-cli"));
    let driver = driver_line(&cli);
    // The lines the project's .gitattributes lacks.
    let text = std::fs::read_to_string(&attributes).unwrap_or_default();
    let wanted: Vec<String> = MERGED_FILES.iter().map(|pattern| format!("{pattern} merge={DRIVER}")).collect();
    let added: Vec<String> =
        wanted.iter().filter(|line| !text.lines().any(|l| l.split_whitespace().collect::<Vec<_>>().join(" ") == **line)).cloned().collect();
    if !added.is_empty() {
        let mut text = text.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.contains("merge by object") {
            text.push_str("# Bayleaf scenes and prefabs merge by object (bayleaf-cli merge).\n");
        }
        for line in &added {
            text.push_str(line);
            text.push('\n');
        }
        write(&attributes, &text)?;
    }
    let (configured, note) = match configure(session, &project, &driver) {
        Ok(()) => (true, None),
        Err(why) => {
            let lines = format!("git config merge.{DRIVER}.name \"Bayleaf scene merge\"\ngit config merge.{DRIVER}.driver '{driver}'");
            (false, Some(format!("{why}. Run these in the repository:\n{lines}")))
        }
    };
    let mut result = json!({ "attributes": attributes, "added": added, "driver": driver, "configured": configured });
    if let (Some(note), Some(map)) = (note, result.as_object_mut()) {
        map.insert("note".to_owned(), json!(note));
    }
    Ok(result)
}

/// Names the merge driver in the settings of the repository `project` is in, with git config.
fn configure(session: &Session, project: &Path, driver: &str) -> Result<(), String> {
    let git = |args: &[&str]| -> Result<String, String> {
        let output = std::process::Command::new("git").arg("-C").arg(project).args(args).output().map_err(|e| format!("git could not run: {e}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        } else {
            Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()))
        }
    };
    let git_dir = git(&["rev-parse", "--absolute-git-dir"]).map_err(|_| "the project is not in a git repository".to_owned())?;
    session.allowed(&Path::new(&git_dir).join("config"), Access::Write).map_err(|e| e.to_string())?;
    git(&["config", &format!("merge.{DRIVER}.name"), "Bayleaf scene merge"])?;
    git(&["config", &format!("merge.{DRIVER}.driver"), driver])?;
    Ok(())
}

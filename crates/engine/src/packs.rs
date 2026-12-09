//! Content packs: the project names its packs and tags files with the packs they belong to (in the
//! project file, `packs`, not in each file), a file in as many packs as need it. A pack holds its
//! tagged files and every file they use (`crate::uses`), unless a pack it builds on already holds
//! it. The base pack, always there, holds the project file, what the game's start scene uses and
//! every file no pack holds. `pack.*` commands name, tag and check them; `pack.check` (and the
//! export check) finds the files a scene uses that none of its packs nor the base holds, and packs
//! no scene uses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::project_cmds::{PROJECT_VERSION, ProjectFile, project_file_in};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// The base pack's name, which no named pack may take.
pub const BASE: &str = "Base";
/// Most packs a project names.
pub const MAX_PACKS: usize = 256;
/// Longest pack name, in characters.
pub const MAX_NAME: usize = 64;
/// Most files one `pack.tag` changes.
const MAX_TAGGED_AT_ONCE: usize = 100_000;

/// The project's packs and the files tagged with them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Packs {
    /// The packs, in the order the project lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<PackDef>,
    /// Files, relative to the project folder with `/`, and the packs each is tagged with.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, Vec<String>>,
}

/// One named pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackDef {
    pub name: String,
    /// The packs it builds on: what they hold it does not hold again, and they are loaded with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds_on: Vec<String>,
}

/// Whether `name` may name a pack: letters, digits, spaces, `-` and `_`, not empty, not padded,
/// not the base pack's name.
pub fn name_problem(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        Some("a pack needs a name".to_owned())
    } else if name.chars().count() > MAX_NAME {
        Some(format!("a pack's name is at most {MAX_NAME} characters"))
    } else if name.trim() != name {
        Some("a pack's name does not start or end with a space".to_owned())
    } else if !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')) {
        Some(format!("{name:?} is not a pack name: use letters, digits, spaces, - and _"))
    } else if name.eq_ignore_ascii_case(BASE) {
        Some(format!("{BASE} is the base pack's name; pick another"))
    } else {
        None
    }
}

impl Packs {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.files.is_empty()
    }

    /// The pack named `name`, by any case.
    pub fn find(&self, name: &str) -> Option<&PackDef> {
        self.list.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// The packs `file` is tagged with.
    pub fn tags_of(&self, file: &str) -> &[String] {
        self.files.get(file).map_or(&[], Vec::as_slice)
    }

    /// The files tagged with `pack`.
    pub fn tagged(&self, pack: &str) -> Vec<String> {
        self.files.iter().filter(|(_, packs)| packs.iter().any(|p| p == pack)).map(|(file, _)| file.clone()).collect()
    }

    /// Every pack `name` builds on, through those it builds on in turn, not itself.
    pub fn under(&self, name: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut pending = vec![name.to_owned()];
        while let Some(next) = pending.pop() {
            for below in self.find(&next).map(|p| p.builds_on.clone()).unwrap_or_default() {
                if below != name && found.insert(below.clone()) {
                    pending.push(below);
                }
            }
        }
        found
    }

    /// The packs in an order where each comes after the packs it builds on; refuses a loop.
    pub fn order(&self) -> Result<Vec<&PackDef>, String> {
        let mut done: Vec<&PackDef> = Vec::with_capacity(self.list.len());
        while done.len() < self.list.len() {
            let ready =
                self.list.iter().find(|p| !done.iter().any(|d| d.name == p.name) && p.builds_on.iter().all(|b| done.iter().any(|d| d.name == *b))).ok_or_else(
                    || {
                        let left: Vec<&str> = self.list.iter().filter(|p| !done.iter().any(|d| d.name == p.name)).map(|p| p.name.as_str()).collect();
                        format!("packs cannot build on each other in a loop: {}", left.join(", "))
                    },
                )?;
            done.push(ready);
        }
        Ok(done)
    }

    /// Whether the packs are as a project file may hold them: good, different names, building on
    /// packs it names, without a loop, and tags that name its packs.
    pub fn check(&self) -> Result<(), String> {
        if self.list.len() > MAX_PACKS {
            return Err(format!("a project names at most {MAX_PACKS} packs"));
        }
        for (n, pack) in self.list.iter().enumerate() {
            if let Some(problem) = name_problem(&pack.name) {
                return Err(problem);
            }
            if self.list[..n].iter().any(|other| other.name.eq_ignore_ascii_case(&pack.name)) {
                return Err(format!("two packs are named {}", pack.name));
            }
            for below in &pack.builds_on {
                if below == &pack.name || self.list.iter().all(|p| p.name != *below) {
                    return Err(format!("{} builds on {below}, which is not another pack of the project", pack.name));
                }
            }
        }
        self.order()?;
        for (file, packs) in &self.files {
            if crate::uses::plain(file).as_deref() != Some(file.as_str()) {
                return Err(format!("{file:?} is not a path inside the project"));
            }
            if let Some(unknown) = packs.iter().find(|p| self.list.iter().all(|d| d.name != **p)) {
                return Err(format!("{file} is tagged with {unknown}, which the project does not name"));
            }
        }
        Ok(())
    }
}

/// What each pack holds once files bring what they use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The base pack's files, relative to the project folder.
    pub base: BTreeSet<String>,
    /// The named packs, in the project's order.
    pub packs: Vec<PackPlan>,
}

/// What one named pack holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackPlan {
    pub name: String,
    pub builds_on: Vec<String>,
    /// The files tagged with it.
    pub tagged: Vec<String>,
    /// The files it holds: those tagged and what they use, less what the base and the packs it
    /// builds on hold.
    pub holds: BTreeSet<String>,
}

impl Plan {
    /// The packs holding `file`: the base pack's name first when it does.
    pub fn holding(&self, file: &str) -> Vec<&str> {
        let base = self.base.contains(file).then_some(BASE);
        base.into_iter().chain(self.packs.iter().filter(|p| p.holds.contains(file)).map(|p| p.name.as_str())).collect()
    }

    pub fn pack(&self, name: &str) -> Option<&PackPlan> {
        self.packs.iter().find(|p| p.name == name)
    }

    /// The files a scene finds with `packs` loaded (and those they build on, and the base).
    pub fn available(&self, packs: &Packs, loaded: &[String]) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = loaded.iter().cloned().collect();
        for name in loaded {
            names.extend(packs.under(name));
        }
        let mut files = self.base.clone();
        for pack in self.packs.iter().filter(|p| names.contains(&p.name)) {
            files.extend(pack.holds.iter().cloned());
        }
        files
    }
}

/// What the game takes along and starts with, for working out the packs.
pub struct Game {
    /// Every file the game takes along, relative to the project folder.
    pub files: BTreeSet<String>,
    /// The scene the game starts with.
    pub start: String,
    /// The scenes the game takes along.
    pub scenes: Vec<String>,
    /// Every scene of the project, those left out of the game among them.
    pub every_scene: Vec<String>,
}

/// The game of the project in `project`, as the export takes it along.
pub fn game(project: &Path) -> Result<Game, CommandError> {
    let (files, start, entries) = crate::export::taken_along(project)?;
    let scenes = entries.iter().filter(|s| s.included).map(|s| s.path.clone()).collect();
    Ok(Game { files, start, scenes, every_scene: entries.into_iter().map(|s| s.path).collect() })
}

/// What each pack holds. The base: the project file, what it names (not scenes), what the start
/// scene uses (but what the packs it lists hold), and every file of the game no named pack holds,
/// with what those use; a named pack: its tagged files and what they use, less the base and the
/// packs it builds on. A file two packs bring that neither builds on is in both.
pub fn plan(project: &Path, packs: &Packs, game: &Game, start_packs: &[String]) -> Plan {
    let in_game = |file: &String| game.files.contains(file);
    // What each pack's tagged files bring.
    let brought: Vec<(String, BTreeSet<String>)> = packs
        .list
        .iter()
        .map(|pack| {
            let tagged: Vec<String> = packs.tagged(&pack.name).into_iter().filter(in_game).collect();
            let walked = crate::uses::walk(project, &tagged, |_| true);
            (pack.name.clone(), walked.files.into_iter().filter(in_game).collect())
        })
        .collect();
    let in_a_pack: BTreeSet<&String> = brought.iter().flat_map(|(_, files)| files).collect();
    let mut start_held: BTreeSet<&String> = BTreeSet::new();
    for name in start_packs.iter().flat_map(|n| std::iter::once(n.clone()).chain(packs.under(n))) {
        start_held.extend(brought.iter().filter(|(n, _)| *n == name).flat_map(|(_, files)| files));
    }

    let project_file = project_file_in(project).and_then(|f| crate::uses::relative_to(project, &f));
    let mut base: BTreeSet<String> = BTreeSet::new();
    let mut seeds: Vec<String> = project_file.iter().cloned().collect();
    if let Some(file) = &project_file {
        seeds.extend(crate::uses::named_by(project, file).into_iter().filter(|n| !n.ends_with(&format!(".{}", bayleaf_scene::doc::EXTENSION))));
    }
    if !game.start.is_empty() {
        seeds.push(game.start.clone());
    }
    let first = crate::uses::walk(project, &seeds, |f| !start_held.contains(&f.to_owned()));
    base.extend(first.files.into_iter().filter(|f| !start_held.contains(f)));
    let loose: Vec<String> = game.files.iter().filter(|f| !in_a_pack.contains(f) && !base.contains(*f)).cloned().collect();
    let second = crate::uses::walk(project, &loose, |f| !in_a_pack.contains(&f.to_owned()));
    base.extend(second.files.into_iter().filter(|f| !in_a_pack.contains(f)));
    base.retain(|f| in_game(f) || Some(f) == project_file.as_ref());

    let mut plans: Vec<PackPlan> = Vec::with_capacity(packs.list.len());
    let order = packs.order().unwrap_or_else(|_| packs.list.iter().collect());
    for pack in order {
        let mut holds = brought.iter().find(|(n, _)| *n == pack.name).map(|(_, f)| f.clone()).unwrap_or_default();
        holds.retain(|f| !base.contains(f));
        for below in packs.under(&pack.name) {
            if let Some(done) = plans.iter().find(|p| p.name == below) {
                holds.retain(|f| !done.holds.contains(f));
            }
        }
        plans.push(PackPlan { name: pack.name.clone(), builds_on: pack.builds_on.clone(), tagged: packs.tagged(&pack.name), holds });
    }
    plans.sort_by_key(|p| packs.list.iter().position(|d| d.name == p.name));
    Plan { base, packs: plans }
}

/// The open project's folder and its packs.
fn project_packs(session: &Session) -> Result<(PathBuf, Packs), CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let dir = session.allowed(dir, Access::Read)?;
    let file = project_file_in(&dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    Ok((dir, ProjectFile::read(&file)?.packs))
}

/// The open project's packs, or none outside a project.
pub fn packs_of(session: &Session) -> Packs {
    session.project_dir().and_then(project_file_in).and_then(|f| ProjectFile::read(&f).ok()).map(|p| p.packs).unwrap_or_default()
}

/// The open project's packs and what each holds, for showing them; `None` outside a project.
pub fn plan_of(session: &Session) -> Option<(Packs, Result<Plan, String>)> {
    plan_in(session.project_dir()?)
}

/// The packs of the project in `dir` and what each holds, or why that cannot be worked out (a
/// folder that cannot be read): the packs come back either way. `None` without a project file.
pub fn plan_in(dir: &Path) -> Option<(Packs, Result<Plan, String>)> {
    let packs = ProjectFile::read(&project_file_in(dir)?).ok()?.packs;
    if packs.list.is_empty() {
        return Some((packs, Ok(Plan::default())));
    }
    let plan = game(dir).map(|game| plan(dir, &packs, &game, &scene_packs(dir, &game.start))).map_err(|e| e.to_string());
    Some((packs, plan))
}

/// A number that changes when a file of the project in `dir` that may change what the packs hold
/// is added, removed, renamed, resized or saved. It reads no file, only the folders, and leaves
/// out the folders a game leaves behind, so it is cheap to take again and again.
pub fn stamp(dir: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut stamp = 0u64;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            // The type without following links, so a link cannot lead the walk round in a circle.
            let folder = entry.file_type().is_ok_and(|t| t.is_dir());
            if folder {
                if !crate::export::skipped_folder(&path) {
                    pending.push(path.clone());
                }
                continue;
            }
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            path.hash(&mut hasher);
            if let Ok(meta) = entry.metadata() {
                meta.len().hash(&mut hasher);
                meta.modified().ok().hash(&mut hasher);
            }
            // Added up, so the order the folders list their files in does not matter.
            stamp = stamp.wrapping_add(hasher.finish());
        }
    }
    stamp
}

/// What the pack check finds for the open project; nothing outside a project.
pub fn check_of(session: &Session) -> Vec<Finding> {
    session.project_dir().and_then(|dir| check(dir, &packs_of(session)).ok()).unwrap_or_default()
}

/// Changes the open project's packs with `change` and writes them, when they are still good.
fn change_packs(session: &mut Session, change: impl FnOnce(&mut Packs) -> Result<(), CommandError>) -> Result<Packs, CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = ProjectFile::read(&path)?;
    change(&mut project.packs)?;
    project.packs.check().map_err(CommandError::BadParams)?;
    project.version = PROJECT_VERSION;
    project.write(&path)?;
    Ok(project.packs)
}

/// The pack named `name` in `packs`, by its exact name; refuses one the project does not name.
fn named<'a>(packs: &'a Packs, name: &str) -> Result<&'a PackDef, CommandError> {
    packs.list.iter().find(|p| p.name == name).ok_or_else(|| {
        CommandError::BadParams(if name == BASE {
            format!("{BASE} is always there and holds every file no pack names")
        } else {
            format!("the project has no pack named {name:?}")
        })
    })
}

/// Packs change outside play mode, in a project.
fn editable(session: &Session) -> Result<(), crate::Message> {
    crate::not_playing(session)?;
    if session.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first")) }
}

fn in_project(session: &Session) -> Result<(), crate::Message> {
    if session.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first")) }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "pack.list",
            label: "Packs",
            menu: "",
            shortcut: "",
            params: "none; the open project's content packs: {base: {files: [path], bytes}, packs: [{name, buildsOn: [name], tagged: [path], files: [path], bytes}]}: files are what each holds once tagged files bring what they use (relative to the project folder), less what the base and the packs it builds on hold; the base holds the project file, what the start scene uses and every file no pack holds",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: list_command,
        },
        CommandSpec {
            id: "pack.create",
            label: "New Pack",
            menu: "",
            shortcut: "",
            params: "{name, buildsOn?: [name]}: names a new content pack (letters, digits, spaces, - and _; not Base), building on the packs given; written to the project file. Returns {packs}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: editable,
            run: create_command,
        },
        CommandSpec {
            id: "pack.delete",
            label: "Delete Pack",
            menu: "",
            shortcut: "",
            params: "{name}: removes a content pack: its files lose its tag (they stay in the project) and packs that built on it no longer do. Returns {packs}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: editable,
            run: delete_command,
        },
        CommandSpec {
            id: "pack.rename",
            label: "Rename Pack",
            menu: "",
            shortcut: "",
            params: "{name, to}: renames a content pack, with its files' tags and the packs building on it. Returns {packs}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: editable,
            run: rename_command,
        },
        CommandSpec {
            id: "pack.buildsOn",
            label: "Choose What a Pack Builds On",
            menu: "",
            shortcut: "",
            params: "{name, packs: [name]}: the packs a content pack builds on: what they hold it does not hold again, and they load with it. Refuses a loop. Returns {packs}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: editable,
            run: builds_on_command,
        },
        CommandSpec {
            id: "pack.tag",
            label: "Tag Files with a Pack",
            menu: "",
            shortcut: "",
            params: "{files: [path], pack, tagged?: bool}: tags project files (relative to the project folder or absolute) with a content pack, or (tagged: false) takes the tag off; a file may be in several packs, and brings what it uses into them. Returns {files: [path], packs}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: editable,
            run: tag_command,
        },
        CommandSpec {
            id: "pack.of",
            label: "A File's Packs",
            menu: "",
            shortcut: "",
            params: "{path}: a project file's content packs: {path, tagged: [name] (the packs it is tagged with), in: [name] (the packs holding it once files bring what they use; Base for the base pack)}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: of_command,
        },
        CommandSpec {
            id: "pack.check",
            label: "Check Packs",
            menu: "",
            shortcut: "",
            params: "none; checks the open project's content packs against what its scenes use: {findings: [{severity: warning|note, message, scene?, file?, packs?: [name]}], ready}: a file a scene uses that none of the scene's packs nor the base holds (packs: the packs holding it, to add one to the scene or tag the file), and a pack no scene uses. A file a script names only while playing is not seen",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: check_command,
        },
    ]
}

/// The bytes of the files, as they are in the project.
fn bytes_of<'a>(project: &Path, files: impl IntoIterator<Item = &'a String>) -> u64 {
    files.into_iter().filter_map(|f| std::fs::metadata(crate::uses::inside(project, f)).ok()).map(|m| m.len()).sum()
}

fn list_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = parse(params)?;
    let (project, packs) = project_packs(session)?;
    let game = game(&project)?;
    let plan = plan(&project, &packs, &game, &crate::packs::scene_packs(&project, &game.start));
    let listed: Vec<Value> = plan
        .packs
        .iter()
        .map(|p| json!({ "name": p.name, "buildsOn": p.builds_on, "tagged": p.tagged, "files": p.holds, "bytes": bytes_of(&project, &p.holds) }))
        .collect();
    Ok(json!({ "base": { "files": plan.base, "bytes": bytes_of(&project, &plan.base) }, "packs": listed }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CreateParams {
    name: String,
    #[serde(default)]
    builds_on: Vec<String>,
}

fn create_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CreateParams = parse(params)?;
    if let Some(problem) = name_problem(&p.name) {
        return Err(CommandError::BadParams(problem));
    }
    let packs = change_packs(session, |packs| {
        if packs.find(&p.name).is_some() {
            return Err(CommandError::BadParams(format!("the project already has a pack named {}", p.name)));
        }
        if packs.list.len() >= MAX_PACKS {
            return Err(CommandError::BadParams(format!("a project names at most {MAX_PACKS} packs")));
        }
        for below in &p.builds_on {
            named(packs, below)?;
        }
        packs.list.push(PackDef { name: p.name.clone(), builds_on: p.builds_on.clone() });
        Ok(())
    })?;
    Ok(json!({ "packs": packs }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

fn delete_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    let (project, before) = project_packs(session)?;
    named(&before, &p.name)?;
    change_scene_packs(session, &project, &game(&project)?.every_scene, |listed| listed.retain(|n| *n != p.name))?;
    let packs = change_packs(session, |packs| {
        named(packs, &p.name)?;
        packs.list.retain(|d| d.name != p.name);
        for pack in &mut packs.list {
            pack.builds_on.retain(|b| *b != p.name);
        }
        for tags in packs.files.values_mut() {
            tags.retain(|t| *t != p.name);
        }
        packs.files.retain(|_, tags| !tags.is_empty());
        Ok(())
    })?;
    Ok(json!({ "packs": packs }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    name: String,
    to: String,
}

fn rename_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RenameParams = parse(params)?;
    if let Some(problem) = name_problem(&p.to) {
        return Err(CommandError::BadParams(problem));
    }
    let (project, before) = project_packs(session)?;
    named(&before, &p.name)?;
    if before.find(&p.to).is_some_and(|other| other.name != p.name) {
        return Err(CommandError::BadParams(format!("the project already has a pack named {}", p.to)));
    }
    let renamed = |listed: &mut Vec<String>| {
        for name in listed.iter_mut().filter(|n| **n == p.name) {
            name.clone_from(&p.to);
        }
    };
    change_scene_packs(session, &project, &game(&project)?.every_scene, renamed)?;
    let packs = change_packs(session, |packs| {
        named(packs, &p.name)?;
        if packs.find(&p.to).is_some_and(|other| other.name != p.name) {
            return Err(CommandError::BadParams(format!("the project already has a pack named {}", p.to)));
        }
        for pack in &mut packs.list {
            if pack.name == p.name {
                pack.name.clone_from(&p.to);
            }
            for below in &mut pack.builds_on {
                if *below == p.name {
                    below.clone_from(&p.to);
                }
            }
        }
        for tags in packs.files.values_mut() {
            for tag in tags.iter_mut().filter(|t| **t == p.name) {
                tag.clone_from(&p.to);
            }
        }
        Ok(())
    })?;
    Ok(json!({ "packs": packs }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildsOnParams {
    name: String,
    packs: Vec<String>,
}

fn builds_on_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BuildsOnParams = parse(params)?;
    let packs = change_packs(session, |packs| {
        named(packs, &p.name)?;
        let mut below = Vec::new();
        for name in &p.packs {
            named(packs, name)?;
            if !below.contains(name) {
                below.push(name.clone());
            }
        }
        if let Some(pack) = packs.list.iter_mut().find(|d| d.name == p.name) {
            pack.builds_on = below;
        }
        Ok(())
    })?;
    Ok(json!({ "packs": packs }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagParams {
    files: Vec<PathBuf>,
    pack: String,
    #[serde(default = "yes")]
    tagged: bool,
}

fn yes() -> bool {
    true
}

/// A file of the open project, as `pack.*` names it: allowed to read, inside the project, there.
fn project_file(session: &Session, project: &Path, path: &Path) -> Result<String, CommandError> {
    let full = session.allowed(&project.join(path), Access::Read)?;
    let relative =
        crate::uses::relative_to(project, &full).ok_or_else(|| CommandError::BadParams(format!("{} is not a file of the project", full.display())))?;
    if !full.is_file() {
        return Err(CommandError::BadParams(format!("{relative} is not a file of the project")));
    }
    Ok(relative)
}

fn tag_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TagParams = parse(params)?;
    if p.files.is_empty() || p.files.len() > MAX_TAGGED_AT_ONCE {
        return Err(CommandError::BadParams(format!("give between 1 and {MAX_TAGGED_AT_ONCE} files")));
    }
    let (project, _) = project_packs(session)?;
    // Every file is checked before any is tagged.
    let files = p.files.iter().map(|f| project_file(session, &project, f)).collect::<Result<Vec<_>, _>>()?;
    let packs = change_packs(session, |packs| {
        named(packs, &p.pack)?;
        for file in &files {
            let tags = packs.files.entry(file.clone()).or_default();
            if p.tagged && !tags.contains(&p.pack) {
                tags.push(p.pack.clone());
            } else if !p.tagged {
                tags.retain(|t| *t != p.pack);
            }
        }
        packs.files.retain(|_, tags| !tags.is_empty());
        // Tags in the order the project lists its packs, so the file does not change with the
        // order they were given in.
        let order: Vec<String> = packs.list.iter().map(|d| d.name.clone()).collect();
        for tags in packs.files.values_mut() {
            tags.sort_by_key(|t| order.iter().position(|o| o == t));
        }
        Ok(())
    })?;
    Ok(json!({ "files": files, "packs": packs }))
}

fn of_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    let (project, packs) = project_packs(session)?;
    let file = project_file(session, &project, &p.path)?;
    let game = game(&project)?;
    let plan = plan(&project, &packs, &game, &scene_packs(&project, &game.start));
    Ok(json!({ "path": file, "tagged": packs.tags_of(&file), "in": plan.holding(&file) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    path: PathBuf,
}

/// How serious a finding of the pack check is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// The game may not find a file it needs.
    Warning,
    /// Worth knowing.
    Note,
}

/// One thing the pack check found.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
    /// The scene it is about, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// The file it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The packs holding the file, or the pack it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packs: Vec<String>,
}

/// The packs a scene file of the project lists in its settings (`settings.packs`); none for a
/// scene that cannot be read.
pub fn scene_packs(project: &Path, scene: &str) -> Vec<String> {
    if scene.is_empty() {
        return Vec::new();
    }
    let read = bayleaf_core::files::read(crate::uses::inside(project, scene)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    read.map(|v| v["settings"]["packs"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// Changes the pack names the project's scenes list with `change` (to rename or drop one): on
/// disk for every scene but the open one, whose settings change in the editor and are saved with it.
fn change_scene_packs(session: &mut Session, project: &Path, every_scene: &[String], change: impl Fn(&mut Vec<String>)) -> Result<(), CommandError> {
    let open = session.scene_path().and_then(|p| crate::uses::relative_to(project, p));
    for scene in every_scene {
        // The open scene as the editor has it, which may differ from its file.
        let in_editor = open.as_deref() == Some(scene.as_str()) && session.prefab_edits.is_empty();
        let listed = if in_editor { session.scene.settings().packs.clone() } else { scene_packs(project, scene) };
        let mut changed = listed.clone();
        change(&mut changed);
        if changed == listed {
            continue;
        }
        if in_editor {
            let mut settings = session.scene.settings().clone();
            settings.packs = changed;
            session.scene.set_settings(settings)?;
            session.dirty = true;
            continue;
        }
        let path = session.allowed(&crate::uses::inside(project, scene), Access::Write)?;
        let text = std::fs::read_to_string(&path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
        let mut value: Value =
            serde_json::from_str(&text).map_err(|e| CommandError::Said(crate::msg!("{path} is not a scene: {e}", path = path.display(), e = e)))?;
        if changed.is_empty() {
            if let Some(settings) = value["settings"].as_object_mut() {
                settings.remove("packs");
            }
        } else {
            value["settings"]["packs"] = json!(changed);
        }
        let written = serde_json::to_string_pretty(&value).map_err(|e| CommandError::Failed(e.to_string()))?;
        std::fs::write(&path, written).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    }
    Ok(())
}

/// The packs a scene loads with: those it lists and those holding the scene file itself.
fn loaded_with(project: &Path, plan: &Plan, scene: &str) -> Vec<String> {
    let mut loaded = scene_packs(project, scene);
    loaded.extend(plan.packs.iter().filter(|p| p.holds.contains(scene)).map(|p| p.name.clone()));
    loaded.sort();
    loaded.dedup();
    loaded
}

/// What the pack check finds for the project in `project`: files a scene uses that none of its
/// packs nor the base holds, and packs no scene uses. Nothing when the project names no pack.
pub fn check(project: &Path, packs: &Packs) -> Result<Vec<Finding>, CommandError> {
    let game = game(project)?;
    if packs.list.is_empty() && game.scenes.iter().all(|s| scene_packs(project, s).is_empty()) {
        return Ok(Vec::new());
    }
    let plan = plan(project, packs, &game, &scene_packs(project, &game.start));
    let mut findings = Vec::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for scene in &game.scenes {
        for unknown in scene_packs(project, scene).iter().filter(|p| packs.list.iter().all(|d| d.name != **p)) {
            findings.push(Finding {
                severity: Severity::Warning,
                message: format!("{scene} needs the pack {unknown}, which the project does not name."),
                scene: Some(scene.clone()),
                file: None,
                packs: vec![unknown.clone()],
            });
        }
        let loaded = loaded_with(project, &plan, scene);
        for name in &loaded {
            used.insert(name.clone());
            used.extend(packs.under(name));
        }
        let available = plan.available(packs, &loaded);
        let walked = crate::uses::walk(project, std::slice::from_ref(scene), |_| true);
        for file in walked.files.iter().filter(|f| !available.contains(*f) && game.files.contains(*f)) {
            let holders: Vec<String> = plan.holding(file).into_iter().map(str::to_owned).collect();
            let message = if holders.is_empty() {
                format!("{scene} uses {file}, which no pack holds.")
            } else {
                format!("{scene} uses {file}, which only {} holds: add that pack to the scene, or tag the file with one of its packs.", holders.join(", "))
            };
            findings.push(Finding { severity: Severity::Warning, message, scene: Some(scene.clone()), file: Some(file.clone()), packs: holders });
        }
    }
    for pack in plan.packs.iter().filter(|p| !used.contains(&p.name)) {
        findings.push(Finding {
            severity: Severity::Note,
            message: format!("No scene uses the pack {}; a script may still load it by hand.", pack.name),
            scene: None,
            file: None,
            packs: vec![pack.name.clone()],
        });
    }
    Ok(findings)
}

fn check_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = parse(params)?;
    let (project, packs) = project_packs(session)?;
    let findings = check(&project, &packs)?;
    let ready = findings.iter().all(|f| f.severity != Severity::Warning);
    Ok(json!({ "findings": findings, "ready": ready }))
}

#[cfg(test)]
mod tests {
    use super::{BASE, PackDef, Packs, name_problem};

    fn packs(list: &[(&str, &[&str])]) -> Packs {
        Packs {
            list: list.iter().map(|(name, below)| PackDef { name: (*name).to_owned(), builds_on: below.iter().map(|b| (*b).to_owned()).collect() }).collect(),
            files: Default::default(),
        }
    }

    #[test]
    fn pack_names_and_what_they_build_on_are_checked() {
        assert!(name_problem("Level 2_extra-B").is_none());
        for bad in ["", " padded", "a/b", "dot.pack", BASE, "base", &"x".repeat(super::MAX_NAME + 1)] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        assert!(packs(&[("A", &[]), ("B", &["A"])]).check().is_ok());
        assert!(packs(&[("A", &["B"]), ("B", &["A"])]).check().is_err_and(|e| e.contains("loop")));
        assert!(packs(&[("A", &["Gone"])]).check().is_err());
        assert!(packs(&[("A", &[]), ("a", &[])]).check().is_err(), "names differ by more than case");
        let mut tagged = packs(&[("A", &[])]);
        tagged.files.insert("../outside.png".to_owned(), vec!["A".to_owned()]);
        assert!(tagged.check().is_err());
    }

    #[test]
    fn a_pack_builds_on_the_packs_below_those_it_names() {
        let p = packs(&[("Shared", &[]), ("Level", &["Shared"]), ("Boss", &["Level"])]);
        assert_eq!(p.under("Boss").into_iter().collect::<Vec<_>>(), ["Level", "Shared"]);
        let backwards = packs(&[("Boss", &["Level"]), ("Level", &["Shared"]), ("Shared", &[])]);
        let order: Vec<&str> = backwards.order().unwrap().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(order, ["Shared", "Level", "Boss"]);
    }

    /// A new project with a second scene that uses a character: a prefab, its material and the
    /// material's image.
    fn project_with_a_character(name: &str) -> (crate::CommandRegistry, crate::Session, std::path::PathBuf) {
        let registry = crate::CommandRegistry::with_builtins();
        let mut session = crate::Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        registry.execute(&mut session, "project.new", &serde_json::json!({"path": dir})).unwrap();
        std::fs::create_dir_all(dir.join("chars")).unwrap();
        std::fs::create_dir_all(dir.join("levels")).unwrap();
        let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
        write("levels/two.bscene", r#"{"objects": [{"components": {"prefabInstance": {"path": "chars/b.bprefab"}}}]}"#);
        write("chars/b.bprefab", r#"{"objects": [{"components": {"mesh": {"material": "chars/b.bmaterial"}}}]}"#);
        write("chars/b.bmaterial", r#"{"nodes": [{"values": {"image": "chars/b.png"}}]}"#);
        write("chars/b.png", "");
        (registry, session, dir)
    }

    fn strings(value: &serde_json::Value) -> Vec<String> {
        value.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
    }

    #[test]
    fn a_tagged_file_brings_what_it_uses_into_its_pack_unless_a_pack_below_holds_it() {
        use serde_json::json;
        let (registry, mut session, dir) = project_with_a_character("bring");
        let run = |session: &mut crate::Session, id: &str, params: serde_json::Value| registry.execute(session, id, &params);
        run(&mut session, "pack.create", json!({"name": "Characters"})).unwrap();
        run(&mut session, "pack.tag", json!({"files": ["chars/b.bprefab"], "pack": "Characters"})).unwrap();
        let listed = run(&mut session, "pack.list", json!({})).unwrap();
        let characters = strings(&listed["packs"][0]["files"]);
        assert_eq!(characters, ["chars/b.bmaterial", "chars/b.bprefab", "chars/b.png"], "{listed}");
        let base = strings(&listed["base"]["files"]);
        assert!(base.iter().any(|f| f == "levels/two.bscene") && base.iter().any(|f| f == "scenes/main.bscene"), "untagged files are in the base: {base:?}");
        assert!(!base.iter().any(|f| f.starts_with("chars/")), "what the pack holds stays out of the base: {base:?}");
        assert!(base.iter().any(|f| f.ends_with(".bproject")), "the project file is in the base");

        // The scene using the character finds it only in its pack, which it does not load yet.
        let checked = run(&mut session, "pack.check", json!({})).unwrap();
        let about: Vec<&serde_json::Value> = checked["findings"].as_array().unwrap().iter().filter(|f| f["scene"] == "levels/two.bscene").collect();
        assert!(about.iter().any(|f| f["file"] == "chars/b.bprefab" && strings(&f["packs"]) == ["Characters"]), "{checked}");
        assert!(
            checked["findings"].as_array().unwrap().iter().any(|f| f["severity"] == "note" && strings(&f["packs"]) == ["Characters"]),
            "no scene uses it: {checked}"
        );
        let export = run(&mut session, "project.export.check", json!({})).unwrap();
        assert!(export["findings"].as_array().unwrap().iter().any(|f| f["message"].as_str().is_some_and(|m| m.contains("chars/b.bprefab"))), "{export}");

        // A pack it builds on keeps the shared image; without it, both packs hold it.
        run(&mut session, "pack.create", json!({"name": "Shared"})).unwrap();
        run(&mut session, "pack.tag", json!({"files": ["chars/b.png"], "pack": "Shared"})).unwrap();
        let of = run(&mut session, "pack.of", json!({"path": "chars/b.png"})).unwrap();
        assert_eq!(strings(&of["in"]), ["Characters", "Shared"], "{of}");
        run(&mut session, "pack.buildsOn", json!({"name": "Characters", "packs": ["Shared"]})).unwrap();
        let of = run(&mut session, "pack.of", json!({"path": "chars/b.png"})).unwrap();
        assert_eq!((strings(&of["tagged"]), strings(&of["in"])), (vec!["Shared".to_owned()], vec!["Shared".to_owned()]), "{of}");
        assert!(run(&mut session, "pack.buildsOn", json!({"name": "Shared", "packs": ["Characters"]})).is_err(), "a loop is refused");

        // Renaming follows the tags and what builds on it; deleting takes its tags off.
        run(&mut session, "pack.rename", json!({"name": "Shared", "to": "Common"})).unwrap();
        let listed = run(&mut session, "pack.list", json!({})).unwrap();
        assert_eq!(strings(&listed["packs"][0]["buildsOn"]), ["Common"]);
        run(&mut session, "pack.delete", json!({"name": "Common"})).unwrap();
        let of = run(&mut session, "pack.of", json!({"path": "chars/b.png"})).unwrap();
        assert_eq!((strings(&of["tagged"]), strings(&of["in"])), (vec![], vec!["Characters".to_owned()]), "{of}");
        let text = std::fs::read_to_string(crate::project_cmds::project_file_in(&dir).unwrap()).unwrap();
        assert!(text.contains(&format!("\"version\": {}", crate::project_cmds::PROJECT_VERSION)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scene_lists_the_packs_it_needs_and_renaming_or_deleting_a_pack_follows_into_the_scenes() {
        use serde_json::json;
        let (registry, mut session, dir) = project_with_a_character("scenes");
        let run = |session: &mut crate::Session, id: &str, params: serde_json::Value| registry.execute(session, id, &params);
        run(&mut session, "pack.create", json!({"name": "Characters"})).unwrap();
        run(&mut session, "pack.tag", json!({"files": ["chars/b.bprefab"], "pack": "Characters"})).unwrap();
        let level = r#"{"objects": [{"components": {"prefabInstance": {"path": "chars/b.bprefab"}}}], "settings": {"packs": ["Characters"]}}"#;
        std::fs::write(dir.join("levels/two.bscene"), level).unwrap();
        let checked = run(&mut session, "pack.check", json!({})).unwrap();
        assert!(
            !checked["findings"].as_array().unwrap().iter().any(|f| f["scene"] == "levels/two.bscene"),
            "the scene loads the pack holding what it uses: {checked}"
        );

        // The open scene lists packs through its settings; only packs the project names.
        assert!(run(&mut session, "scene.settings.set", json!({"packs": ["Nowhere"]})).is_err());
        run(&mut session, "scene.settings.set", json!({"packs": ["Characters"]})).unwrap();
        assert_eq!(session.scene().settings().packs, ["Characters"]);
        run(&mut session, "scene.save", json!({})).unwrap();

        run(&mut session, "pack.rename", json!({"name": "Characters", "to": "People"})).unwrap();
        assert_eq!(session.scene().settings().packs, ["People"], "the open scene follows in the editor");
        assert!(session.is_dirty(), "and is saved with the new name");
        assert_eq!(super::scene_packs(&dir, "levels/two.bscene"), ["People"], "a scene on disk follows in its file");
        run(&mut session, "pack.delete", json!({"name": "People"})).unwrap();
        assert!(session.scene().settings().packs.is_empty() && super::scene_packs(&dir, "levels/two.bscene").is_empty());

        // A scene that lists a pack the project does not name is found.
        std::fs::write(dir.join("levels/two.bscene"), r#"{"objects": [], "settings": {"packs": ["Gone"]}}"#).unwrap();
        let checked = run(&mut session, "pack.check", json!({})).unwrap();
        assert!(checked["findings"].as_array().unwrap().iter().any(|f| f["scene"] == "levels/two.bscene" && strings(&f["packs"]) == ["Gone"]), "{checked}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_commands_refuse_bad_names_and_files_outside_the_roots() {
        use serde_json::json;
        let (registry, mut session, dir) = project_with_a_character("refuse");
        let run = |session: &mut crate::Session, id: &str, params: serde_json::Value| registry.execute(session, id, &params);
        for bad in ["", "../up", BASE, "a/b"] {
            assert!(run(&mut session, "pack.create", json!({"name": bad})).is_err(), "{bad:?}");
        }
        run(&mut session, "pack.create", json!({"name": "Characters"})).unwrap();
        assert!(run(&mut session, "pack.create", json!({"name": "characters"})).is_err(), "taken, by any case");
        assert!(run(&mut session, "pack.tag", json!({"files": ["chars/b.png"], "pack": "Nowhere"})).is_err());
        assert!(run(&mut session, "pack.tag", json!({"files": ["chars/none.png"], "pack": "Characters"})).is_err(), "not there");
        let outside = std::env::temp_dir().join("bayleaf-outside.png");
        assert!(run(&mut session, "pack.tag", json!({"files": [outside], "pack": "Characters"})).is_err(), "outside the project");

        let inside = dir.join("levels");
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&inside)).unwrap()));
        assert!(run(&mut session, "pack.tag", json!({"files": ["chars/b.png"], "pack": "Characters"})).is_err(), "the project file is outside the write roots");
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap()));
        assert!(run(&mut session, "pack.of", json!({"path": dir.join("chars").join("b.png")})).is_err(), "outside the read roots");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_pack_is_exported_to_its_own_file_and_the_game_loads_it_when_a_scene_needs_it() {
        use serde_json::json;
        let (registry, mut session, dir) = project_with_a_character("export");
        let run = |session: &mut crate::Session, id: &str, params: serde_json::Value| registry.execute(session, id, &params);
        std::fs::write(dir.join("chars/b.png"), b"a picture of a character ".repeat(200)).unwrap();
        run(&mut session, "pack.create", json!({"name": "Characters"})).unwrap();
        run(&mut session, "pack.tag", json!({"files": ["chars/b.bprefab"], "pack": "Characters"})).unwrap();
        let level = r#"{"objects": [{"components": {"prefabInstance": {"path": "chars/b.bprefab"}}}], "settings": {"packs": ["Characters"]}}"#;
        std::fs::write(dir.join("levels/two.bscene"), level).unwrap();
        let out = dir.with_extension("out");
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).unwrap();
        let player = out.join("player-program");
        std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
        let result = run(&mut session, "project.export", json!({"folder": out, "player": player})).unwrap();

        let game = out.join(dir.file_name().unwrap());
        let in_pack = |file: &std::path::Path| -> Vec<String> { crate::pack::table(file).unwrap().unwrap().into_iter().map(|e| e.path).collect() };
        let characters = in_pack(&game.join("packs/Characters.pack"));
        assert!(characters.iter().any(|f| f == "chars/b.png") && characters.iter().any(|f| f == "chars/b.bprefab"), "{characters:?}");
        let base = in_pack(&game.join(crate::pack::PACK_FILE));
        assert!(!base.iter().any(|f| f.starts_with("chars/")) && base.iter().any(|f| f == "levels/two.bscene"), "{base:?}");
        let sizes: Vec<u64> = result["packs"].as_array().unwrap().iter().filter_map(|p| p["bytes"].as_u64()).collect();
        assert!(sizes.len() == 2 && sizes[0] >= sizes[1], "every pack, largest first: {result}");
        let reported = &result["packs"].as_array().unwrap().iter().find(|p| p["name"] == "Characters").unwrap()["files"];
        assert_eq!(reported[0]["path"], "chars/b.png", "its files, largest first: {reported}");

        // The game reads the base; the pack opens only when a scene needs it, and closes after.
        let program = game.join(format!("{}{}", dir.file_name().unwrap().to_string_lossy(), std::env::consts::EXE_SUFFIX));
        let found = crate::export::packaged_game(&program, None).unwrap();
        let game = found.parent().unwrap().to_path_buf();
        let picture = crate::uses::inside(&game, "chars/b.png");
        assert!(crate::pack::offered(&game) && !bayleaf_core::files::is_file(&picture), "the start scene needs no pack");
        assert_eq!(crate::pack::load_for_scene(&game, "levels/two.bscene").unwrap(), ["Characters"]);
        assert!(bayleaf_core::files::is_file(&picture));
        assert_eq!(crate::pack::release_all(&game, &crate::pack::scene_holder("levels/two.bscene")), ["Characters"]);
        assert!(!bayleaf_core::files::is_file(&picture), "unloading takes its files away");
        crate::pack::withdraw();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&out);
    }
}

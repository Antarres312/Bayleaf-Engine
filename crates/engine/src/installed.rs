//! Packs installed beside an exported game, in its `packs` folder: the named packs exported with it,
//! packs installed later (extra content), and new versions of single packs (an update that replaces
//! only the packs that changed). The game looks there as it starts ([`survey`]) and opens only the
//! packs that pass: one damaged or changed after export (its contents do not match its hash), one of
//! another game, one older than the version the game was exported with, one of the same version with
//! other contents, or one that builds on a pack the game does not have is refused, saying why. A
//! later pack's scenes load as any scene does (the pack holding a scene loads with it).
//! `pack.installed` lists what a game found and refused. A game in a browser does not look for packs
//! added later: its files are one pack.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::pack::{Meta, PACK_EXTENSION, PACK_FILE, PACKS_FOLDER};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// A pack the game found and opens when it is loaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub name: String,
    pub file: PathBuf,
    /// 0 for a pack written before packs carried a version.
    pub version: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hash: String,
    pub builds_on: Vec<String>,
    pub scenes: Vec<String>,
    /// Installed after the game: not one it was exported with.
    pub added: bool,
    /// A newer version than the one the game was exported with.
    pub updated: bool,
    /// A pack the export made for files several packs hold.
    pub shared: bool,
    #[serde(skip)]
    pub files: BTreeSet<String>,
}

/// A pack file the game does not open, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Refused {
    pub file: PathBuf,
    pub reason: String,
}

/// What the game found in its packs folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Survey {
    pub folder: PathBuf,
    pub found: Vec<Found>,
    pub refused: Vec<Refused>,
    /// Packs the game was exported with that are not there.
    pub missing: Vec<String>,
}

/// One pack file read, before the checks between packs.
struct Candidate {
    found: Found,
    /// Written before packs said what they are.
    old: bool,
}

/// The pack files in `folder` (`*.pack`), in name order.
fn pack_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(PACK_EXTENSION)))
        .collect();
    files.sort();
    files
}

fn shown(file: &Path) -> String {
    file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Reads one pack file's table of contents and what it says of itself; refuses one that cannot be
/// read, is damaged, or belongs to another game (`game`, when known).
fn candidate(file: &Path, packs: &crate::packs::Packs, game: Option<&str>) -> Result<Candidate, String> {
    let name = shown(file);
    let opened = crate::pack::open_file(file).map_err(|e| e.replace(&file.display().to_string(), &name))?;
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (meta, entries) = match opened {
        Some(opened) => {
            opened.checked().map_err(|e| format!("{name}: {e}"))?;
            (opened.meta, opened.entries.into_iter().map(|e| e.path).collect::<BTreeSet<String>>())
        }
        None => (None, BTreeSet::new()),
    };
    let Some(meta) = meta else {
        // A pack written before packs said what they are is the game's own only when the game's
        // project names it.
        let def = packs.list.iter().find(|p| p.name == stem).ok_or_else(|| {
            format!("{name} has no version nor hash (an older version of Bayleaf wrote it), so the game cannot tell it is one of its packs: export it again")
        })?;
        let scenes = scenes_in(&entries);
        let found = Found {
            name: def.name.clone(),
            file: file.to_path_buf(),
            version: 0,
            hash: String::new(),
            builds_on: def.builds_on.clone(),
            scenes,
            added: false,
            updated: false,
            shared: false,
            files: entries,
        };
        return Ok(Candidate { found, old: true });
    };
    if let Some(game) = game.filter(|g| !g.is_empty() && *g != meta.game) {
        return Err(format!("{name} belongs to the game {:?}, not to {game:?}", meta.game));
    }
    let named =
        !meta.name.is_empty() && !meta.name.eq_ignore_ascii_case(crate::packs::BASE) && meta.name.chars().all(|c| !c.is_control() && !"/\\:".contains(c));
    if !named {
        return Err(format!("{name} does not name a pack the game can load"));
    }
    if meta.version == 0 {
        return Err(format!("{name} has no version"));
    }
    let found = Found {
        name: meta.name,
        file: file.to_path_buf(),
        version: meta.version,
        hash: meta.hash,
        builds_on: meta.builds_on,
        scenes: meta.scenes,
        added: false,
        updated: false,
        shared: meta.shared,
        files: entries,
    };
    Ok(Candidate { found, old: false })
}

/// The scenes among a pack's files.
fn scenes_in(files: &BTreeSet<String>) -> Vec<String> {
    let extension = format!(".{}", bayleaf_scene::doc::EXTENSION);
    files.iter().filter(|f| f.ends_with(&extension)).cloned().collect()
}

/// The packs in `folder` the game opens, and those it refuses with why. `packs` are the game's
/// project's packs (for packs written before packs said what they are); `base` what the base pack
/// says of itself: the game's name and the packs exported with it.
pub fn survey(folder: &Path, packs: &crate::packs::Packs, base: Option<&Meta>) -> Survey {
    let game = base.map(|b| b.game.as_str());
    let listed = base.map(|b| b.packs.as_slice()).unwrap_or_default();
    let mut refused = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    for file in pack_files(folder) {
        match candidate(&file, packs, game) {
            Ok(found) => candidates.push(found),
            Err(reason) => refused.push(Refused { file, reason }),
        }
    }

    // One file per pack: the newest version, else the first by file name.
    candidates.sort_by(|a, b| a.found.name.cmp(&b.found.name).then(b.found.version.cmp(&a.found.version)).then(a.found.file.cmp(&b.found.file)));
    let mut kept: Vec<Candidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if let Some(first) = kept.iter().find(|k| k.found.name == candidate.found.name) {
            let reason = format!(
                "{} is also the pack {} (version {}), which {} holds; the game opens that one",
                shown(&candidate.found.file),
                first.found.name,
                first.found.version,
                shown(&first.found.file)
            );
            refused.push(Refused { file: candidate.found.file, reason });
            continue;
        }
        kept.push(candidate);
    }

    // Against the packs the game was exported with.
    let mut found = Vec::with_capacity(kept.len());
    for Candidate { found: mut pack, old } in kept {
        let file = shown(&pack.file);
        match listed.iter().find(|l| l.name == pack.name) {
            Some(_) if old => {}
            Some(l) if pack.version < l.version => {
                let reason = format!(
                    "{file} is version {} of {}, older than version {} the game was exported with: install the game's own {file} again",
                    pack.version, pack.name, l.version
                );
                refused.push(Refused { file: pack.file, reason });
                continue;
            }
            Some(l) if pack.version == l.version && pack.hash != l.hash => {
                let reason = format!(
                    "{file} does not match the pack {} the game was exported with: the same version {} with other contents. Install the game's own {file} again, or export the changed pack with a higher version",
                    pack.name, l.version
                );
                refused.push(Refused { file: pack.file, reason });
                continue;
            }
            Some(l) => pack.updated = pack.version > l.version,
            None => pack.added = !old,
        }
        found.push(pack);
    }

    // A pack that builds on one the game does not have cannot load; nor then what builds on it.
    loop {
        let names: BTreeSet<String> = found.iter().map(|f| f.name.clone()).collect();
        let Some(at) = found.iter().position(|f| f.builds_on.iter().any(|b| !names.contains(b))) else { break };
        let pack = found.remove(at);
        let below: Vec<&String> = pack.builds_on.iter().filter(|b| !names.contains(*b)).collect();
        let below = below.iter().map(|b| b.as_str()).collect::<Vec<_>>().join(", ");
        let reason = format!("{} builds on {below}, which this game does not have", shown(&pack.file));
        refused.push(Refused { file: pack.file, reason });
    }

    let missing = listed.iter().filter(|l| !found.iter().any(|f| f.name == l.name)).map(|l| l.name.clone()).collect();
    refused.sort_by(|a, b| a.file.cmp(&b.file));
    Survey { folder: folder.to_path_buf(), found, refused, missing }
}

/// What the running game found as it started.
static SURVEY: Mutex<Option<Survey>> = Mutex::new(None);

/// Keeps what the game found, for `pack.installed`.
pub fn keep(survey: Survey) {
    *SURVEY.lock().unwrap_or_else(PoisonError::into_inner) = Some(survey);
}

/// Forgets it, as when the game stops.
pub fn forget() {
    SURVEY.lock().unwrap_or_else(PoisonError::into_inner).take();
}

/// What the running game found as it started; `None` outside an exported game with packs.
pub fn kept() -> Option<Survey> {
    SURVEY.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What `pack.installed` answers of a survey.
fn answer(survey: &Survey, note: Option<&str>) -> Value {
    let mut result = json!({
        "supported": true,
        "folder": survey.folder,
        "packs": survey.found,
        "refused": survey.refused,
        "missing": survey.missing,
    });
    if let Some(note) = note {
        result["note"] = json!(note);
    }
    result
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "pack.installed",
        label: "Installed Packs",
        menu: "",
        shortcut: "",
        params: "{game?: path}: the packs an exported game finds in its packs folder as it starts and opens when loaded, and those it refuses: {supported, folder, packs: [{name, file, version, hash, buildsOn, scenes, added (installed after the game), updated (newer than the version the game was exported with), shared}], refused: [{file, reason}], missing: [name] (packs the game was exported with that are not there), note?}. A pack is refused when it is damaged or changed after export (its contents do not match its hash), belongs to another game, is older than the version the game was exported with, has that version with other contents, or builds on a pack the game does not have. Without game: the running game's own (in a game's player); with game (an exported game's folder or program, inside the read roots): checks that folder's packs as its game would, without running it. A game in a browser does not look for packs added later (supported: false)",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: crate::always,
        run: installed_command,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    game: Option<PathBuf>,
}

/// What a game in a browser answers: it does not look for packs added later.
const NOT_IN_A_BROWSER: &str = "A game in a browser does not look for packs added later: its files are one pack beside its page.";

fn installed_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    if cfg!(target_arch = "wasm32") {
        return Ok(json!({ "supported": false, "note": NOT_IN_A_BROWSER, "packs": [], "refused": [], "missing": [] }));
    }
    let Some(given) = p.game else {
        let survey = kept().ok_or_else(|| {
            CommandError::Said(crate::msg!("this is not an exported game with packs; give game: the folder of an exported game to check its packs"))
        })?;
        return Ok(answer(&survey, None));
    };
    let given = session.allowed(&given, Access::Read)?;
    let dir = if given.is_dir() { given.clone() } else { given.parent().map(Path::to_path_buf).unwrap_or_default() };
    let base_file = dir.join(PACK_FILE);
    let (base, note) = if base_file.is_file() {
        let opened = crate::pack::open_file(&base_file).map_err(CommandError::Failed)?;
        let opened =
            opened.ok_or_else(|| CommandError::Said(crate::msg!("{file} is a first-version pack, which lists no packs", file = base_file.display())))?;
        opened.checked().map_err(|e| CommandError::Said(crate::msg!("{file}: {e}", file = base_file.display(), e = e)))?;
        (opened.meta, None)
    } else {
        (None, Some("The game's base pack is built into its program, so the packs were checked without the list of those exported with it."))
    };
    // The game's project's packs, for packs written before packs said what they are.
    let packs = if base_file.is_file() {
        crate::pack::unpack_one(&base_file, |path| path.ends_with(&format!(".{}", crate::project_cmds::PROJECT_EXTENSION)) && !path.contains('/'))
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<crate::project_cmds::ProjectFile>(&bytes).ok())
            .map(|p| p.packs)
            .unwrap_or_default()
    } else {
        crate::packs::Packs::default()
    };
    let folder = dir.join(PACKS_FOLDER);
    Ok(answer(&survey(&folder, &packs, base.as_ref()), note))
}

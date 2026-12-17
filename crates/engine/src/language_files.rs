//! Pictures and sounds per language: a file of the project (a picture or a sound) may name a
//! stand-in for each language, read in its place while the game plays in that language (a sign
//! with words on it, a spoken line). A language without a stand-in reads the default language's,
//! else the file itself, as a key without text shows the default language's text.
//!
//! The table is the project's settings (`settings.text.files`, project format 23), beside the
//! languages it names: renaming a language changes both in one write, play reads both when it
//! starts, and an exported game carries the project file already. A file of its own would have to
//! be found, packed and kept in step with the languages.
//!
//! While the game plays, the stand-ins of its language are given to the game's files
//! (`bayleaf_core::files::set_stand_ins`), the one point every read of a running game goes
//! through, so scenes, scripts, interfaces and an exported game all read them alike. When the
//! language changes, pictures shown switch at once (the caches of images follow the file read);
//! sounds already playing go on, and each sound played after the change is in the new language.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// By file (relative to the project folder, with `/`), its stand-in per language code.
pub type LanguageFiles = BTreeMap<String, BTreeMap<String, String>>;

/// Most files with stand-ins a project lists.
pub const MAX_FILES: usize = 4096;
/// Longest path of a file or a stand-in, in bytes.
const MAX_PATH: usize = 512;
/// Most stand-ins one file has.
const MAX_STAND_INS: usize = 64;

/// What a file with stand-ins is: a stand-in is of the same kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
}

/// What `path` (relative to the project folder, with `/`) is, when it may have stand-ins or be one:
/// a picture or a sound inside the project, named plainly.
pub fn kind_of(path: &str) -> Option<Kind> {
    if path.is_empty() || path.len() > MAX_PATH || path.contains(':') || path.chars().any(char::is_control) {
        return None;
    }
    if crate::uses::plain(path).as_deref() != Some(path) {
        return None;
    }
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    if bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        Some(Kind::Picture)
    } else if bayleaf_scene::components::SOUND_EXTENSIONS.contains(&extension.as_str()) {
        Some(Kind::Sound)
    } else {
        None
    }
}

/// Whether the project's table reads: plain paths of pictures and sounds, each stand-in of its
/// file's kind and not the file itself, language codes once each.
pub(crate) fn check(files: &LanguageFiles) -> Result<(), String> {
    if files.len() > MAX_FILES {
        return Err(format!("at most {MAX_FILES} files have stand-ins"));
    }
    for (file, stand_ins) in files {
        let kind = kind_of(file).ok_or_else(|| format!("{file:?} is not a picture or a sound inside the project, named relative to its folder"))?;
        if stand_ins.len() > MAX_STAND_INS {
            return Err(format!("{file} has more than {MAX_STAND_INS} stand-ins"));
        }
        let mut seen = BTreeSet::new();
        for (language, stand_in) in stand_ins {
            if !bayleaf_scene::text::valid_language(language) || !seen.insert(language.to_ascii_lowercase()) {
                return Err(format!("{file}: {language:?} is not a language code such as en, pl or pt-BR, once"));
            }
            if kind_of(stand_in) != Some(kind) || stand_in == file {
                return Err(format!("{file}: its {language} stand-in {stand_in:?} is not another {} inside the project", noun(kind)));
            }
        }
    }
    Ok(())
}

fn noun(kind: Kind) -> &'static str {
    match kind {
        Kind::Picture => "picture",
        Kind::Sound => "sound",
    }
}

/// The stand-in a file reads in `language`: its own for the language, else the default language's.
pub fn stand_in_for<'a>(stand_ins: &'a BTreeMap<String, String>, language: &str, default: &str) -> Option<&'a str> {
    let find = |code: &str| stand_ins.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map(|(_, s)| s.as_str());
    find(language).or_else(|| find(default))
}

/// Gives the game's files the stand-ins of `language` (while the game plays). Stand-ins the
/// session may not read are left out, so an agent's game stays inside its folders.
pub(crate) fn follow(session: &Session, language: &str) {
    let Some(dir) = session.project_dir() else { return };
    let text = crate::project_cmds::settings_of(session).text;
    let table: BTreeMap<PathBuf, PathBuf> = text
        .files
        .iter()
        .filter_map(|(file, stand_ins)| {
            let stand_in = crate::uses::inside(dir, stand_in_for(stand_ins, language, &text.default_language)?);
            session.allowed(&stand_in, Access::Read).ok()?;
            Some((crate::uses::inside(dir, file), stand_in))
        })
        .collect();
    bayleaf_core::files::set_stand_ins(dir, table);
}

/// Takes the stand-ins away when play stops: the editor shows each file itself.
pub(crate) fn forget(session: &Session) {
    if let Some(dir) = session.project_dir() {
        bayleaf_core::files::set_stand_ins(dir, BTreeMap::new());
    }
}

/// While the game plays, gives it the stand-ins as the table now says.
fn follow_now(session: &Session) {
    if let Some(text) = session.game_text() {
        follow(session, &text.language());
    }
}

/// A language's code changes in every file's stand-ins; refused when a file has stand-ins in both
/// codes, as one would be lost.
pub(crate) fn rename_language(files: &mut LanguageFiles, from: &str, to: &str) -> Result<(), String> {
    let same = from.eq_ignore_ascii_case(to);
    for (file, stand_ins) in files.iter_mut() {
        let Some(code) = stand_ins.keys().find(|c| c.eq_ignore_ascii_case(from)).cloned() else { continue };
        if !same && stand_ins.keys().any(|c| c.eq_ignore_ascii_case(to)) {
            return Err(format!("{file} has stand-ins in both {from} and {to}, and renaming would lose the {to} one; remove one of the two first"));
        }
        if let Some(stand_in) = stand_ins.remove(&code) {
            stand_ins.insert(to.to_owned(), stand_in);
        }
    }
    Ok(())
}

/// The files of the project in `project` that have stand-ins, for the export to leave as they are.
pub(crate) fn with_stand_ins(project: &Path) -> BTreeSet<String> {
    crate::project_cmds::project_file_in(project)
        .and_then(|file| crate::project_cmds::ProjectFile::read(&file).ok())
        .map(|p| p.settings.text.files.into_iter().filter(|(_, stand_ins)| !stand_ins.is_empty()).map(|(file, _)| file).collect())
        .unwrap_or_default()
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let in_project = |id, label, params, run| CommandSpec {
        id,
        label,
        menu: "",
        shortcut: "",
        params,
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: |s: &Session| if s.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first; files per language are its settings")) },
        run,
    };
    vec![
        in_project(
            "text.file.list",
            "List Files per Language",
            "none; the project's pictures and sounds with stand-ins per language: {files: [{file, standIns: {language: path}, notThere: [language] (stand-ins whose file is not there), reads? (while playing: the file read now, in the language the game plays in)}], languages, defaultLanguage}. A language without a stand-in reads the default language's, else the file itself",
            list,
        ),
        in_project(
            "text.file.add",
            "Add File per Language",
            "{file}: lists a picture or sound of the project (relative to the project folder) to give stand-ins per language; refuses one listed",
            add,
        ),
        in_project(
            "text.file.set",
            "Set File per Language",
            "{file, language, standIn}: while the game plays in language (one of the project's), file is read as standIn, a picture for a picture and a sound for a sound, both inside the project; an empty standIn takes that language's away. Lists file when it is new. Returns {there} (whether standIn is there)",
            set,
        ),
        in_project("text.file.remove", "Remove File per Language", "{file}: takes every stand-in of file away", remove),
    ]
}

/// A file param as the table names it (relative to the project folder, with `/`), and its kind;
/// refused when it is outside the project, not a picture or a sound, or may not be read.
fn project_file(session: &Session, given: &str, what: &str) -> Result<(String, Kind), CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let relative = if Path::new(given).is_absolute() {
        crate::uses::relative_to(&bayleaf_core::files::plain(dir), &bayleaf_core::files::plain(Path::new(given)))
    } else {
        crate::uses::plain(given)
    };
    let relative = relative
        .filter(|r| r.len() <= MAX_PATH)
        .ok_or_else(|| CommandError::BadParams(format!("{what} must be a file inside the project folder, not {given:?}")))?;
    let kind = kind_of(&relative).ok_or_else(|| {
        CommandError::BadParams(format!(
            "{what} must be a picture ({}) or a sound ({}), not {given:?}",
            bayleaf_render::assets::IMAGE_EXTENSIONS.join(", "),
            bayleaf_scene::components::SOUND_EXTENSIONS.join(", ")
        ))
    })?;
    session.allowed(&crate::uses::inside(dir, &relative), Access::Read)?;
    Ok((relative, kind))
}

/// Changes the table with `change`, checks it and writes the project file; while the game plays,
/// it reads the stand-ins as they are now.
fn change_files<T>(session: &Session, change: impl FnOnce(&mut LanguageFiles) -> Result<T, String>) -> Result<T, CommandError> {
    let mut out = None;
    crate::game_text::change_languages(session, |text| {
        out = Some(change(&mut text.files)?);
        Ok(())
    })?;
    follow_now(session);
    out.ok_or_else(|| CommandError::Failed("the change was not made".to_owned()))
}

fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    let dir = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let text = crate::project_cmds::settings_of(session).text;
    let playing = session.game_text().is_some();
    let files: Vec<Value> = text
        .files
        .iter()
        .map(|(file, stand_ins)| {
            let not_there: Vec<&String> = stand_ins
                .iter()
                .filter(|(_, stand_in)| !bayleaf_core::files::is_file(crate::uses::inside(&dir, stand_in)))
                .map(|(language, _)| language)
                .collect();
            let mut entry = json!({ "file": file, "standIns": stand_ins, "notThere": not_there });
            if playing {
                let read = bayleaf_core::files::stand_in(&crate::uses::inside(&dir, file)).into_owned();
                entry["reads"] = json!(crate::uses::relative_to(&dir, &read).unwrap_or_else(|| file.clone()));
            }
            entry
        })
        .collect();
    Ok(json!({ "files": files, "languages": text.languages, "defaultLanguage": text.default_language }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileParams {
    file: String,
}

fn add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FileParams = parse(params)?;
    let (file, _) = project_file(session, &p.file, "file")?;
    change_files(session, |files| {
        if files.contains_key(&file) {
            return Err(format!("{file} is listed already"));
        }
        files.insert(file.clone(), BTreeMap::new());
        Ok(())
    })?;
    Ok(json!({ "file": file }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SetParams {
    file: String,
    language: String,
    stand_in: String,
}

fn set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    let (file, kind) = project_file(session, &p.file, "file")?;
    let language = crate::game_text::project_language(session, &p.language).map_err(CommandError::BadParams)?;
    let stand_in = if p.stand_in.is_empty() {
        None
    } else {
        let (stand_in, its_kind) = project_file(session, &p.stand_in, "standIn")?;
        if its_kind != kind || stand_in == file {
            return Err(CommandError::BadParams(format!("{file} is a {}, so its stand-in is another {}", noun(kind), noun(kind))));
        }
        Some(stand_in)
    };
    change_files(session, |files| {
        let stand_ins = files.entry(file.clone()).or_default();
        stand_ins.retain(|code, _| !code.eq_ignore_ascii_case(&language));
        if let Some(stand_in) = &stand_in {
            stand_ins.insert(language.clone(), stand_in.clone());
        }
        Ok(())
    })?;
    let dir = session.project_dir().map(Path::to_path_buf).unwrap_or_default();
    let there = stand_in.as_deref().is_some_and(|s| bayleaf_core::files::is_file(crate::uses::inside(&dir, s)));
    Ok(json!({ "file": file, "language": language, "standIn": stand_in, "there": there }))
}

fn remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FileParams = parse(params)?;
    // A file listed may be gone, or no longer a picture: it is taken away by its name as listed.
    let file = crate::uses::plain(&p.file).unwrap_or_else(|| p.file.clone());
    change_files(session, |files| files.remove(&file).map(|_| ()).ok_or_else(|| format!("{file} has no stand-ins listed")))?;
    Ok(json!({ "file": file }))
}

/// What the export check says of the files per language: a stand-in that is not there, or is in a
/// folder a game leaves behind (the game then shows the file itself in that language), and a file
/// with stand-ins that is not there.
pub(crate) fn export_findings(session: &Session) -> Vec<crate::export::Finding> {
    use crate::export::{Finding, Severity};
    let Some(dir) = session.project_dir() else { return Vec::new() };
    let text = crate::project_cmds::settings_of(session).text;
    if text.files.is_empty() {
        return Vec::new();
    }
    let taken = crate::export::taken_along(dir).map(|(taken, ..)| taken).unwrap_or_default();
    let mut out = Vec::new();
    let mut warn = |message: String, file: &str| out.push(Finding { severity: Severity::Warning, message, file: Some(file.to_owned()), fix: None });
    for (file, stand_ins) in &text.files {
        if !bayleaf_core::files::is_file(crate::uses::inside(dir, file)) {
            warn(format!("{file} has stand-ins per language but is not there itself."), file);
        }
        for (language, stand_in) in stand_ins {
            if !bayleaf_core::files::is_file(crate::uses::inside(dir, stand_in)) {
                warn(format!("The {language} stand-in of {file}, {stand_in}, is not there; the game shows {file} in {language}."), file);
            } else if !taken.contains(stand_in) {
                warn(
                    format!("The {language} stand-in of {file}, {stand_in}, is in a folder the game leaves behind; the game shows {file} in {language}."),
                    file,
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;

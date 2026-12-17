//! Game text in many languages: the project's text tables (`.btext`, `bayleaf_scene::text`), its
//! languages (Project Settings, `settings.text`), and the language a game plays in.
//!
//! A game starts in the language the player chose last time (kept in the project's
//! `saves/language.json`, beside the saved values), else the system's language when the project
//! offers it or one of its family, else the project's default language. Scripts and agents change
//! it while the game plays, and that choice is kept for the next play.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bayleaf_scene::text::{GameTexts, TEXT_EXTENSION, TextTable};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::project_cmds::TextSettings;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, parse};

/// Most text tables play mode and `text.check` read.
pub const MAX_TABLES: usize = 1024;

/// Where the player's language is kept between plays, relative to the project folder.
pub const LANGUAGE_FILE: &str = "saves/language.json";
const LANGUAGE_FORMAT: &str = "bayleaf.language";
const LANGUAGE_VERSION: u32 = 1;
/// Largest language file read, in bytes.
const MAX_LANGUAGE_FILE: u64 = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageFile {
    format: String,
    version: u32,
    language: String,
}

/// The language file of the session's project, if it has one.
pub fn language_path(session: &Session) -> Option<PathBuf> {
    session.project_dir().map(|dir| dir.join(LANGUAGE_FILE))
}

/// The language the player chose in an earlier play: `None` when there is no project, no choice
/// yet, or the file does not read as one.
pub fn read_language(session: &Session) -> Result<Option<String>, String> {
    let Some(path) = language_path(session) else { return Ok(None) };
    let path = session.allowed(&path, Access::Read).map_err(|e| e.to_string())?;
    // The size first, so a huge file is never read.
    match bayleaf_core::files::len(&path) {
        Ok(len) if len > MAX_LANGUAGE_FILE => {
            return Err(format!("{} is larger than {MAX_LANGUAGE_FILE} bytes, so it is not a language file", path.display()));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    let text = match bayleaf_core::files::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let file: LanguageFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.format != LANGUAGE_FORMAT || file.version != LANGUAGE_VERSION || !bayleaf_scene::text::valid_language(&file.language) {
        return Err(format!("{} is not a version {LANGUAGE_VERSION} language file", path.display()));
    }
    Ok(Some(file.language))
}

/// Keeps `language` as the player's choice for the next plays; an error when there is no project
/// or it may not be written.
pub fn write_language(session: &Session, language: &str) -> Result<PathBuf, String> {
    let path = language_path(session).ok_or("the language is kept only in a project")?;
    let path = session.allowed(&path, Access::Write).map_err(|e| e.to_string())?;
    if let Some(folder) = path.parent() {
        bayleaf_core::files::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let file = LanguageFile { format: LANGUAGE_FORMAT.to_owned(), version: LANGUAGE_VERSION, language: language.to_owned() };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    bayleaf_core::files::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// The system's language, such as `pl-PL`, when it says.
pub fn system_language() -> Option<String> {
    sys_locale::get_locale()
}

/// The language a game in this project starts in, and why the player's earlier choice could not be
/// read, if it could not.
pub fn starting_language(session: &Session) -> (String, Option<String>) {
    let settings = crate::project_cmds::settings_of(session).text;
    let (saved, problem) = match read_language(session) {
        Ok(saved) => (saved, None),
        Err(problem) => (None, Some(problem)),
    };
    let chosen = bayleaf_scene::text::choose_language(&settings.languages, &settings.default_language, saved.as_deref(), system_language().as_deref());
    (chosen, problem)
}

/// The project's text tables, each with its path relative to the project folder (with `/`), at
/// most [`MAX_TABLES`]; and whether that is all of them. Listed through the game's files, so an
/// exported game finds them in its pack too. Hidden and build folders, links to folders (which
/// may lead back up, round and round), and folders and files the session may not read are
/// skipped. A scene outside any project has none: the folder it would search is only where the
/// scene, or the program, happens to be.
fn table_files(session: &Session) -> (Vec<(PathBuf, String)>, bool) {
    let Some(base) = session.project_dir().map(Path::to_path_buf) else { return (Vec::new(), true) };
    let suffix = format!(".{TEXT_EXTENSION}");
    let mut out = Vec::new();
    let mut pending = vec![base.clone()];
    while let Some(dir) = pending.pop() {
        if session.allowed(&dir, Access::Read).is_err() {
            continue;
        }
        let Ok(entries) = bayleaf_core::files::read_dir(&dir) else { continue };
        for path in entries {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            // A link on disk (a symbolic link or a junction) is not followed; a packed game's
            // files are not on disk and have none.
            let link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
            if bayleaf_core::files::is_dir(&path) {
                if !link {
                    pending.push(path);
                }
            } else if name.to_ascii_lowercase().ends_with(&suffix) {
                if session.allowed(&path, Access::Read).is_err() {
                    continue;
                }
                if out.len() >= MAX_TABLES {
                    return (out, false);
                }
                let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                out.push((path, relative));
            }
        }
    }
    (out, true)
}

/// A text table's path relative to the project folder, and the table or why it does not read.
type ReadTable = (String, Result<TextTable, String>);

/// Every text table of the project, read: by path relative to the project folder, or why it does
/// not read; and whether that is all of them.
fn project_tables(session: &Session) -> (Vec<ReadTable>, bool) {
    let (files, complete) = table_files(session);
    let mut tables: Vec<ReadTable> = files.into_iter().map(|(path, relative)| (relative, TextTable::load(&path).map_err(|e| e.to_string()))).collect();
    // A key two tables give means the first in path order, wherever the files were found.
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    (tables, complete)
}

/// The game's text for play: every table of the project in the project's languages, and what
/// could not be read or clashes.
pub(crate) fn load_all(session: &Session) -> (GameTexts, Vec<crate::Message>) {
    let settings = crate::project_cmds::settings_of(session).text;
    let mut texts = GameTexts::new(settings.languages, settings.default_language);
    let mut problems = Vec::new();
    let (tables, complete) = project_tables(session);
    if !complete {
        problems.push(crate::msg!("Only the first {max_tables} text tables are read.", max_tables = MAX_TABLES));
    }
    for (relative, table) in tables {
        match table {
            Ok(table) => {
                for key in texts.add(&table) {
                    problems.push(crate::msg!(
                        "{key} in {relative} is given by another text table too; that one's texts are used.",
                        key = key,
                        relative = relative
                    ));
                }
            }
            Err(why) => problems.push(crate::msg!("The text table {relative} is not read: {why}.", relative = relative, why = why)),
        }
    }
    (texts, problems)
}

/// The game's text and the language play starts in, for a new script host.
pub(crate) fn for_play(session: &Session) -> (bayleaf_script::SharedText, Vec<crate::Message>) {
    let (texts, mut problems) = load_all(session);
    let (language, problem) = starting_language(session);
    if let Some(problem) = problem {
        problems.push(crate::msg!("The player's language from the last play could not be read: {problem}", problem = problem));
    }
    (Arc::new(bayleaf_script::GameText::new(texts, language)), problems)
}

/// When the language changed (after a step or a message): pictures and sounds follow it, and it is
/// kept for the next plays.
pub(crate) fn keep_language(session: &mut Session) {
    let Some(text) = session.play.as_ref().map(|p| p.host.game_text()) else { return };
    if !text.take_changed() {
        return;
    }
    crate::language_files::follow(session, &text.language());
    if session.project_dir().is_none() {
        return;
    }
    if let Err(error) = write_language(session, &text.language()) {
        session.say(Level::Error, crate::msg!("The game's language could not be kept for the next play: {error}", error = error));
    }
}

impl Session {
    /// While the game plays: its text and the language it plays in now.
    pub fn game_text(&self) -> Option<bayleaf_script::SharedText> {
        self.play.as_ref().map(|p| p.host.game_text())
    }
}

/// A game state value as text shows it: whole numbers without a point, others with two places.
pub fn number_text(value: f64) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.2}") }
}

/// The game value `name`: the game's own, else the first player's.
fn game_value(game: Option<&bayleaf_script::GameState>, name: &str) -> Option<f64> {
    let game = game?;
    game.game.get(name).or_else(|| game.players.values().next().and_then(|p| p.get(name))).copied()
}

/// `key`'s text in the language the game plays in, with `{name}` filled in from the game's values
/// (`game` first, then the first player's).
pub fn shown_text(text: &bayleaf_script::GameText, key: &str, game: Option<&bayleaf_script::GameState>) -> String {
    let template = text.text(key);
    bayleaf_scene::text::fill(&template, &|name| game_value(game, name).map(number_text))
}

/// Counted text `key` in the language the game plays in, in the form the language uses for the
/// game value `value` (rounded to a whole number; one not set yet counts as 0, as scripts read
/// it), with `{count}` and the other `{name}` placeholders filled in as [`shown_text`] fills them.
pub fn shown_counted_text(text: &bayleaf_script::GameText, key: &str, value: &str, game: Option<&bayleaf_script::GameState>) -> String {
    // A float past the range of whole numbers saturates; not a number counts as 0.
    let count = game_value(game, value).unwrap_or(0.0).round() as i64;
    let template = text.text_count(key, count);
    bayleaf_scene::text::fill(&template, &|name| game_value(game, name).map(number_text))
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    let in_project = |id, label, params, run| CommandSpec {
        id,
        label,
        menu: "",
        shortcut: "",
        params,
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: |s: &Session| if s.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first; the game's languages are its settings")) },
        run,
    };
    vec![
        spec(
            "text.table.get",
            "Read Game Text",
            "{path}: a text table (.btext, relative to the project folder or absolute); returns {table: {texts: {key: {language: text}}}, languages, defaultLanguage (the project's), missing: [{language, key}] (keys without text in a project language)}",
            table_get,
        ),
        spec(
            "text.table.set",
            "Write Game Text",
            "{path, table: {texts: {key: {language: text}}}}: writes a text table (all of it). Keys are 1 to 128 bytes of letters, digits and . _ - /; languages are codes such as en, pl or pt-BR",
            table_set,
        ),
        spec(
            "text.set",
            "Set Game Text",
            "{path, key, language, text}: sets one key's text in one of the project's languages, adding the key when it is new; an empty text removes that language's text",
            text_set,
        ),
        spec("text.key.add", "Add Game Text Key", "{path, key}: adds a key without texts to a text table; refuses one it has", key_add),
        spec("text.key.rename", "Rename Game Text Key", "{path, key, to}: renames a key of a text table, keeping its texts; refuses a name it has", key_rename),
        spec("text.key.remove", "Remove Game Text Key", "{path, key}: removes a key and its texts from a text table", key_remove),
        in_project(
            "text.language.add",
            "Add Game Language",
            "{language}: adds a language (a code such as de or pt-BR) to the project's languages, last",
            language_add,
        ),
        in_project(
            "text.language.remove",
            "Remove Game Language",
            "{language}: removes a language from the project's languages (not the default one, nor the last); text tables keep their texts in it",
            language_remove,
        ),
        in_project(
            "text.language.rename",
            "Rename Game Language",
            "{language, to}: changes a language's code in the project's languages and in every text table of the project; refused, changing nothing, while a table does not read or a key has texts in both codes. Returns {tables} (the tables changed)",
            language_rename,
        ),
        in_project(
            "text.language.setDefault",
            "Set Default Game Language",
            "{language}: the language a key without text in the player's language shows instead",
            language_set_default,
        ),
        in_project(
            "text.font.set",
            "Set Game Font",
            "{language?, font}: the font file (.ttf or .otf, relative to the project; \"\" for none) the game's text draws in: with language, that language's own (used while the game plays in it, and for its name in a language menu; for a script the game's font lacks, such as a CJK face for ja, ko or zh), else the game's. Returns {font, fonts: {code: font}}",
            font_set,
        ),
        spec(
            "text.check",
            "Check Game Text",
            "none; every text table of the project: {languages, defaultLanguage, tables, keys, missing: [{language, key, table}] (keys without text in a project language), clashes: [{key, tables}] (keys two tables give), placeholders: [{key, language, table}] (texts whose {name} placeholders differ from the default language's), problems: [text] (tables that do not read), complete}",
            check,
        ),
        spec(
            "text.lookup",
            "Look Up Game Text",
            "{key, language?, values?: {name: text or number}, count?}: what the game shows for key in language (the language the game plays in while playing, else the project's default), with {name} placeholders filled from values; with count, the counted text's form the language uses for that many (key.one, key.few, key.other…, else key) with {count} filled in; returns {text, language, found (some table has the key)}",
            lookup,
        ),
        spec(
            "text.export",
            "Export Game Text",
            "{path, to}: writes a text table for translators to to: a .csv (comma-separated, quoted as spreadsheets do) or a .tsv (tab-separated; \\t, \\n and \\\\ in cells, and a cell holding a quote quoted as spreadsheets do) file with a key column, then one column per project language. Returns {path, keys}",
            export,
        ),
        spec(
            "text.import",
            "Import Game Text",
            "{path, from}: reads a .csv or .tsv file as text.export writes it into a text table: each row's non-empty cells set that key's text in the column's language (adding keys that are new); empty cells change nothing. Every column must be a project language. Returns {keys, texts, added}",
            import,
        ),
        CommandSpec {
            id: "play.language.get",
            label: "Game Language",
            menu: "",
            shortcut: "",
            params: "none; while playing, the language the game plays in and the project's languages: {language, languages, defaultLanguage}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| crate::play::playing(s),
            run: play_language_get,
        },
        CommandSpec {
            id: "play.language.set",
            label: "Set Game Language",
            menu: "",
            shortcut: "",
            params: "{language}: while playing, plays in one of the project's languages from now on, as a script's set_language does: game text and interfaces follow, and the game keeps it for the next plays",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| crate::play::playing(s),
            run: play_language_set,
        },
    ]
}

/// A text table's path, relative to the project folder or absolute, checked for `access`.
fn table_path(session: &Session, path: &Path, access: Access) -> Result<PathBuf, CommandError> {
    if !path.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{TEXT_EXTENSION}")) {
        return Err(CommandError::BadParams(format!("give a .{TEXT_EXTENSION} file")));
    }
    session.allowed(&session.script_dir().join(path), access)
}

/// The separator of a file for translators, by its extension.
fn separator_of(path: &Path) -> Result<char, CommandError> {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("csv") => Ok(','),
        Some("tsv") => Ok('\t'),
        _ => Err(CommandError::BadParams("give a .csv or .tsv file".to_owned())),
    }
}

fn read_table(path: &Path) -> Result<TextTable, CommandError> {
    TextTable::load(path).map_err(|e| CommandError::Said(crate::msg!("{path}: {e}", path = path.display(), e = e)))
}

fn save_table(path: &Path, table: &TextTable) -> Result<(), CommandError> {
    table.validate().map_err(CommandError::BadParams)?;
    table.save(path).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))
}

/// Reads a table, changes it with `change`, checks the result and writes it; nothing is written
/// when the change or the check fails.
fn edit_table<T>(session: &Session, path: &Path, change: impl FnOnce(&mut TextTable) -> Result<T, String>) -> Result<T, CommandError> {
    let path = table_path(session, path, Access::Write)?;
    let mut table = read_table(&path)?;
    let out = change(&mut table).map_err(CommandError::BadParams)?;
    save_table(&path, &table)?;
    Ok(out)
}

fn key_param(key: &str) -> Result<(), String> {
    if bayleaf_scene::text::valid_key(key) {
        Ok(())
    } else {
        Err(format!("{key:?} is not a key: 1 to {} bytes of letters, digits and . _ - /", bayleaf_scene::text::MAX_KEY))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn table_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let table = read_table(&table_path(session, &p.path, Access::Read)?)?;
    let settings = crate::project_cmds::settings_of(session).text;
    let missing = bayleaf_scene::text::missing(&table, &settings.languages);
    Ok(json!({ "table": table, "languages": settings.languages, "defaultLanguage": settings.default_language, "missing": missing }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TableSetParams {
    path: PathBuf,
    table: TextTable,
}

fn table_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TableSetParams = parse(params)?;
    p.table.validate().map_err(CommandError::BadParams)?;
    let path = table_path(session, &p.path, Access::Write)?;
    save_table(&path, &p.table)?;
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextSetParams {
    path: PathBuf,
    key: String,
    language: String,
    text: String,
}

/// The project's spelling of `language`, or why it is not one of its languages.
pub(crate) fn project_language(session: &Session, language: &str) -> Result<String, String> {
    let settings = crate::project_cmds::settings_of(session).text;
    settings
        .languages
        .iter()
        .find(|l| l.eq_ignore_ascii_case(language))
        .cloned()
        .ok_or_else(|| format!("{language:?} is not one of the project's languages ({}); add it first (text.language.add)", settings.languages.join(", ")))
}

fn text_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TextSetParams = parse(params)?;
    key_param(&p.key).map_err(CommandError::BadParams)?;
    let language = project_language(session, &p.language).map_err(CommandError::BadParams)?;
    if p.text.len() > bayleaf_scene::text::MAX_TEXT {
        return Err(CommandError::BadParams(format!("a text has at most {} bytes", bayleaf_scene::text::MAX_TEXT)));
    }
    edit_table(session, &p.path, |table| {
        table.set(&p.key, &language, &p.text);
        Ok(())
    })?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyParams {
    path: PathBuf,
    key: String,
}

fn key_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: KeyParams = parse(params)?;
    key_param(&p.key).map_err(CommandError::BadParams)?;
    edit_table(session, &p.path, |table| {
        if table.texts.contains_key(&p.key) {
            return Err(format!("the table has {} already", p.key));
        }
        table.texts.insert(p.key.clone(), BTreeMap::new());
        Ok(())
    })?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    path: PathBuf,
    key: String,
    to: String,
}

fn key_rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RenameParams = parse(params)?;
    key_param(&p.to).map_err(CommandError::BadParams)?;
    edit_table(session, &p.path, |table| {
        if table.texts.contains_key(&p.to) {
            return Err(format!("the table has {} already", p.to));
        }
        let texts = table.texts.remove(&p.key).ok_or_else(|| format!("the table has no key {:?}", p.key))?;
        table.texts.insert(p.to.clone(), texts);
        Ok(())
    })?;
    Ok(json!({}))
}

fn key_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: KeyParams = parse(params)?;
    edit_table(session, &p.path, |table| table.texts.remove(&p.key).map(|_| ()).ok_or_else(|| format!("the table has no key {:?}", p.key)))?;
    Ok(json!({}))
}

/// Changes the project's languages (or its files per language) with `change`, checks them and
/// writes the project file.
pub(crate) fn change_languages(session: &Session, change: impl FnOnce(&mut TextSettings) -> Result<(), String>) -> Result<TextSettings, CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = crate::project_cmds::project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = crate::project_cmds::ProjectFile::read(&path)?;
    change(&mut project.settings.text).map_err(CommandError::BadParams)?;
    project.settings.text.check().map_err(CommandError::BadParams)?;
    project.version = crate::project_cmds::PROJECT_VERSION;
    project.write(&path)?;
    Ok(project.settings.text)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageParams {
    language: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FontSetParams {
    #[serde(default)]
    language: Option<String>,
    font: String,
}

fn font_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FontSetParams = parse(params)?;
    let font = p.font.trim().replace('\\', "/");
    let settings = change_languages(session, |text| {
        match &p.language {
            None => text.font.clone_from(&font),
            Some(language) => {
                let code = text
                    .languages
                    .iter()
                    .find(|l| l.eq_ignore_ascii_case(language))
                    .cloned()
                    .ok_or_else(|| format!("the project has no language {language:?}"))?;
                if font.is_empty() {
                    text.fonts.remove(&code);
                } else {
                    text.fonts.insert(code, font.clone());
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({ "font": settings.font, "fonts": settings.fonts }))
}

fn languages_json(settings: &TextSettings) -> Value {
    json!({ "languages": settings.languages, "defaultLanguage": settings.default_language })
}

fn language_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LanguageParams = parse(params)?;
    let settings = change_languages(session, |text| {
        if text.languages.iter().any(|l| l.eq_ignore_ascii_case(&p.language)) {
            return Err(format!("the project has {} already", p.language));
        }
        text.languages.push(p.language.clone());
        Ok(())
    })?;
    Ok(languages_json(&settings))
}

fn language_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LanguageParams = parse(params)?;
    let settings = change_languages(session, |text| {
        let at =
            text.languages.iter().position(|l| l.eq_ignore_ascii_case(&p.language)).ok_or_else(|| format!("the project has no language {:?}", p.language))?;
        if text.languages[at] == text.default_language {
            return Err(format!("{} is the default language; choose another default first", text.default_language));
        }
        let gone = text.languages.remove(at);
        // Its own font goes with it.
        text.fonts.retain(|code, _| !code.eq_ignore_ascii_case(&gone));
        Ok(())
    })?;
    Ok(languages_json(&settings))
}

fn language_set_default(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LanguageParams = parse(params)?;
    let settings = change_languages(session, |text| {
        let found =
            text.languages.iter().find(|l| l.eq_ignore_ascii_case(&p.language)).ok_or_else(|| format!("the project has no language {:?}", p.language))?;
        text.default_language = found.clone();
        Ok(())
    })?;
    Ok(languages_json(&settings))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageRenameParams {
    language: String,
    to: String,
}

fn language_rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LanguageRenameParams = parse(params)?;
    if !bayleaf_scene::text::valid_language(&p.to) {
        return Err(CommandError::BadParams(format!("{:?} is not a language code such as en, pl or pt-BR", p.to)));
    }
    let from = project_language(session, &p.language).map_err(CommandError::BadParams)?;
    let same = from.eq_ignore_ascii_case(&p.to);
    if !same && crate::project_cmds::settings_of(session).text.languages.iter().any(|l| l.eq_ignore_ascii_case(&p.to)) {
        return Err(CommandError::BadParams(format!("the project has {} already", p.to)));
    }
    // Every table first, so a table that cannot be read or changed stops it before anything is
    // written: one left out would keep its texts under a code the project no longer has.
    let (tables, complete) = project_tables(session);
    if !complete {
        return Err(CommandError::Said(crate::msg!(
            "the project has more than {max_tables} text tables, so not all of them could be renamed",
            max_tables = MAX_TABLES
        )));
    }
    let unread: Vec<String> = tables.iter().filter_map(|(relative, table)| table.as_ref().err().map(|why| format!("{relative} ({why})"))).collect();
    if !unread.is_empty() {
        return Err(CommandError::Said(crate::msg!(
            "these text tables do not read, so their texts would stay in {from}: {tables}; mend or move them first",
            from = from,
            tables = unread.join(", ")
        )));
    }
    let mut changed = Vec::new();
    let mut both = Vec::new();
    for (relative, table) in tables {
        let Ok(before) = table else { continue };
        let mut table = before.clone();
        let mut touched = false;
        for (key, texts) in &mut table.texts {
            let Some(code) = texts.keys().find(|c| c.eq_ignore_ascii_case(&from)).cloned() else { continue };
            // A text the key has in the new code already would be lost.
            if !same && texts.iter().any(|(c, t)| c.eq_ignore_ascii_case(&p.to) && !t.is_empty()) {
                both.push(format!("{key} in {relative}"));
                continue;
            }
            if let Some(text) = texts.remove(&code) {
                texts.retain(|c, _| !c.eq_ignore_ascii_case(&p.to));
                texts.insert(p.to.clone(), text);
                touched = true;
            }
        }
        if touched {
            let path = table_path(session, Path::new(&relative), Access::Write)?;
            changed.push((path, relative, before, table));
        }
    }
    if !both.is_empty() {
        let shown = both.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
        let more = if both.len() > 10 { format!(" and {} more", both.len() - 10) } else { String::new() };
        return Err(CommandError::BadParams(format!(
            "these keys have texts in both {from} and {}, and renaming would lose the {} ones: {shown}{more}; remove one of the two first",
            p.to, p.to
        )));
    }
    // The tables, then the project; when a write fails, the tables written are put back.
    let mut written: Vec<(PathBuf, String, TextTable)> = Vec::new();
    for (path, relative, before, table) in changed {
        if let Err(error) = save_table(&path, &table) {
            return Err(put_back(&written, error));
        }
        written.push((path, relative, before));
    }
    let settings = change_languages(session, |text| {
        if !same && text.languages.iter().any(|l| l.eq_ignore_ascii_case(&p.to)) {
            return Err(format!("the project has {} already", p.to));
        }
        for code in &mut text.languages {
            if *code == from {
                code.clone_from(&p.to);
            }
        }
        if text.default_language == from {
            text.default_language.clone_from(&p.to);
        }
        // Its own font follows it.
        if let Some(font) = text.fonts.remove(&from) {
            text.fonts.insert(p.to.clone(), font);
        }
        // And the pictures and sounds read in place of others in it.
        crate::language_files::rename_language(&mut text.files, &from, &p.to)
    });
    let settings = match settings {
        Ok(settings) => settings,
        Err(error) => return Err(put_back(&written, error)),
    };
    let mut out = languages_json(&settings);
    out["tables"] = json!(written.into_iter().map(|(_, relative, _)| relative).collect::<Vec<_>>());
    Ok(out)
}

/// Writes the tables a language rename wrote back as they were, after `error` stopped it; the
/// error, with the tables that could not be put back.
fn put_back(written: &[(PathBuf, String, TextTable)], error: CommandError) -> CommandError {
    let lost: Vec<&str> = written.iter().filter(|(path, _, before)| before.save(path).is_err()).map(|(_, relative, _)| relative.as_str()).collect();
    if lost.is_empty() {
        return error;
    }
    CommandError::Said(crate::msg!(
        "{error}; and these text tables could not be put back, so they have the new code: {tables}",
        error = error,
        tables = lost.join(", ")
    ))
}

fn check(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    Ok(check_json(session))
}

/// What `text.check` says of the project's text tables.
pub(crate) fn check_json(session: &Session) -> Value {
    let settings = crate::project_cmds::settings_of(session).text;
    let (tables, complete) = project_tables(session);
    let (mut missing, mut placeholders, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut count = 0;
    for (relative, table) in &tables {
        let table = match table {
            Ok(table) => table,
            Err(why) => {
                problems.push(format!("{relative}: {why}"));
                continue;
            }
        };
        count += 1;
        for gap in bayleaf_scene::text::missing(table, &settings.languages) {
            missing.push(json!({ "language": gap.language, "key": gap.key, "table": relative }));
        }
        for (key, texts) in &table.texts {
            owners.entry(key.clone()).or_default().push(relative.clone());
            let Some(default) = table.get(key, &settings.default_language) else { continue };
            let wanted: BTreeSet<String> = bayleaf_scene::text::placeholders(default).into_iter().collect();
            for (language, text) in texts {
                let has: BTreeSet<String> = bayleaf_scene::text::placeholders(text).into_iter().collect();
                if !text.is_empty() && has != wanted {
                    placeholders.push(json!({ "key": key, "language": language, "table": relative }));
                }
            }
        }
    }
    let keys = owners.len();
    let clashes: Vec<Value> =
        owners.into_iter().filter(|(_, in_tables)| in_tables.len() > 1).map(|(key, in_tables)| json!({ "key": key, "tables": in_tables })).collect();
    json!({
        "languages": settings.languages,
        "defaultLanguage": settings.default_language,
        "tables": count,
        "keys": keys,
        "missing": missing,
        "clashes": clashes,
        "placeholders": placeholders,
        "problems": problems,
        "complete": complete,
    })
}

/// What the export check says of the game's text: tables that do not read and keys two tables
/// give (warnings), and texts missing per language (a warning for each language).
pub(crate) fn export_findings(session: &Session) -> Vec<crate::export::Finding> {
    use crate::export::{Finding, Severity};
    let check = check_json(session);
    let mut out = Vec::new();
    let texts = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    for problem in check["problems"].as_array().into_iter().flatten() {
        out.push(Finding {
            severity: Severity::Warning,
            message: format!("A text table does not read, so its keys show as themselves: {}", texts(problem)),
            file: None,
            fix: None,
        });
    }
    for clash in check["clashes"].as_array().into_iter().flatten() {
        let tables: Vec<String> = clash["tables"].as_array().into_iter().flatten().map(texts).collect();
        out.push(Finding {
            severity: Severity::Warning,
            message: format!("The game text key {} is in {}; the first one's texts are used.", texts(&clash["key"]), tables.join(" and ")),
            file: tables.first().cloned(),
            fix: None,
        });
    }
    let default = texts(&check["defaultLanguage"]);
    let mut missing: BTreeMap<String, usize> = BTreeMap::new();
    for gap in check["missing"].as_array().into_iter().flatten() {
        *missing.entry(texts(&gap["language"])).or_default() += 1;
    }
    for (language, count) in missing {
        let shown = if language == default { "their keys".to_owned() } else { format!("the {default} texts") };
        let message = if count == 1 {
            format!("1 game text has no {language} text; it shows {shown}.")
        } else {
            format!("{count} game texts have no {language} text; they show {shown}.")
        };
        out.push(Finding { severity: Severity::Warning, message, file: None, fix: None });
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookupParams {
    key: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    values: BTreeMap<String, Value>,
    /// For a counted text: how many, which picks the form and fills `{count}`.
    #[serde(default)]
    count: Option<i64>,
}

fn lookup(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LookupParams = parse(params)?;
    key_param(&p.key).map_err(CommandError::BadParams)?;
    let text = match session.game_text() {
        Some(text) => text,
        None => Arc::new(bayleaf_script::GameText::new(load_all(session).0, crate::project_cmds::settings_of(session).text.default_language)),
    };
    let language = match &p.language {
        Some(code) => {
            text.texts().offered(code).map(str::to_owned).ok_or_else(|| CommandError::BadParams(format!("{code:?} is not one of the project's languages")))?
        }
        None => text.language(),
    };
    let template = match p.count {
        Some(count) => text.texts().text_count(&p.key, &language, count),
        None => text.texts().text(&p.key, &language),
    };
    let filled = bayleaf_scene::text::fill(&template, &|name| match p.values.get(name)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_f64().map(number_text),
        _ => None,
    });
    Ok(json!({ "text": filled, "language": language, "found": text.texts().has(&p.key) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportParams {
    path: PathBuf,
    to: PathBuf,
}

fn export(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ExportParams = parse(params)?;
    let separator = separator_of(&p.to)?;
    let table = read_table(&table_path(session, &p.path, Access::Read)?)?;
    let to = session.allowed(&session.script_dir().join(&p.to), Access::Write)?;
    let languages = crate::project_cmds::settings_of(session).text.languages;
    let mut text = bayleaf_scene::text::to_delimited(&table, &languages, separator);
    // Spreadsheets read a CSV file as UTF-8 when it starts with a byte order mark.
    if separator == ',' {
        text.insert(0, '\u{feff}');
    }
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(|e| CommandError::Said(crate::msg!("cannot make {folder}: {e}", folder = folder.display(), e = e)))?;
    }
    std::fs::write(&to, text).map_err(|e| CommandError::Said(crate::msg!("cannot write {to}: {e}", to = to.display(), e = e)))?;
    Ok(json!({ "path": to, "keys": table.texts.len() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportParams {
    path: PathBuf,
    from: PathBuf,
}

/// Largest file `text.import` reads.
const MAX_IMPORT_BYTES: u64 = 16 << 20;

fn import(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ImportParams = parse(params)?;
    let separator = separator_of(&p.from)?;
    let from = session.allowed(&session.script_dir().join(&p.from), Access::Read)?;
    let size = bayleaf_core::files::len(&from).map_err(|e| CommandError::Said(crate::msg!("cannot read {from}: {e}", from = from.display(), e = e)))?;
    if size > MAX_IMPORT_BYTES {
        return Err(CommandError::BadParams(format!("{} is larger than {} MiB", from.display(), MAX_IMPORT_BYTES >> 20)));
    }
    let text =
        bayleaf_core::files::read_to_string(&from).map_err(|e| CommandError::Said(crate::msg!("cannot read {from}: {e}", from = from.display(), e = e)))?;
    let (columns, rows) = bayleaf_scene::text::from_delimited(&text, separator).map_err(|e| CommandError::BadParams(format!("{}: {e}", from.display())))?;
    let columns = columns.iter().map(|c| project_language(session, c)).collect::<Result<Vec<_>, _>>().map_err(CommandError::BadParams)?;
    let (keys, texts, added) = edit_table(session, &p.path, |table| {
        let (mut texts, mut added) = (0, 0);
        for (key, cells) in &rows {
            if !table.texts.contains_key(key) {
                table.texts.insert(key.clone(), BTreeMap::new());
                added += 1;
            }
            for (language, cell) in columns.iter().zip(cells).filter(|(_, cell)| !cell.is_empty()) {
                table.set(key, language, cell);
                texts += 1;
            }
        }
        Ok((rows.len(), texts, added))
    })?;
    Ok(json!({ "keys": keys, "texts": texts, "added": added }))
}

fn play_language_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    let text = session.game_text().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    Ok(json!({ "language": text.language(), "languages": text.texts().languages, "defaultLanguage": text.texts().default_language }))
}

fn play_language_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LanguageParams = parse(params)?;
    let text = session.game_text().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    if !text.set_language(&p.language) {
        return Err(CommandError::BadParams(format!("{:?} is not one of the project's languages ({})", p.language, text.texts().languages.join(", "))));
    }
    keep_language(session);
    crate::interface::refresh_values(session);
    Ok(json!({ "language": text.language() }))
}

#[cfg(test)]
pub(crate) mod tests;

//! Game text (`.btext`): the game's own words in each of its languages, so menus, displays and
//! scripts say them in the player's language. This is the game's text, not the editor's.
//!
//! A text table holds keys (`menu.start`), each with its text per language code (`en`, `pl`,
//! `pt-BR`). A project has any number of tables; play mode reads them all as they were saved, and
//! a key means the same text whichever table holds it ([`GameTexts`]). The project's languages and
//! its default language are in Project Settings. Looking a key up tries the player's language,
//! then the default language, then gives the key itself, so a missing text shows as something a
//! player can report. Texts may hold `{name}` placeholders, which [`fill`] fills in.
//!
//! For translators a table goes out as CSV or TSV ([`to_delimited`]) and comes back
//! ([`from_delimited`]): a `key` column, then one column per language.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;

/// File extension of text tables.
pub const TEXT_EXTENSION: &str = "btext";
/// `format` of text tables.
pub const TEXT_FORMAT: &str = "bayleaf.text";
/// Current version of text tables.
pub const VERSION: u32 = 1;
/// Most keys one table holds.
pub const MAX_KEYS: usize = 16_384;
/// Longest key, in bytes.
pub const MAX_KEY: usize = 128;
/// Longest text, in bytes.
pub const MAX_TEXT: usize = 4096;
/// Most languages a project or a table has.
pub const MAX_LANGUAGES: usize = 64;
/// Longest language code, in bytes (`zh-Hant-TW` and the like fit).
pub const MAX_LANGUAGE: usize = 35;
/// Longest placeholder name, in bytes.
pub const MAX_PLACEHOLDER: usize = 64;

/// A text table: each key's text by language code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextTable {
    /// Each key's texts, by language code. A key may have no text yet in some languages, or in any.
    #[serde(default)]
    pub texts: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TableText {
    format: String,
    version: u32,
    #[serde(default)]
    texts: BTreeMap<String, BTreeMap<String, String>>,
}

/// Whether `key` may name a text: 1 to [`MAX_KEY`] bytes of ASCII letters, digits and `.`, `_`,
/// `-` and `/`, so it reads the same in a script, an interface and a spreadsheet.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
}

/// Whether `code` is a language code: a language of 2 or 3 letters, then any subtags of 1 to 8
/// letters or digits after a `-` (`en`, `pl`, `pt-BR`, `zh-Hant`), at most [`MAX_LANGUAGE`] bytes.
pub fn valid_language(code: &str) -> bool {
    let mut parts = code.split('-');
    let first = parts.next().unwrap_or_default();
    code.len() <= MAX_LANGUAGE
        && (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The language part of a code: `pt` of `pt-BR`.
pub fn primary(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

/// Checks a list of language codes: each valid, none twice (in any case), at most
/// [`MAX_LANGUAGES`].
pub fn check_languages(languages: &[String]) -> Result<(), String> {
    if languages.len() > MAX_LANGUAGES {
        return Err(format!("at most {MAX_LANGUAGES} languages"));
    }
    for (i, code) in languages.iter().enumerate() {
        if !valid_language(code) {
            return Err(format!("{code:?} is not a language code such as en, pl or pt-BR"));
        }
        if languages[..i].iter().any(|c| c.eq_ignore_ascii_case(code)) {
            return Err(format!("{code} is listed twice"));
        }
    }
    Ok(())
}

impl TextTable {
    /// Checks the keys, the language codes and the texts' sizes.
    pub fn validate(&self) -> Result<(), String> {
        if self.texts.len() > MAX_KEYS {
            return Err(format!("a text table holds at most {MAX_KEYS} keys"));
        }
        for (key, texts) in &self.texts {
            if !valid_key(key) {
                return Err(format!("{key:?} is not a key: 1 to {MAX_KEY} bytes of letters, digits and . _ - /"));
            }
            let codes: Vec<String> = texts.keys().cloned().collect();
            check_languages(&codes).map_err(|e| format!("{key}: {e}"))?;
            if let Some((code, _)) = texts.iter().find(|(_, t)| t.len() > MAX_TEXT) {
                return Err(format!("{key}: its {code} text is longer than {MAX_TEXT} bytes"));
            }
        }
        Ok(())
    }

    /// Every language some key has a text in, each once, in code order.
    pub fn languages(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for code in self.texts.values().flat_map(BTreeMap::keys) {
            if !out.iter().any(|c| c.eq_ignore_ascii_case(code)) {
                out.push(code.clone());
            }
        }
        out.sort();
        out
    }

    /// The text of `key` in exactly `language` (any case), if it has one.
    pub fn get(&self, key: &str, language: &str) -> Option<&str> {
        self.texts.get(key)?.iter().find(|(code, _)| code.eq_ignore_ascii_case(language)).map(|(_, t)| t.as_str())
    }

    /// Sets the text of `key` in `language` (written as `language` is), adding the key when it is
    /// new; an empty text removes that language's text and keeps the key.
    pub fn set(&mut self, key: &str, language: &str, text: &str) {
        let texts = self.texts.entry(key.to_owned()).or_default();
        texts.retain(|code, _| !code.eq_ignore_ascii_case(language));
        if !text.is_empty() {
            texts.insert(language.to_owned(), text.to_owned());
        }
    }

    pub fn to_text(&self) -> String {
        let file = TableText { format: TEXT_FORMAT.to_owned(), version: VERSION, texts: self.texts.clone() };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: TableText = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != TEXT_FORMAT {
            return Err(SceneError::Format(format!("not a text table (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported text table version {}", file.version)));
        }
        let table = Self { texts: file.texts };
        table.validate().map_err(SceneError::Format)?;
        Ok(table)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        Self::from_text(&crate::data::read_limited(path)?)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        crate::data::write_replacing(path, &self.to_text())
    }
}

/// `template` with each `{name}` put in by `value` (a name it has no value for stays as written);
/// `{{` and `}}` are a brace.
pub fn fill(template: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if rest[at..].starts_with("{{") || rest[at..].starts_with("}}") {
            out.push_str(&rest[at..=at]);
            rest = &after[1..];
            continue;
        }
        if rest[at..].starts_with('{')
            && let Some(end) = after.find('}')
            && (1..=MAX_PLACEHOLDER).contains(&end)
            && !after[..end].contains(['{', '}'])
            && let Some(filled) = value(&after[..end])
        {
            out.push_str(&filled);
            rest = &after[end + 1..];
            continue;
        }
        out.push_str(&rest[at..=at]);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The placeholder names `template` holds, each once, in order.
pub fn placeholders(template: &str) -> Vec<String> {
    let names = std::cell::RefCell::new(Vec::<String>::new());
    fill(template, &|name| {
        let mut names = names.borrow_mut();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
        None
    });
    names.into_inner()
}

/// The language a game starts in: `saved` (the player's earlier choice) when the project offers it,
/// else the system's language (`system`, such as `pl-PL`) or one of its family (`pl`), else the
/// default. Codes compare in any case; the project's own spelling is returned.
pub fn choose_language(languages: &[String], default: &str, saved: Option<&str>, system: Option<&str>) -> String {
    let offered = |code: &str| languages.iter().find(|l| l.eq_ignore_ascii_case(code)).cloned();
    if let Some(chosen) = saved.and_then(offered) {
        return chosen;
    }
    if let Some(system) = system.map(|s| s.replace('_', "-")) {
        // `pl_PL.UTF-8` on some systems.
        let system = system.split('.').next().unwrap_or_default();
        if let Some(chosen) = offered(system) {
            return chosen;
        }
        if let Some(chosen) = languages.iter().find(|l| primary(l).eq_ignore_ascii_case(primary(system))) {
            return chosen.clone();
        }
    }
    offered(default).or_else(|| languages.first().cloned()).unwrap_or_else(|| default.to_owned())
}

/// Every table of a game, read together: what interfaces and scripts look keys up in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameTexts {
    /// Each key's texts by language code, from whichever table holds it first.
    texts: HashMap<String, BTreeMap<String, String>>,
    /// The project's languages, as Project Settings lists them.
    pub languages: Vec<String>,
    /// The language a key without text in the player's language falls back to.
    pub default_language: String,
}

impl GameTexts {
    pub fn new(languages: Vec<String>, default_language: String) -> Self {
        Self { texts: HashMap::new(), languages, default_language }
    }

    /// Adds a table's keys; a key another table already gave keeps that table's texts, and is
    /// returned, so the clash can be reported.
    pub fn add(&mut self, table: &TextTable) -> Vec<String> {
        let mut clashes = Vec::new();
        for (key, texts) in &table.texts {
            if self.texts.contains_key(key) {
                clashes.push(key.clone());
            } else {
                self.texts.insert(key.clone(), texts.clone());
            }
        }
        clashes
    }

    /// How many keys there are.
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// Whether some table holds `key`.
    pub fn has(&self, key: &str) -> bool {
        self.texts.contains_key(key)
    }

    /// The text of `key` in `language`, else in the default language; `None` when neither has one.
    pub fn get(&self, key: &str, language: &str) -> Option<&str> {
        let texts = self.texts.get(key)?;
        let find = |code: &str| texts.iter().find(|(c, t)| c.eq_ignore_ascii_case(code) && !t.is_empty()).map(|(_, t)| t.as_str());
        find(language).or_else(|| find(&self.default_language))
    }

    /// What a player sees for `key` in `language`: [`get`](Self::get), else the key itself.
    pub fn text(&self, key: &str, language: &str) -> String {
        self.get(key, language).unwrap_or(key).to_owned()
    }

    /// The project's spelling of `code` when it is one of its languages.
    pub fn offered(&self, code: &str) -> Option<&str> {
        self.languages.iter().find(|l| l.eq_ignore_ascii_case(code)).map(String::as_str)
    }
}

/// A key without text in a language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Missing {
    pub language: String,
    pub key: String,
}

/// The keys of `table` that have no text in each of `languages`, by language, then key.
pub fn missing(table: &TextTable, languages: &[String]) -> Vec<Missing> {
    let mut out = Vec::new();
    for language in languages {
        for key in table.texts.keys() {
            if table.get(key, language).is_none_or(str::is_empty) {
                out.push(Missing { language: language.clone(), key: key.clone() });
            }
        }
    }
    out
}

/// A text table written for translators: a header (`key`, then each of `languages`) and a row per
/// key, separated by `separator` (`,` for CSV, which quotes cells as spreadsheets do, or a tab for
/// TSV, which writes a tab, a line break and a backslash in a cell as `\t`, `\n` and `\\`).
pub fn to_delimited(table: &TextTable, languages: &[String], separator: char) -> String {
    let cell = |text: &str| -> String {
        if separator == '\t' {
            text.replace('\\', "\\\\").replace('\t', "\\t").replace('\r', "\\r").replace('\n', "\\n")
        } else if text.contains([separator, '"', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ') {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text.to_owned()
        }
    };
    let row = |cells: Vec<String>| cells.join(&separator.to_string()) + "\r\n";
    let mut out = String::new();
    out.push_str(&row(std::iter::once("key".to_owned()).chain(languages.iter().map(|l| cell(l))).collect()));
    for key in table.texts.keys() {
        out.push_str(&row(std::iter::once(cell(key)).chain(languages.iter().map(|l| cell(table.get(key, l).unwrap_or_default()))).collect()));
    }
    out
}

/// Each row of a table for translators: its key and its cells.
pub type Rows = Vec<(String, Vec<String>)>;

/// A table for translators read back: the language columns, and each row's key and its cells (in
/// the columns' order). The first column is the key; the header names it `key` and the languages
/// after it. A UTF-8 byte order mark at the start is skipped; blank rows are left out.
pub fn from_delimited(text: &str, separator: char) -> Result<(Vec<String>, Rows), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rows = if separator == '\t' { tsv_rows(text)? } else { csv_rows(text, separator)? };
    let mut rows = rows.into_iter().filter(|r| r.iter().any(|c| !c.is_empty()));
    let header = rows.next().ok_or("the file is empty")?;
    if !header.first().is_some_and(|c| c.trim().eq_ignore_ascii_case("key")) {
        return Err("the first column's header must be key".to_owned());
    }
    let languages: Vec<String> = header[1..].iter().map(|c| c.trim().to_owned()).collect();
    check_languages(&languages).map_err(|e| format!("the header: {e}"))?;
    let mut out = Vec::new();
    for (line, row) in rows.enumerate() {
        let key = row.first().map(|k| k.trim().to_owned()).unwrap_or_default();
        if !valid_key(&key) {
            return Err(format!("row {}: {key:?} is not a key", line + 2));
        }
        if row.len() > languages.len() + 1 {
            return Err(format!("row {} ({key}) has more cells than the header has languages", line + 2));
        }
        let cells: Vec<String> = (0..languages.len()).map(|i| row.get(i + 1).cloned().unwrap_or_default()).collect();
        if cells.iter().any(|c| c.len() > MAX_TEXT) {
            return Err(format!("row {} ({key}) has a text longer than {MAX_TEXT} bytes", line + 2));
        }
        out.push((key, cells));
        if out.len() > MAX_KEYS {
            return Err(format!("more than {MAX_KEYS} rows"));
        }
    }
    Ok((languages, out))
}

/// Rows of CSV as RFC 4180 has them: quoted cells may hold the separator, quotes (doubled) and
/// line breaks; lines end in CRLF or LF.
fn csv_rows(text: &str, separator: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => quoted = true,
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == separator => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if quoted {
        return Err("a quoted cell is not closed".to_owned());
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// Rows of TSV: cells between tabs, with `\t`, `\n`, `\r` and `\\` for what a cell cannot hold.
fn tsv_rows(text: &str) -> Result<Vec<Vec<String>>, String> {
    let unescape = |cell: &str| -> Result<String, String> {
        let mut out = String::with_capacity(cell.len());
        let mut chars = cell.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                other => return Err(format!("\\{} is not an escape; write \\\\ for a backslash", other.map(String::from).unwrap_or_default())),
            }
        }
        Ok(out)
    };
    text.lines().map(|line| line.split('\t').map(unescape).collect()).collect()
}

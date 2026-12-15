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

/// A language's name in that language, for a language menu (`Polski` for `pl`): the code's own
/// entry, else its language part's; `None` for a language this table does not name.
pub fn own_name(code: &str) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("ar", "العربية"),
        ("bg", "Български"),
        ("ca", "Català"),
        ("cs", "Čeština"),
        ("da", "Dansk"),
        ("de", "Deutsch"),
        ("el", "Ελληνικά"),
        ("en", "English"),
        ("es", "Español"),
        ("et", "Eesti"),
        ("fi", "Suomi"),
        ("fr", "Français"),
        ("he", "עברית"),
        ("hi", "हिन्दी"),
        ("hr", "Hrvatski"),
        ("hu", "Magyar"),
        ("id", "Bahasa Indonesia"),
        ("it", "Italiano"),
        ("ja", "日本語"),
        ("ko", "한국어"),
        ("lt", "Lietuvių"),
        ("lv", "Latviešu"),
        ("nb", "Norsk bokmål"),
        ("nl", "Nederlands"),
        ("no", "Norsk"),
        ("pl", "Polski"),
        ("pt", "Português"),
        ("pt-br", "Português (Brasil)"),
        ("pt-pt", "Português (Portugal)"),
        ("ro", "Română"),
        ("ru", "Русский"),
        ("sk", "Slovenčina"),
        ("sl", "Slovenščina"),
        ("sr", "Српски"),
        ("sv", "Svenska"),
        ("th", "ไทย"),
        ("tr", "Türkçe"),
        ("uk", "Українська"),
        ("vi", "Tiếng Việt"),
        ("zh", "中文"),
        ("zh-hans", "简体中文"),
        ("zh-hant", "繁體中文"),
    ];
    let lower = code.to_ascii_lowercase();
    let find = |c: &str| NAMES.iter().find(|(k, _)| *k == c).map(|(_, name)| *name);
    find(&lower).or_else(|| script_of(&lower).and_then(|script| find(&format!("{}-{script}", primary(&lower))))).or_else(|| find(primary(&lower)))
}

/// Whether a language is read from right to left: Arabic, Hebrew, Persian, Urdu and the others
/// written in those scripts, by the code's script subtag when it has one (`az-Arab`, `ku-Latn`),
/// else by its language part.
pub fn right_to_left(code: &str) -> bool {
    const LANGUAGES: &[&str] = &["ar", "ckb", "dv", "fa", "he", "iw", "ks", "ps", "sd", "syr", "ug", "ur", "yi"];
    let lower = code.to_ascii_lowercase();
    match script_of(&lower) {
        Some(script) => matches!(script.as_str(), "arab" | "hebr" | "syrc" | "thaa" | "nkoo" | "adlm" | "rohg"),
        None => LANGUAGES.contains(&primary(&lower)),
    }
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

    /// Writes the file through a temporary one, so a failed write keeps the old file. A table
    /// larger than [`load`](Self::load) reads is refused, and the old file kept.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        let text = self.to_text();
        if text.len() as u64 > crate::data::MAX_FILE_BYTES {
            return Err(SceneError::Format(format!(
                "the text table would be larger than {} MiB, the most one is read; put some of its keys in another table",
                crate::data::MAX_FILE_BYTES >> 20
            )));
        }
        crate::data::write_replacing(path, &text)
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

/// The script a code is written in: its own script subtag (`Hant` of `zh-Hant-TW`), else the one
/// its region implies for Chinese (`zh-TW` is written in Traditional characters, `zh-CN` in
/// Simplified ones).
fn script_of(code: &str) -> Option<String> {
    let mut parts = code.split('-');
    let language = parts.next().unwrap_or_default();
    let subtags: Vec<&str> = parts.collect();
    if let Some(script) = subtags.iter().find(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic())) {
        return Some(script.to_ascii_lowercase());
    }
    if !language.eq_ignore_ascii_case("zh") {
        return None;
    }
    let region = subtags.iter().find(|s| s.len() == 2)?.to_ascii_uppercase();
    match region.as_str() {
        "TW" | "HK" | "MO" => Some("hant".to_owned()),
        "CN" | "SG" | "MY" => Some("hans".to_owned()),
        _ => None,
    }
}

/// The language a game starts in: `saved` (the player's earlier choice) when the project offers it,
/// else the system's language (`system`, such as `pl-PL`), a shorter form of it (`zh-Hant` of
/// `zh-Hant-TW`), one of its family in the same script (`zh-Hant` for `zh-TW`), or one of its family
/// (`pl`), else the default. Codes compare in any case; the project's own spelling is returned.
pub fn choose_language(languages: &[String], default: &str, saved: Option<&str>, system: Option<&str>) -> String {
    let offered = |code: &str| languages.iter().find(|l| l.eq_ignore_ascii_case(code)).cloned();
    if let Some(chosen) = saved.and_then(offered) {
        return chosen;
    }
    if let Some(system) = system.map(|s| s.replace('_', "-")) {
        // `pl_PL.UTF-8` on some systems.
        let system = system.split('.').next().unwrap_or_default();
        // The code, then shorter forms of it down to two subtags: `zh-Hant-TW`, `zh-Hant`.
        let mut code = system;
        loop {
            if let Some(chosen) = offered(code) {
                return chosen;
            }
            match code.rfind('-') {
                Some(at) if code[..at].contains('-') => code = &code[..at],
                _ => break,
            }
        }
        let family: Vec<&String> = languages.iter().filter(|l| primary(l).eq_ignore_ascii_case(primary(system))).collect();
        if let Some(script) = script_of(system)
            && let Some(chosen) = family.iter().find(|l| script_of(l).as_deref() == Some(script.as_str()))
        {
            return (*chosen).clone();
        }
        if let Some(chosen) = offered(primary(system)).or_else(|| family.first().map(|l| (*l).clone())) {
            return chosen;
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

    /// Every text written in `language`, one after another: the letters the language's font needs.
    pub fn written_in(&self, language: &str) -> String {
        let mut keys: Vec<&String> = self.texts.keys().collect();
        keys.sort();
        let mut all = String::new();
        for texts in keys.into_iter().filter_map(|k| self.texts.get(k)) {
            if let Some((_, text)) = texts.iter().find(|(code, _)| code.eq_ignore_ascii_case(language)) {
                all.push_str(text);
            }
        }
        all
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

    /// The text of counted text `key` for `count` in `language`, with `{count}` filled in: the key
    /// of the form the language uses for the count (`apples.few`, [`crate::plural`]), else its
    /// `other` form, else `key` itself; tried in `language`, then in the default language (with
    /// its own form for the count). `None` when neither has one.
    pub fn get_count(&self, key: &str, language: &str, count: i64) -> Option<String> {
        let in_language = |code: &str| {
            let form = crate::plural::form(code, count);
            [format!("{key}.{form}"), format!("{key}.other"), key.to_owned()].into_iter().find_map(|k| {
                let texts = self.texts.get(&k)?;
                texts.iter().find(|(c, t)| c.eq_ignore_ascii_case(code) && !t.is_empty()).map(|(_, t)| t.clone())
            })
        };
        let text = in_language(language).or_else(|| in_language(&self.default_language))?;
        let count = count.to_string();
        Some(fill(&text, &|name| (name == "count").then(|| count.clone())))
    }

    /// What a player sees for counted text `key`: [`get_count`](Self::get_count), else the key.
    pub fn text_count(&self, key: &str, language: &str, count: i64) -> String {
        self.get_count(key, language, count).unwrap_or_else(|| key.to_owned())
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

/// The keys of `table` that have no text in each of `languages`, by language, then key. A counted
/// text's form a language does not use (`apples.few` in English) is not missing in it.
pub fn missing(table: &TextTable, languages: &[String]) -> Vec<Missing> {
    let mut out = Vec::new();
    for language in languages {
        let forms = crate::plural::forms_of(language);
        for key in table.texts.keys() {
            if crate::plural::split(key).is_some_and(|(_, form)| !forms.contains(&form)) {
                continue;
            }
            if table.get(key, language).is_none_or(str::is_empty) {
                out.push(Missing { language: language.clone(), key: key.clone() });
            }
        }
    }
    out
}

/// A text table written for translators: a header (`key`, then each of `languages`) and a row per
/// key, separated by `separator` (`,` for CSV, which quotes cells as spreadsheets do, or a tab for
/// TSV, which writes a tab, a line break and a backslash in a cell as `\t`, `\n` and `\\`, and
/// quotes a cell holding a `"` as spreadsheets do).
pub fn to_delimited(table: &TextTable, languages: &[String], separator: char) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
    let cell = |text: &str| -> String {
        if separator == '\t' {
            let escaped = text.replace('\\', "\\\\").replace('\t', "\\t").replace('\r', "\\r").replace('\n', "\\n");
            if escaped.contains('"') { quoted(&escaped) } else { escaped }
        } else if text.contains([separator, '"', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ') {
            quoted(text)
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

/// Most cells a row of a table for translators holds: the key and one per language.
const MAX_CELLS: usize = MAX_LANGUAGES + 1;

/// A table for translators read back: the language columns, and each row's key and its cells (in
/// the columns' order). The first column is the key; the header names it `key` and the languages
/// after it. A UTF-8 byte order mark at the start is skipped; blank rows are left out.
pub fn from_delimited(text: &str, separator: char) -> Result<(Vec<String>, Rows), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut languages: Option<Vec<String>> = None;
    let mut out = Vec::new();
    delimited_rows(text, separator, |row| {
        let Some(languages) = &languages else {
            if !row.first().is_some_and(|c| c.trim().eq_ignore_ascii_case("key")) {
                return Err("the first column's header must be key".to_owned());
            }
            let header: Vec<String> = row[1..].iter().map(|c| c.trim().to_owned()).collect();
            check_languages(&header).map_err(|e| format!("the header: {e}"))?;
            languages = Some(header);
            return Ok(());
        };
        let number = out.len() + 2;
        let key = row.first().map(|k| k.trim().to_owned()).unwrap_or_default();
        if !valid_key(&key) {
            return Err(format!("row {number}: {key:?} is not a key"));
        }
        if row.len() > languages.len() + 1 {
            return Err(format!("row {number} ({key}) has more cells than the header has languages"));
        }
        let cells: Vec<String> = (0..languages.len()).map(|i| row.get(i + 1).cloned().unwrap_or_default()).collect();
        if cells.iter().any(|c| c.len() > MAX_TEXT) {
            return Err(format!("row {number} ({key}) has a text longer than {MAX_TEXT} bytes"));
        }
        out.push((key, cells));
        if out.len() > MAX_KEYS {
            return Err(format!("more than {MAX_KEYS} rows"));
        }
        Ok(())
    })?;
    let languages = languages.ok_or("the file is empty")?;
    Ok((languages, out))
}

/// Hands each row of a table for translators to `take`, one at a time, leaving blank rows out, and
/// stops at the first error: a row of more than [`MAX_CELLS`] cells, a quoted cell not closed, a
/// TSV escape that is not one, or what `take` refuses. Cells are as RFC 4180 has them: quoted cells
/// may hold the separator, quotes (doubled) and line breaks; lines end in CRLF, LF or CR. TSV cells
/// also write a tab, a line break and a backslash as `\t`, `\n`, `\r` and `\\`.
pub(crate) fn delimited_rows(text: &str, separator: char, mut take: impl FnMut(Vec<String>) -> Result<(), String>) -> Result<(), String> {
    let tsv = separator == '\t';
    let end_cell = |row: &mut Vec<String>, cell: &mut String| -> Result<(), String> {
        if row.len() >= MAX_CELLS {
            return Err(format!("a row has more than {MAX_CELLS} cells: a key and at most {MAX_LANGUAGES} languages"));
        }
        let text = std::mem::take(cell);
        row.push(if tsv { unescape(&text)? } else { text });
        Ok(())
    };
    let mut end_row = |row: &mut Vec<String>| -> Result<(), String> {
        let row = std::mem::take(row);
        if row.iter().any(|c| !c.is_empty()) { take(row) } else { Ok(()) }
    };
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at = 0;
    while let Some(c) = chars.next() {
        let here = at;
        at += c.len_utf8();
        // In TSV a cell is quoted only when its closing quote ends it, as a spreadsheet writes it; a
        // text that only starts with a quote (typed, or from an export that did not quote) is kept.
        if tsv && !quoted && c == '"' && cell.is_empty() {
            match quoted_tsv_cell(&text[here..]) {
                Some((inner, used)) => {
                    cell = inner;
                    let mut skipped = c.len_utf8();
                    while skipped < used {
                        let Some(next) = chars.next() else { break };
                        skipped += next.len_utf8();
                    }
                    at = here + used;
                }
                None => cell.push(c),
            }
            continue;
        }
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
                end_cell(&mut row, &mut cell)?;
                end_row(&mut row)?;
            }
            c if c == separator => end_cell(&mut row, &mut cell)?,
            c => cell.push(c),
        }
    }
    if quoted {
        return Err("a quoted cell is not closed".to_owned());
    }
    if !cell.is_empty() || !row.is_empty() {
        end_cell(&mut row, &mut cell)?;
        end_row(&mut row)?;
    }
    Ok(())
}

/// A quoted TSV cell at the start of `rest` (which starts with `"`): its text, with `""` as one
/// quote, and the bytes it takes up to and with its closing quote. `None` when no closing quote is
/// followed by a tab, a line end or the end of the text: then the cell is not quoted.
fn quoted_tsv_cell(rest: &str) -> Option<(String, usize)> {
    let mut inner = String::new();
    let mut chars = rest.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if c != '"' {
            inner.push(c);
            continue;
        }
        if chars.peek().is_some_and(|(_, n)| *n == '"') {
            chars.next();
            inner.push('"');
            continue;
        }
        return match chars.peek() {
            None | Some((_, '\t' | '\n' | '\r')) => Some((inner, i + 1)),
            Some(_) => None,
        };
    }
    None
}

/// A TSV cell with its `\t`, `\n`, `\r` and `\\` turned back into what they stand for.
fn unescape(cell: &str) -> Result<String, String> {
    if !cell.contains('\\') {
        return Ok(cell.to_owned());
    }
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
}

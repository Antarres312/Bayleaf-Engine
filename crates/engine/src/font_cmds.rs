//! Fonts of a project (`.ttf`, `.otf`), for agents and the editor: `asset.font.list` says what
//! each is and whether a game may carry it, `asset.font.rebuild` bakes a font's atlas now (it is
//! otherwise baked when text first draws with it) and `asset.font.covers` says which characters
//! of a text a font lacks. A font's atlas is kept in the project's `.build/fonts` folder; its
//! import settings (`asset.importSettings.set`) choose what is baked.

use std::path::{Path, PathBuf};

use bayleaf_render::assets::font;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Most fonts listed.
pub const MAX_FONTS: usize = 1000;
/// Longest text `asset.font.covers` checks, in characters.
const MAX_COVERS_TEXT: usize = 100_000;

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    vec![
        spec(
            "asset.font.list",
            "List Fonts",
            "none; returns {fonts: [{path, family, style, weight, italic, glyphs, embedding: installable | editable | previewAndPrint | restricted | bitmapOnly, allowed}], problems: [text]}: every font file (.ttf, .otf) of the open project (paths relative to the project folder); allowed is false when the font's maker does not let a game carry it",
            font_list,
        ),
        spec(
            "asset.font.rebuild",
            "Bake Font Atlas",
            "{path}: bakes the atlas of a font of the project now, as its import settings say, into the project's .build/fonts folder (it is otherwise baked when text first draws with it). Returns {path, atlas, glyphs, kerning, em, kind: distance | coverage, size}: atlas is the atlas file, relative to the project folder; em the pixels per em the glyphs were drawn at",
            font_rebuild,
        ),
        spec(
            "asset.font.covers",
            "Characters a Font Lacks",
            "{path, text}: which characters of text the font has no glyph for; returns {missing: [character]}, each once, spaces left out",
            font_covers,
        ),
    ]
}

/// Every font file of the project: full path and path relative to the project folder (with `/`).
/// Hidden and build folders, links to folders, and what the session may not read are skipped.
pub fn project_fonts(session: &Session) -> Vec<(PathBuf, String)> {
    let Some(base) = session.project_dir().map(Path::to_path_buf) else { return Vec::new() };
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
            let link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
            if bayleaf_core::files::is_dir(&path) {
                if !link {
                    pending.push(path);
                }
            } else if font::is_font(&path) && session.allowed(&path, Access::Read).is_ok() && out.len() < MAX_FONTS {
                let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                out.push((path, relative));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// What a font is, as `asset.font.list` gives it.
pub fn font_entry(relative: &str, info: &font::FontInfo) -> Value {
    json!({
        "path": relative,
        "family": info.family,
        "style": info.style,
        "weight": info.weight,
        "italic": info.italic,
        "glyphs": info.glyphs,
        "embedding": info.embedding,
        "allowed": info.embedding.allows_games(),
    })
}

fn font_list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if !params.is_null() && params.as_object().is_none_or(|o| !o.is_empty()) {
        return Err(CommandError::BadParams("asset.font.list takes no params".to_owned()));
    }
    let mut fonts = Vec::new();
    let mut problems = Vec::new();
    for (path, relative) in project_fonts(session) {
        match font::read_font(&path).and_then(|bytes| font::font_info(&bytes)) {
            Ok(info) => fonts.push(font_entry(&relative, &info)),
            Err(why) => problems.push(format!("{relative}: {why}")),
        }
    }
    Ok(json!({ "fonts": fonts, "problems": problems }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

/// A font file of the project, allowed to be read.
fn font_file(session: &Session, path: &Path) -> Result<PathBuf, CommandError> {
    let file = session.allowed(&session.script_dir().join(path), Access::Read)?;
    if !font::is_font(&file) {
        return Err(CommandError::BadParams(format!("{} is not a font: fonts are .ttf or .otf files", file.display())));
    }
    if !file.is_file() {
        return Err(CommandError::BadParams(format!("{} is not a file", file.display())));
    }
    Ok(file)
}

/// The project's folder for baked atlases.
pub fn cache_folder(session: &Session) -> PathBuf {
    session.script_dir().join(font::CACHE_FOLDER)
}

fn font_rebuild(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let file = font_file(session, &p.path)?;
    let base = session.script_dir();
    let cache = cache_folder(session);
    let (json_path, png_path) = font::atlas_paths(&file, &base, Some(&cache)).pop().ok_or_else(|| CommandError::Failed("no place for the atlas".to_owned()))?;
    let json_path = session.allowed(&json_path, Access::Write)?;
    let png_path = session.allowed(&png_path, Access::Write)?;
    let bytes = font::read_font(&file).map_err(CommandError::Failed)?;
    let settings = bayleaf_render::assets::import::ImportSettings::read_for(&file).map_err(CommandError::Failed)?.and_then(|s| s.font).unwrap_or_default();
    let atlas = font::bake(&bytes, &settings).map_err(|e| CommandError::Said(crate::msg!("{file}: {e}", file = file.display(), e = e)))?;
    let picture = atlas.png().map_err(CommandError::Failed)?;
    let failed = |what: &Path, e: std::io::Error| CommandError::Said(crate::msg!("cannot write {what}: {e}", what = what.display(), e = e));
    if let Some(folder) = json_path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(folder, e))?;
    }
    std::fs::write(&png_path, picture).map_err(|e| failed(&png_path, e))?;
    std::fs::write(&json_path, atlas.file.to_text()).map_err(|e| failed(&json_path, e))?;
    let relative = |path: &Path| path.strip_prefix(&base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    Ok(json!({
        "path": relative(&file),
        "atlas": relative(&json_path),
        "glyphs": atlas.file.glyphs.len(),
        "kerning": atlas.file.kerning.len(),
        "em": atlas.file.em,
        "kind": atlas.file.kind,
        "size": atlas.file.width,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CoversParams {
    path: PathBuf,
    text: String,
}

fn font_covers(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CoversParams = parse(params)?;
    if p.text.chars().count() > MAX_COVERS_TEXT {
        return Err(CommandError::BadParams(format!("text is at most {MAX_COVERS_TEXT} characters")));
    }
    let file = font_file(session, &p.path)?;
    let bytes = font::read_font(&file).map_err(CommandError::Failed)?;
    let missing = font::missing(&bytes, &p.text).map_err(|e| CommandError::Said(crate::msg!("{file}: {e}", file = file.display(), e = e)))?;
    Ok(json!({ "missing": missing.iter().map(char::to_string).collect::<Vec<_>>() }))
}

/// Puts each font's atlas beside it among a game's files (`packed`, paths relative to the project
/// with `/`): the one kept in the project's `.build/fonts` when it is up to date, else baked now
/// (and kept there).
pub(crate) fn pack_atlases(project: &Path, packed: &mut Vec<(String, Vec<u8>)>) -> Result<(), CommandError> {
    let cache = project.join(font::CACHE_FOLDER);
    let fonts: Vec<(String, Vec<u8>)> = packed.iter().filter(|(path, _)| font::is_font(Path::new(path))).cloned().collect();
    for (relative, bytes) in fonts {
        let full = project.join(&relative);
        let (atlas, _) = font::atlas_for(&full, &bytes, project, Some(&cache))
            .map_err(|e| CommandError::Said(crate::msg!("the atlas of {relative} cannot be baked: {e}", relative = relative, e = e)))?;
        let picture = atlas.png().map_err(CommandError::Failed)?;
        let json = format!("{relative}.{}", font::ATLAS_EXTENSION);
        packed.push((format!("{json}.png"), picture));
        packed.push((json, atlas.file.to_text().into_bytes()));
    }
    Ok(())
}

/// What the export check says of the project's fonts: those whose maker does not let a game carry
/// them, fonts Project Settings name that are not there, and languages with letters none of the
/// fonts that draw them has (the language's name and its game texts). Nothing when the project has
/// no fonts: its text draws in the built-in face.
pub(crate) fn export_findings(session: &Session) -> Vec<crate::export::Finding> {
    use crate::export::{Finding, Severity};
    let mut out = Vec::new();
    let mut readable: Vec<(String, Vec<u8>)> = Vec::new();
    for (path, relative) in project_fonts(session) {
        match font::read_font(&path).and_then(|bytes| font::font_info(&bytes).map(|info| (bytes, info))) {
            Ok((bytes, info)) => {
                if !info.embedding.allows_games() {
                    let message = format!(
                        "The maker of {relative} does not let a game carry it (its embedding permissions say {}); ship it only with the maker's leave, or pick another font.",
                        serde_json::to_value(info.embedding).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
                    );
                    out.push(Finding { severity: Severity::Warning, message, file: Some(relative.clone()), fix: None });
                }
                readable.push((relative, bytes));
            }
            Err(why) => out.push(Finding {
                severity: Severity::Warning,
                message: format!("{relative} does not read as a font: {why}"),
                file: Some(relative),
                fix: None,
            }),
        }
    }
    let settings = crate::project_cmds::settings_of(session).text;
    let named = std::iter::once(("font".to_owned(), settings.font.clone())).chain(settings.fonts.iter().map(|(code, f)| (format!("fonts.{code}"), f.clone())));
    for (field, path) in named.filter(|(_, path)| !path.is_empty()) {
        if !readable.iter().any(|(relative, _)| *relative == path) {
            let message = format!(
                "Project Settings > Game Text names {path} as a font ({field}), but the project has no such font; text draws in the built-in face instead."
            );
            out.push(Finding { severity: Severity::Warning, message, file: None, fix: None });
        }
    }
    if readable.is_empty() {
        return out;
    }
    let (texts, _) = crate::game_text::load_all(session);
    for language in &settings.languages {
        let mut letters = bayleaf_scene::text::own_name(language).unwrap_or_default().to_owned();
        letters.push_str(&texts.written_in(language));
        let chosen = settings.font_for(language);
        // The fonts the language draws in: its own (or the game's), else any of the project's.
        let fonts: Vec<&Vec<u8>> = readable.iter().filter(|(relative, _)| chosen.is_none_or(|c| c == relative)).map(|(_, bytes)| bytes).collect();
        let lacking: Vec<char> = {
            let mut seen = std::collections::HashSet::new();
            letters
                .chars()
                .filter(|c| c.is_alphabetic() && seen.insert(*c))
                .filter(|c| fonts.iter().all(|bytes| font::missing(bytes, &c.to_string()).is_ok_and(|m| !m.is_empty())))
                .collect()
        };
        if !fonts.is_empty() && !lacking.is_empty() {
            let shown: String = lacking.iter().take(12).collect();
            let more = if lacking.len() > 12 { format!(" and {} more", lacking.len() - 12) } else { String::new() };
            let message = format!(
                "No font that draws {language} has all its letters: {shown}{more} would not show. Choose a font for {language} in Project Settings > Game Text."
            );
            out.push(Finding { severity: Severity::Warning, message, file: None, fix: None });
        }
    }
    out
}

/// Project Settings > Game Text as last read, with the project file and when it changed then.
#[derive(Default)]
pub(crate) struct TextSettingsCache(std::sync::Mutex<Option<(PathBuf, Option<std::time::SystemTime>, crate::project_cmds::TextSettings)>>);

impl Session {
    /// Project Settings > Game Text (the game's languages and fonts), read again when the project
    /// file changes; the defaults outside a project.
    pub fn text_settings(&self) -> crate::project_cmds::TextSettings {
        let Some(file) = self.project_dir().and_then(crate::project_cmds::project_file_in) else { return Default::default() };
        let stamp = bayleaf_core::files::modified(&file);
        let Ok(mut kept) = self.text_settings.0.lock() else { return crate::project_cmds::settings_of(self).text };
        if let Some((read, when, settings)) = kept.as_ref()
            && *read == file
            && *when == stamp
        {
            return settings.clone();
        }
        let settings = crate::project_cmds::settings_of(self).text;
        *kept = Some((file, stamp, settings.clone()));
        settings
    }

    /// The font file the game's text draws in now, relative to the project: the one Project
    /// Settings give the language the game plays in (its default language outside play mode),
    /// else the game's font; `None` for the program's own.
    pub fn game_font(&self) -> Option<String> {
        let settings = self.text_settings();
        let language = self.game_text().map_or_else(|| settings.default_language.clone(), |t| t.language());
        settings.font_for(&language).map(str::to_owned)
    }
}

/// The face built into this program for Text Labels that name no font in pictures drawn without a
/// window (`scene.render`): its name and bytes, from craft-fonts when the build had
/// `CRAFT_FONTS_DIR` (see `build.rs`); `None` otherwise.
pub static BUILTIN_FACE: Option<(&str, &[u8])> = include!(concat!(env!("OUT_DIR"), "/builtin_face.rs"));

/// [`BUILTIN_FACE`] baked with the default settings, once for the program.
pub fn builtin_face() -> Option<bayleaf_render::assets::SharedFace> {
    static BAKED: std::sync::OnceLock<Option<bayleaf_render::assets::SharedFace>> = std::sync::OnceLock::new();
    BAKED
        .get_or_init(|| {
            let (_, bytes) = BUILTIN_FACE?;
            let atlas = font::bake(bytes, &bayleaf_render::assets::import::FontImport::default()).ok()?;
            let face = font::FontFace::new(std::sync::Arc::new(bytes.to_vec()), atlas).ok()?;
            Some(std::sync::Arc::new(std::sync::Mutex::new(face)))
        })
        .clone()
}

/// The game's text tables as the editor reads them outside play mode, with the project they are
/// of, the language they show in and when they were read.
#[derive(Default)]
pub(crate) struct EditorTextCache(std::sync::Mutex<Option<EditorText>>);

struct EditorText {
    project: PathBuf,
    language: String,
    read: bayleaf_core::time::Instant,
    text: bayleaf_script::SharedText,
}

/// Seconds the editor's copy of the game's text tables is kept before they are read again, so a
/// table changed outside the editor shows soon without reading them for every frame.
const EDITOR_TEXT_SECONDS: f64 = 1.0;

impl Session {
    /// The game's text outside play mode, in the project's default language: every text table,
    /// read again a second after the last reading or at once after a `text.*` or `asset.*`
    /// command. `None` outside a project.
    pub fn editor_game_text(&self) -> Option<bayleaf_script::SharedText> {
        let project = self.project_dir()?.to_path_buf();
        let language = self.text_settings().default_language;
        let Ok(mut kept) = self.editor_text.0.lock() else { return None };
        if let Some(held) = kept.as_ref()
            && held.project == project
            && held.language == language
            && held.read.elapsed().as_secs_f64() < EDITOR_TEXT_SECONDS
        {
            return Some(held.text.clone());
        }
        let (texts, _) = crate::game_text::load_all(self);
        let text: bayleaf_script::SharedText = std::sync::Arc::new(bayleaf_script::GameText::new(texts, language.clone()));
        *kept = Some(EditorText { project, language, read: bayleaf_core::time::Instant::now(), text: text.clone() });
        Some(text)
    }

    /// Reads the game's text tables again the next time the editor shows them.
    pub(crate) fn forget_editor_text(&self) {
        if let Ok(mut kept) = self.editor_text.0.lock() {
            *kept = None;
        }
    }
}

/// What `object`'s Text Label shows now: while the game plays, its game text key's text in the
/// language it plays in (else its own text), with `{name}` filled in from the game's values;
/// outside play mode its key's text in the project's default language where a text table gives
/// the key, else its own text as written, its key when it has none.
pub fn label_text(session: &Session, _object: bayleaf_core::StableId, label: &bayleaf_scene::components::TextLabel) -> String {
    let editing = if label.key.is_empty() || session.game_text().is_some() { None } else { session.editor_game_text() };
    let template = match (session.game_text(), editing) {
        (Some(text), _) if !label.key.is_empty() => text.text(&label.key),
        (None, Some(text)) if text.texts().has(&label.key) => text.text(&label.key),
        _ if label.text.is_empty() => return label.key.clone(),
        _ => label.text.clone(),
    };
    let Some(game) = session.game_state() else { return template };
    bayleaf_scene::text::fill(&template, &|name| {
        game.game.get(name).or_else(|| game.players.values().next().and_then(|p| p.get(name))).map(|v| crate::game_text::number_text(*v))
    })
}

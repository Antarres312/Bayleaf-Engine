//! The Game Text panel: the project's languages, and the open text table (`.btext`) as a grid of
//! its keys (rows) by the project's languages (columns). A key is renamed or removed on its row; a
//! text is typed into its cell and written when the cell loses focus (Escape keeps what was there).
//! A cell without a text says Missing (in words, not only by its mark), and the search and Only
//! Missing narrow the rows. Only the rows in view are drawn. Every change goes through the `text.*`
//! commands, and files for translators go out and come back as CSV or TSV through `text.export` and
//! `text.import`. Above the table, the pictures and sounds with a stand-in per language
//! (`text.file.*`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bayleaf_engine::project_cmds::TextSettings;
use bayleaf_engine::scene::text::{MAX_KEY, MAX_LANGUAGE, MAX_TEXT, TextTable};
use serde_json::json;

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Width of the key column and of each language's column.
const KEY_WIDTH: f32 = 180.0;
const CELL_WIDTH: f32 = 200.0;

/// A column of the grid: the key, a language's text, or the key's Remove button.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Column {
    Key,
    Text(String),
    Remove,
}

/// A cell of the grid, by its key and column.
type Slot = (String, Column);

/// Where a cell being typed into has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DraftState {
    /// It has the keyboard, or just lost it.
    Typing,
    /// Its change is being written.
    Sent,
    /// Writing it failed: the cell keeps what was typed until it is written or Escape drops it.
    Failed,
}

/// What a cell holds while it is typed into, and what it held when it took the keyboard; only a
/// change from that is written, so a change made elsewhere meanwhile is not written over.
struct Draft {
    /// The cell's field.
    id: egui::Id,
    base: String,
    text: String,
    state: DraftState,
    /// The cell was drawn this frame; one that was not (its row scrolled away, its column went)
    /// has left the keyboard, whatever the keyboard focus still says.
    drawn: bool,
}

/// Where asking before a key is removed has got to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// Remove was pressed: the confirm button takes the keyboard.
    Opened,
    /// The question shows.
    Shown,
}

/// A key asked about before it is removed, and its row among those shown.
struct Removing {
    key: String,
    index: usize,
    asking: Asking,
}

/// The keys the search and Only Missing leave, worked out again only when the table, the search,
/// Only Missing or the languages change; and how many texts are missing in all.
struct Shown {
    generation: u64,
    needle: String,
    only_missing: bool,
    languages: Vec<String>,
    keys: Vec<String>,
    gaps: usize,
}

impl Shown {
    fn work_out(table: &TextTable, generation: u64, needle: String, only_missing: bool, languages: &[String]) -> Self {
        let missing_in = |key: &str| languages.iter().filter(|l| table.get(key, l).is_none()).count();
        let gaps = table.texts.keys().map(|k| missing_in(k)).sum();
        let keys = table
            .texts
            .iter()
            .filter(|(key, texts)| {
                needle.is_empty() || key.to_lowercase().contains(&needle) || texts.values().any(|text| text.to_lowercase().contains(&needle))
            })
            .filter(|(key, _)| !only_missing || missing_in(key) > 0)
            .map(|(key, _)| key.clone())
            .collect();
        Self { generation, needle, only_missing, languages: languages.to_vec(), keys, gaps }
    }

    fn holds(&self, generation: u64, needle: &str, only_missing: bool, languages: &[String]) -> bool {
        self.generation == generation && self.needle == needle && self.only_missing == only_missing && self.languages == languages
    }
}

/// The panel's own state: the table open, as last read, and what is being typed.
#[derive(Default)]
pub(crate) struct GameTextView {
    /// The table open, as a full path.
    pub(crate) path: Option<PathBuf>,
    /// The project the panel belongs to; when another opens, the panel starts over.
    project: Option<PathBuf>,
    /// The table as last read, with the file's time then; read again when the file changes.
    read: Option<(Option<SystemTime>, Result<TextTable, String>)>,
    /// Counts the reads, so what is worked out from the table is worked out again after one.
    generation: u64,
    shown: Option<Shown>,
    search: String,
    only_missing: bool,
    new_key: String,
    new_language: String,
    /// A language's new name being typed in its column's menu.
    renaming_language: HashMap<String, String>,
    /// Cells being typed into, or whose text could not be written.
    drafts: HashMap<Slot, Draft>,
    /// The cell to give the keyboard focus to; its row is scrolled into view.
    focus: Option<Slot>,
    /// The New key field takes the keyboard when it is next drawn.
    focus_new_key: bool,
    /// The cell of the row at this place among those shown takes the keyboard (after its key went).
    follow: Option<(usize, Column)>,
    /// The cell of the grid that had the keyboard when last drawn, its row's place and its id.
    focused: Option<(String, Column, usize, egui::Id)>,
    /// A key asked about before it is removed.
    removing: Option<Removing>,
    /// The rows' area as last shown, in its own coordinates, to tell whether a row is in view.
    viewport: Option<egui::Rect>,
    /// How far the rows are scrolled sideways, so the column headings follow.
    offset_x: f32,
}

impl GameTextView {
    /// The panel with `path` open, in `project`.
    pub(crate) fn open(path: &Path, project: Option<&Path>) -> Self {
        Self { path: Some(path.to_path_buf()), project: project.map(Path::to_path_buf), ..Self::default() }
    }

    /// Reads the table again when the file changed since.
    fn refresh(&mut self, path: &Path) {
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if self.read.as_ref().is_none_or(|(at, _)| *at != time || time.is_none()) {
            self.read = Some((time, TextTable::load(path).map_err(|e| e.to_string())));
            self.generation += 1;
        }
    }

    /// Reads the table again at the next frame (after a command wrote it).
    pub(crate) fn stale(&mut self) {
        self.read = None;
    }

    /// Gives the keyboard to a cell asked for, keeps the focused cell's row in view, and notes
    /// which cell has the keyboard.
    fn focus_here(&mut self, response: &egui::Response, slot: &Slot, index: usize) {
        if self.focus.as_ref() == Some(slot) {
            response.request_focus();
            response.scroll_to_me(None);
            self.focus = None;
        } else if response.gained_focus() {
            // Tab into the row just past the edge brings it into view.
            response.scroll_to_me(None);
        }
        if response.has_focus() {
            self.focused = Some((slot.0.clone(), slot.1.clone(), index, response.id));
        }
    }

    /// A text was written, or writing it failed: the cell then keeps what was typed.
    fn settle(&mut self, slot: &Slot, written: bool) {
        if written {
            self.drafts.remove(slot);
        } else if let Some(draft) = self.drafts.get_mut(slot) {
            draft.state = DraftState::Failed;
        }
    }

    /// A key was renamed: what is typed on its row, the keyboard and the question follow it.
    fn renamed(&mut self, key: &str, to: &str) {
        let moved: Vec<(Slot, Draft)> = self.drafts.extract_if(|(k, _), _| k == key).collect();
        for ((_, column), draft) in moved {
            self.drafts.insert((to.to_owned(), column), draft);
        }
        if let Some((k, column, _, _)) = &self.focused
            && k == key
        {
            self.focus = Some((to.to_owned(), column.clone()));
        }
        if let Some(removing) = &mut self.removing
            && removing.key == key
        {
            to.clone_into(&mut removing.key);
        }
    }
}

/// What a click in the grid asks for, done after the grid is drawn.
enum Change {
    Text {
        key: String,
        language: String,
        text: String,
    },
    RenameKey {
        key: String,
        to: String,
    },
    RemoveKey {
        key: String,
        index: usize,
    },
    AddKey(String),
    AddLanguage(String),
    RenameLanguage {
        language: String,
        to: String,
    },
    RemoveLanguage(String),
    SetDefault(String),
    /// The game's font (no language), or a language's own.
    SetFont {
        language: Option<String>,
        font: String,
    },
    Export(char),
    Import,
    AddFile(String),
    StandIn {
        file: String,
        language: String,
        stand_in: String,
    },
    RemoveFile(String),
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let settings = bayleaf_engine::project_cmds::settings_of(&editor.session).text;
    let project = editor.session.project_dir().map(Path::to_path_buf);
    let mut view = std::mem::take(&mut editor.game_text_view);
    if view.project != project {
        // Another project: the table open was the other one's, and so was what was typed.
        view = GameTextView { project, ..GameTextView::default() };
    }
    let in_project = view.project.is_some();
    let mut changes = Vec::new();
    for draft in view.drafts.values_mut() {
        draft.drawn = false;
    }

    ui.add_space(4.0);
    languages(ui, t, &settings, in_project, &mut view, &mut changes);
    ui.add_space(theme::SECTION_GAP);
    if in_project {
        fonts(ui, t, &settings, &editor.project.font_files(), &mut changes);
        ui.add_space(theme::SECTION_GAP);
        let base = editor.session.script_dir();
        let choices = LanguageFileChoices { pictures: editor.project.image_files(), sounds: editor.project.sound_files() };
        files_per_language(ui, t, &base, &settings, &choices, &mut changes);
        ui.add_space(theme::SECTION_GAP);
    }
    match view.path.clone() {
        Some(path) => table(editor, ui, t, &path, &settings, &mut view, &mut changes),
        None => crate::inspector::empty_state(ui, "No text table open", "Double-click a game text table (.btext) in the Project panel to edit it here."),
    }
    sweep(ui, &mut view, &mut changes);
    apply(editor, &settings, &mut view, changes);
    editor.game_text_view = view;
}

/// Cells that lost the keyboard: what was typed in them is written when it changed, unless Escape
/// left them.
fn sweep(ui: &egui::Ui, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let focused = ui.memory(egui::Memory::focused);
    let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
    view.drafts.retain(|(key, column), draft| {
        if draft.state != DraftState::Typing || (draft.drawn && focused == Some(draft.id)) {
            return true;
        }
        if focused == Some(draft.id) {
            // The field is gone: nothing takes what is typed now.
            ui.memory_mut(|m| m.surrender_focus(draft.id));
        }
        if escaped || draft.text == draft.base {
            return false;
        }
        match column {
            Column::Key => {
                let to = draft.text.trim();
                if to.is_empty() || to == key {
                    return false;
                }
                changes.push(Change::RenameKey { key: key.clone(), to: to.to_owned() });
            }
            Column::Text(language) => changes.push(Change::Text { key: key.clone(), language: language.clone(), text: draft.text.clone() }),
            Column::Remove => return false,
        }
        draft.state = DraftState::Sent;
        true
    });
}

/// Dispatches the changes asked for while drawing.
fn apply(editor: &mut Editor, settings: &TextSettings, view: &mut GameTextView, changes: Vec<Change>) {
    let path = view.path.clone();
    for change in changes {
        let wrote = match (change, path.as_deref()) {
            (Change::AddLanguage(code), _) => editor.dispatch("text.language.add", &json!({ "language": code }), None).inspect(|_| view.new_language.clear()),
            (Change::RenameLanguage { language, to }, _) => {
                editor.dispatch("text.language.rename", &json!({ "language": language, "to": to }), None).inspect(|_| {
                    view.renaming_language.remove(&language);
                })
            }
            (Change::RemoveLanguage(code), _) => editor.dispatch("text.language.remove", &json!({ "language": code }), None),
            (Change::SetDefault(code), _) => editor.dispatch("text.language.setDefault", &json!({ "language": code }), None),
            (Change::SetFont { language, font }, _) => {
                let params = match language {
                    Some(language) => json!({ "language": language, "font": font }),
                    None => json!({ "font": font }),
                };
                editor.dispatch("text.font.set", &params, None)
            }
            (Change::AddFile(file), _) => editor.dispatch("text.file.add", &json!({ "file": file }), None),
            (Change::StandIn { file, language, stand_in }, _) => {
                editor.dispatch("text.file.set", &json!({ "file": file, "language": language, "standIn": stand_in }), None)
            }
            (Change::RemoveFile(file), _) => editor.dispatch("text.file.remove", &json!({ "file": file }), None),
            (Change::Text { key, language, text }, Some(path)) => {
                let done = editor.dispatch("text.set", &json!({ "path": path, "key": key, "language": language, "text": text }), None);
                view.settle(&(key, Column::Text(language)), done.is_some());
                done
            }
            (Change::RenameKey { key, to }, Some(path)) => {
                let done = editor.dispatch("text.key.rename", &json!({ "path": path, "key": key, "to": to }), None);
                // A name that was refused goes: the key shows as it is, and the status bar says why.
                view.drafts.remove(&(key.clone(), Column::Key));
                if done.is_some() {
                    view.renamed(&key, &to);
                }
                done
            }
            (Change::RemoveKey { key, index }, Some(path)) => editor.dispatch("text.key.remove", &json!({ "path": path, "key": key }), None).inspect(|_| {
                view.drafts.retain(|(k, _), _| *k != key);
                // The row now in its place takes the keyboard.
                view.follow = Some((index, Column::Remove));
            }),
            (Change::AddKey(key), Some(path)) => editor.dispatch("text.key.add", &json!({ "path": path, "key": key }), None).inspect(|_| {
                view.new_key.clear();
                view.focus = settings.languages.first().map(|language| (key.clone(), Column::Text(language.clone())));
            }),
            (Change::Export(separator), Some(path)) => export(editor, path, separator),
            (Change::Import, Some(path)) => import(editor, path),
            (_, None) => None,
        };
        if wrote.is_some() {
            view.stale();
        }
    }
}

/// The fonts the game's text draws in: the game's own, and one for each language that needs a
/// face the game's lacks (a CJK face for Japanese, Korean or Chinese). A language's font also
/// writes its name in a language menu.
fn fonts(ui: &mut egui::Ui, t: &Tokens, settings: &TextSettings, files: &[String], changes: &mut Vec<Change>) {
    theme::headed(t, "Fonts").show(ui, |ui| {
        if files.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(tl("No font files (TTF, OTF) in the project folder: the game's text draws in the built-in face.")).color(t.text_muted),
                )
                .wrap(),
            );
            return;
        }
        let mut pick = |ui: &mut egui::Ui, salt: &str, label: &str, chosen: &str, none: &str, language: Option<&String>| {
            crate::value_editor::row(ui, t, label, |ui, label, width| {
                let shown = if chosen.is_empty() { tl(none).to_owned() } else { chosen.to_owned() };
                craft_ui::ComboBox::from_id_salt(("game font", salt))
                    .selected_text(shown)
                    .width(width)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(chosen.is_empty(), tl(none)).clicked() && !chosen.is_empty() {
                            changes.push(Change::SetFont { language: language.cloned(), font: String::new() });
                        }
                        for file in files {
                            if ui.selectable_label(chosen == file, file.as_str()).clicked() && chosen != file {
                                changes.push(Change::SetFont { language: language.cloned(), font: file.clone() });
                            }
                        }
                    })
                    .response
                    .labelled_by(label);
            });
        };
        pick(ui, "", "Game Font", &settings.font, "Built-in", None);
        for code in &settings.languages {
            let own = settings.fonts.get(code).map_or("", String::as_str);
            let label = bayleaf_engine::scene::text::own_name(code).map_or_else(|| code.clone(), |name| format!("{name} ({code})"));
            pick(ui, code, &label, own, "Same as the game's", Some(code));
        }
    });
}

/// The project's languages: each code, the default marked in words, and a field to add one.
fn languages(ui: &mut egui::Ui, t: &Tokens, settings: &TextSettings, in_project: bool, view: &mut GameTextView, changes: &mut Vec<Change>) {
    theme::headed(t, "Languages").show(ui, |ui| {
        if !in_project {
            ui.add(egui::Label::new(egui::RichText::new(tl("Open a project to choose the languages of its game text.")).color(t.text_muted)).wrap());
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for code in &settings.languages {
                let default = *code == settings.default_language;
                let shown = if default { tf("{language} (default)", &[("language", code)]) } else { code.clone() };
                let menu = ui.menu_button(shown.clone(), |ui| {
                    if ui
                        .add_enabled(!default, egui::Button::new(tl("Make Default")))
                        .on_hover_text(tl("Texts missing in another language show this language's text"))
                        .clicked()
                    {
                        changes.push(Change::SetDefault(code.clone()));
                        ui.close();
                    }
                    ui.horizontal(|ui| {
                        let typed = view.renaming_language.entry(code.clone()).or_insert_with(|| code.clone());
                        let label = ui.label(tl("Rename to"));
                        let field = ui.add_sized([96.0, ROW_HEIGHT], egui::TextEdit::singleline(typed).char_limit(MAX_LANGUAGE)).labelled_by(label.id);
                        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.button(tl("Rename")).clicked() || enter) && typed.trim() != code {
                            changes.push(Change::RenameLanguage { language: code.clone(), to: typed.trim().to_owned() });
                            ui.close();
                        }
                    });
                    if ui
                        .add_enabled(!default, egui::Button::new(tl("Remove Language")))
                        .on_hover_text(tl("The game stops offering it; the tables keep its texts"))
                        .on_disabled_hover_text(tl("Make another language the default first"))
                        .clicked()
                    {
                        changes.push(Change::RemoveLanguage(code.clone()));
                        ui.close();
                    }
                });
                let name = tf("{language}: language options", &[("language", &shown)]);
                ui.ctx().accesskit_node_builder(menu.response.id, |node| node.set_label(name));
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label(tl("New language"));
            let field = ui
                .add_sized([120.0, ROW_HEIGHT], egui::TextEdit::singleline(&mut view.new_language).hint_text("pt-BR").char_limit(MAX_LANGUAGE))
                .labelled_by(label.id)
                .on_hover_text(tl("A language code: two or three letters, then parts after a dash, such as en, pl or pt-BR"));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = view.new_language.trim().to_owned();
            if (ui.add_enabled(!typed.is_empty(), egui::Button::new(tl("Add Language"))).clicked() || enter) && !typed.is_empty() {
                changes.push(Change::AddLanguage(typed));
            }
        });
    });
}

/// Width of a stand-in's field.
const STAND_IN_WIDTH: f32 = 160.0;
/// Most rows of files per language shown at once; more scroll.
const FILE_ROWS: usize = 6;

/// The project's pictures and sounds, which files per language choose from.
struct LanguageFileChoices {
    pictures: Vec<String>,
    sounds: Vec<String>,
}

/// Pictures and sounds per language: each listed file with a field per language choosing its
/// stand-in among the project's files of its kind (a file dragged from the Project panel chooses
/// it too; a stand-in that is not there says so in words), Remove, and a field to list another.
fn files_per_language(ui: &mut egui::Ui, t: &Tokens, base: &Path, settings: &TextSettings, choices: &LanguageFileChoices, changes: &mut Vec<Change>) {
    let about = tl(
        "A picture or sound can have a stand-in for each language, which the game reads in its place while it plays in that language. A language without one reads the default language's, else the file itself.",
    );
    theme::headed(t, "Pictures and Sounds per Language").about(about).show(ui, |ui| {
        let files: Vec<(&String, &std::collections::BTreeMap<String, String>)> = settings.files.iter().collect();
        if files.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(tl("No files yet. Add a picture or sound below.")).color(t.text_muted)).wrap());
        } else {
            // The headings and the rows go sideways together; the rows scroll down on their own.
            egui::ScrollArea::horizontal().id_salt("files per language sideways").auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    heading(ui, tl("File"), KEY_WIDTH);
                    for language in &settings.languages {
                        let text =
                            if *language == settings.default_language { tf("{language} (default)", &[("language", language)]) } else { language.clone() };
                        heading(ui, &text, STAND_IN_WIDTH);
                    }
                });
                let step = ROW_HEIGHT + ui.spacing().item_spacing.y;
                egui::ScrollArea::vertical().id_salt("files per language").max_height(step * FILE_ROWS as f32).auto_shrink([true, true]).show_rows(
                    ui,
                    ROW_HEIGHT,
                    files.len(),
                    |ui, rows| {
                        let here = FileRows { t, base, settings, choices };
                        for (file, stand_ins) in files.iter().skip(rows.start).take(rows.len()) {
                            ui.horizontal(|ui| file_row(ui, &here, file, stand_ins, changes));
                        }
                    },
                );
            });
        }
        ui.horizontal(|ui| {
            ui.label(tl("Add File"));
            let both: Vec<String> = choices.pictures.iter().chain(&choices.sounds).filter(|f| !settings.files.contains_key(*f)).cloned().collect();
            let choice = crate::asset_picker::Choice { current: "", files: &both, none: None, no_files: "No other pictures or sounds in the project." };
            let (response, picked) = crate::asset_picker::pick(ui, "add file per language", &choice, |path| both.iter().any(|f| f == path), KEY_WIDTH);
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tl("Add File: a picture or sound of the project")));
            response.on_hover_text(tl("A picture or sound of the project to give stand-ins per language"));
            if let Some(file) = picked.filter(|f| !f.is_empty()) {
                changes.push(Change::AddFile(file));
            }
        });
    });
}

/// What every row of files per language is drawn from.
struct FileRows<'a> {
    t: &'a Tokens,
    /// The project folder, which the paths start from.
    base: &'a Path,
    settings: &'a TextSettings,
    choices: &'a LanguageFileChoices,
}

/// One file's row: its path, a stand-in's field per language, and Remove.
fn file_row(ui: &mut egui::Ui, here: &FileRows, file: &str, stand_ins: &std::collections::BTreeMap<String, String>, changes: &mut Vec<Change>) {
    let FileRows { t, base, settings, choices } = *here;
    ui.add_sized([KEY_WIDTH, ROW_HEIGHT], egui::Label::new(egui::RichText::new(file).strong()).truncate());
    let sound = bayleaf_engine::language_files::kind_of(file) == Some(bayleaf_engine::language_files::Kind::Sound);
    let kind = if sound { &choices.sounds } else { &choices.pictures };
    let offered: Vec<String> = kind.iter().filter(|f| *f != file).cloned().collect();
    for language in &settings.languages {
        let current = stand_ins.iter().find(|(code, _)| code.eq_ignore_ascii_case(language)).map(|(_, s)| s.as_str()).unwrap_or_default();
        let none = if *language == settings.default_language { "The file itself" } else { "As the default" };
        let choice = crate::asset_picker::Choice { current, files: &offered, none: Some(none), no_files: "No other files of its kind in the project." };
        let (response, picked) = crate::asset_picker::pick(ui, ("stand-in", file, language), &choice, |path| offered.iter().any(|f| f == path), STAND_IN_WIDTH);
        let gone = !current.is_empty() && !bayleaf_core::files::is_file(base.join(current));
        if gone {
            ui.painter().vline(response.rect.left() + 1.0, response.rect.y_range().shrink(3.0), egui::Stroke::new(2.0, t.warning));
        }
        let args = [("file", file), ("language", language.as_str())];
        let name = if gone { tf("{file} in {language}, not there", &args) } else { tf("{file} in {language}", &args) };
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
        if gone {
            response.on_hover_text(tl("This stand-in is not there: the game shows the file itself in this language"));
        }
        if let Some(stand_in) = picked.filter(|p| p != current) {
            changes.push(Change::StandIn { file: file.to_owned(), language: language.clone(), stand_in });
        }
    }
    let remove = ui.button(tl("Remove"));
    ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(tf("Remove the stand-ins of {file}", &[("file", file)])));
    if remove.on_hover_text(tl("The file is read as itself in every language")).clicked() {
        changes.push(Change::RemoveFile(file.to_owned()));
    }
}

/// The open table, or why it does not read.
fn table(editor: &Editor, ui: &mut egui::Ui, t: &Tokens, path: &Path, settings: &TextSettings, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let base = editor.session.script_dir();
    let relative = path.strip_prefix(&base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    view.refresh(path);
    // The table is lent out while the view changes, not copied.
    let Some((time, read)) = view.read.take() else { return };
    match &read {
        Ok(table) => texts(ui, t, &relative, table, settings, view, changes),
        Err(problem) => {
            ui.label(egui::RichText::new(&relative).strong());
            ui.add(egui::Label::new(egui::RichText::new(tf("This text table does not read: {problem}", &[("problem", problem)])).color(t.text)).wrap());
        }
    }
    view.read = Some((time, read));
}

/// The table: its file, the search, the grid, and a field to add a key.
fn texts(ui: &mut egui::Ui, t: &Tokens, relative: &str, table: &TextTable, settings: &TextSettings, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let languages = &settings.languages;
    let needle = view.search.trim().to_lowercase();
    let shown = match view.shown.take() {
        Some(shown) if shown.holds(view.generation, &needle, view.only_missing, languages) => shown,
        _ => Shown::work_out(table, view.generation, needle, view.only_missing, languages),
    };
    // A text that could not be written goes with its key.
    view.drafts.retain(|(key, _), draft| draft.state == DraftState::Typing || table.texts.contains_key(key));

    theme::headed(t, "Texts").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(relative).strong());
            let counts =
                format!("{} · {}", tn(table.texts.len() as u64, "{n} key", "{n} keys"), tn(shown.gaps as u64, "{n} text missing", "{n} texts missing"));
            let said = ui.label(egui::RichText::new(counts).color(t.text_muted));
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(tl("Search"));
            ui.add_sized([180.0, ROW_HEIGHT], egui::TextEdit::singleline(&mut view.search).hint_text(tl("Key or text"))).labelled_by(label.id);
            ui.checkbox(&mut view.only_missing, tl("Only Missing")).on_hover_text(tl("Show only keys with a text missing in a language"));
            ui.separator();
            if ui.button(tl("Export CSV")).on_hover_text(tl("Write the table for translators: a key column, then a column per language")).clicked() {
                changes.push(Change::Export(','));
            }
            if ui.button(tl("Export TSV")).on_hover_text(tl("As Export CSV, with tabs between the columns")).clicked() {
                changes.push(Change::Export('\t'));
            }
            if ui.button(tl("Import")).on_hover_text(tl("Read a CSV or TSV file back: its texts replace the table's, and empty cells change nothing")).clicked()
            {
                changes.push(Change::Import);
            }
        });
        if view.removing.as_ref().is_some_and(|r| !table.texts.contains_key(&r.key)) {
            view.removing = None;
        }
        if view.removing.is_some() {
            ui.add_space(theme::GAP);
            ask_remove(ui, t, view, changes);
        }
        ui.add_space(theme::GAP);
        // The rows take the room left above the New key field.
        let below = ROW_HEIGHT + theme::GAP * 2.0 + ui.spacing().item_spacing.y * 4.0;
        let height = (ui.available_height() - below).max(ROW_HEIGHT * 3.0);
        grid(ui, &Grid { t, table, languages, default: &settings.default_language, keys: &shown.keys }, height, view);
        ui.add_space(theme::GAP);
        ui.horizontal(|ui| {
            let label = ui.label(tl("New key"));
            let field = ui
                .add_sized([KEY_WIDTH, ROW_HEIGHT], egui::TextEdit::singleline(&mut view.new_key).hint_text("menu.start").char_limit(MAX_KEY))
                .labelled_by(label.id)
                .on_hover_text(tl("Letters, digits and . _ - /, such as menu.start"));
            if std::mem::take(&mut view.focus_new_key) {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = view.new_key.trim().to_owned();
            if (ui.add_enabled(!typed.is_empty(), egui::Button::new(tl("Add Key"))).clicked() || enter) && !typed.is_empty() {
                changes.push(Change::AddKey(typed));
            }
        });
    });
    view.shown = Some(shown);
}

/// Asks in place before a key is removed, as that cannot be undone: what goes, a button that
/// removes it, which takes the keyboard when the question opens, and Cancel; Escape there cancels
/// too, and Cancel gives the key's Remove button the keyboard back.
fn ask_remove(ui: &mut egui::Ui, t: &Tokens, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let Some(removing) = &mut view.removing else { return };
    let key = removing.key.clone();
    let question = tf("Remove the key {key} and its texts in every language? This cannot be undone.", &[("key", &key)]);
    ui.add(egui::Label::new(egui::RichText::new(question).color(t.text)).wrap());
    let (confirmed, cancelled) = ui
        .horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            let confirm = ui.add(egui::Button::new(egui::RichText::new(tl("Remove Key")).color(t.on_accent)).fill(t.accent));
            ui.ctx().accesskit_node_builder(confirm.id, |node| node.set_label(tf("Remove Key {key}, which cannot be undone", &[("key", &key)])));
            let cancel = ui.button(tl("Cancel"));
            ui.ctx().accesskit_node_builder(cancel.id, |node| node.set_label(tf("Cancel, keep the key {key}", &[("key", &key)])));
            if removing.asking == Asking::Opened {
                confirm.request_focus();
                removing.asking = Asking::Shown;
            }
            // Escape takes the keyboard from the question's buttons; it cancels only there.
            let escaped = (confirm.lost_focus() || cancel.lost_focus()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            (confirm.clicked(), cancel.clicked() || escaped)
        })
        .inner;
    if confirmed {
        changes.push(Change::RemoveKey { key, index: removing.index });
        view.removing = None;
    } else if cancelled {
        view.removing = None;
        view.focus = Some((key, Column::Remove));
    }
}

/// What every row of the grid is drawn from.
struct Grid<'a> {
    t: &'a Tokens,
    table: &'a TextTable,
    languages: &'a [String],
    default: &'a str,
    /// The keys shown, in the table's order.
    keys: &'a [String],
}

/// The keys the search and Only Missing leave, by language. Only the rows in view are drawn, and
/// one more on each side, so Tab and Shift+Tab reach the next row and bring it into view.
fn grid(ui: &mut egui::Ui, grid: &Grid, height: f32, view: &mut GameTextView) {
    if grid.table.texts.is_empty() {
        // The last key went while a row had the keyboard: the new key's name takes it, and nothing
        // is left to follow later.
        let had = view.focused.take().is_some_and(|(.., id)| ui.memory(|m| m.focused().is_none_or(|f| f == id)));
        if view.follow.take().is_some() || had {
            view.focus_new_key = true;
        }
        ui.add(egui::Label::new(egui::RichText::new(tl("No keys yet. Add one below.")).color(grid.t.text_muted)).wrap());
        return;
    }
    let keys = grid.keys;
    // A cell asked for whose row the search hides is not given the keyboard later, when the
    // search changes and the row shows.
    if view.focus.as_ref().is_some_and(|(key, _)| keys.binary_search(key).is_err()) {
        view.focus = None;
    }
    // A row that had the keyboard and is gone (removed, renamed elsewhere, or left the filter): the
    // row now in its place takes it, unless the keyboard went elsewhere meanwhile.
    if let Some((key, column, index, id)) = view.focused.take()
        && view.focus.is_none()
        && keys.binary_search(&key).is_err()
        && ui.memory(|m| m.focused().is_none_or(|f| f == id))
    {
        view.follow = Some((index, column));
    }
    if let Some((index, column)) = view.follow.take() {
        match keys.get(index.min(keys.len().saturating_sub(1))) {
            Some(key) => view.focus = Some((key.clone(), column)),
            None => view.focus_new_key = true,
        }
    }
    if keys.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(tl("No key matches.")).color(grid.t.text_muted)).wrap());
        return;
    }

    let gap = ui.spacing().item_spacing;
    let step = ROW_HEIGHT + gap.y;
    let remove_width = egui::WidgetText::from(tl("Remove")).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x
        + ui.spacing().button_padding.x * 2.0;
    let width = KEY_WIDTH + (CELL_WIDTH + gap.x) * grid.languages.len() as f32 + gap.x + remove_width;

    // The headings follow the rows sideways.
    egui::ScrollArea::horizontal()
        .id_salt("game text headings")
        .scroll_source(egui::scroll_area::ScrollSource::NONE)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(view.offset_x)
        .show(ui, |ui| {
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                heading(ui, tl("Key"), KEY_WIDTH);
                for language in grid.languages {
                    let text = if language == grid.default { tf("{language} (default)", &[("language", language)]) } else { language.clone() };
                    heading(ui, &text, CELL_WIDTH);
                }
            });
        });

    let mut area = egui::ScrollArea::both().id_salt("game text rows").max_height(height).auto_shrink([false, true]);
    // A row asked to take the keyboard is scrolled into view first.
    if let Some(index) = view.focus.as_ref().and_then(|(key, _)| keys.binary_search(key).ok()) {
        let top = index as f32 * step;
        if view.viewport.is_none_or(|seen| top < seen.top() || top + ROW_HEIGHT > seen.bottom()) {
            area = area.vertical_scroll_offset(top);
        }
    }
    let output = area.show_viewport(ui, |ui, viewport| {
        ui.set_width(width);
        ui.set_height((step * keys.len() as f32 - gap.y).max(0.0));
        let first = ((viewport.top() / step).floor().max(0.0) as usize).saturating_sub(1);
        let last = ((viewport.bottom() / step).ceil().max(0.0) as usize + 1).min(keys.len());
        let origin = ui.max_rect().left_top();
        let stripes = ui.painter().add(egui::Shape::Noop);
        let mut rows = Vec::new();
        for (index, key) in keys.iter().enumerate().take(last).skip(first) {
            let rect = egui::Rect::from_min_size(origin + egui::vec2(0.0, index as f32 * step), egui::vec2(width, ROW_HEIGHT));
            // Ids of their own, so a cell keeps the keyboard while something above the rows comes
            // or goes (the question before a key is removed).
            let id = egui::Id::unique(("game text row", key));
            let builder = egui::UiBuilder::new().max_rect(rect).scope_id(id).layout(egui::Layout::left_to_right(egui::Align::Center));
            ui.scope_builder(builder, |ui| row(ui, grid, index, key, view));
            rows.push(rect);
        }
        theme::stripes_from(ui, stripes, first, rows.into_iter(), ui.max_rect().x_range());
    });
    view.viewport = Some(egui::Rect::from_min_size(output.state.clamped_offset().to_pos2(), output.inner_rect.size()));
    if (output.state.clamped_offset().x - view.offset_x).abs() > f32::EPSILON {
        view.offset_x = output.state.clamped_offset().x;
        ui.ctx().request_repaint();
    }
}

/// A column's heading, as wide as its column.
fn heading(ui: &mut egui::Ui, text: &str, width: f32) {
    ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(egui::RichText::new(text).strong()).truncate());
    });
}

/// One key's row: its name (renamed when the field loses focus), a text per language (written when
/// its field loses focus; an empty one says Missing), and Remove, which asks first.
fn row(ui: &mut egui::Ui, grid: &Grid, index: usize, key: &str, view: &mut GameTextView) {
    let t = grid.t;
    let slot = (key.to_owned(), Column::Key);
    let field = cell(ui, view, &slot, key, MAX_KEY, KEY_WIDTH, None);
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tf("Key {key}", &[("key", key)])));
    view.focus_here(&field, &slot, index);
    for language in grid.languages {
        let slot = (key.to_owned(), Column::Text(language.clone()));
        let stored = grid.table.get(key, language);
        let failed = view.drafts.get(&slot).is_some_and(|d| d.state == DraftState::Failed);
        let hint = egui::RichText::new(tl("Missing")).italics().color(t.warning);
        let mut field = cell(ui, view, &slot, stored.unwrap_or_default(), MAX_TEXT, CELL_WIDTH, Some(hint));
        if stored.is_none() || failed {
            // A mark beside the word, so the gap shows in a glance down the column.
            let rect = field.rect;
            ui.painter().vline(rect.left() + 1.0, rect.y_range().shrink(3.0), egui::Stroke::new(2.0, if failed { t.error } else { t.warning }));
        }
        let args = [("key", key), ("language", language.as_str())];
        let name = match stored {
            _ if failed => tf("{key} in {language}, not written", &args),
            Some(_) => tf("{key} in {language}", &args),
            None => tf("{key} in {language}, missing", &args),
        };
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(name));
        if failed {
            field =
                field.on_hover_text(tl("Not written: the status bar says why. Leave the cell to try again, or press Escape in it to keep the text as it was"));
        }
        view.focus_here(&field, &slot, index);
    }
    let remove = ui.add_sized([ui.available_width(), ROW_HEIGHT], egui::Button::new(tl("Remove")));
    ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(tf("Remove key {key}", &[("key", key)])));
    let slot = (key.to_owned(), Column::Remove);
    view.focus_here(&remove, &slot, index);
    if remove.on_hover_text(tl("Removes the key and its texts in every language; asks first")).clicked() {
        view.removing = Some(Removing { key: key.to_owned(), index, asking: Asking::Opened });
    }
}

/// A cell's field: what is typed in it while it has the keyboard (or could not be written), else
/// `current`. It holds at most `limit` bytes, as the table counts them.
fn cell(ui: &mut egui::Ui, view: &mut GameTextView, slot: &Slot, current: &str, limit: usize, width: f32, hint: Option<egui::RichText>) -> egui::Response {
    let mut scratch = None;
    let response = {
        let text = match view.drafts.get_mut(slot) {
            Some(draft) => &mut draft.text,
            None => scratch.insert(current.to_owned()),
        };
        let mut buffer = Limited { text, bytes: limit };
        let mut field = egui::TextEdit::singleline(&mut buffer);
        if let Some(hint) = hint {
            field = field.hint_text(hint);
        }
        ui.add_sized([width, ROW_HEIGHT], field)
    };
    if response.has_focus() {
        match view.drafts.get_mut(slot) {
            Some(draft) => {
                draft.id = response.id;
                draft.drawn = true;
                if draft.state == DraftState::Failed {
                    draft.state = DraftState::Typing;
                }
            }
            None => {
                let draft = Draft { id: response.id, base: current.to_owned(), text: scratch.unwrap_or_default(), state: DraftState::Typing, drawn: true };
                view.drafts.insert(slot.clone(), draft);
            }
        }
    }
    response
}

/// A field's text, held to a number of bytes: the table's limits count bytes, and a field's own
/// limit counts characters, so a text in a script of several bytes a character could be typed
/// past what the table takes.
struct Limited<'a> {
    text: &'a mut String,
    bytes: usize,
}

impl egui::TextBuffer for Limited<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.text
    }

    fn insert_text(&mut self, text: &str, char_index: egui::text::CharIndex) -> usize {
        let room = self.bytes.saturating_sub(self.text.len());
        let fits = text.get(..text.floor_char_boundary(room)).unwrap_or_default();
        self.text.insert_text(fits, char_index)
    }

    fn delete_char_range(&mut self, char_range: std::ops::Range<egui::text::CharIndex>) {
        self.text.delete_char_range(char_range);
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Limited<'static>>()
    }
}

/// Writes the table for translators where the person chooses.
fn export(editor: &mut Editor, path: &Path, separator: char) -> Option<serde_json::Value> {
    let (extension, kind) = if separator == ',' { ("csv", "CSV") } else { ("tsv", "TSV") };
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "text".to_owned());
    let to = crate::dialog::FileDialog::new()
        .set_title(tl("Export the text table for translators"))
        .add_filter(kind, &[extension])
        .set_file_name(format!("{stem}.{extension}"))
        .save_file()?;
    let to = if to.extension().is_none() { to.with_extension(extension) } else { to };
    editor.dispatch("text.export", &json!({ "path": path, "to": to }), None);
    // Exporting leaves the table as it was.
    None
}

/// Reads a file back from translators into the table.
fn import(editor: &mut Editor, path: &Path) -> Option<serde_json::Value> {
    let from = crate::dialog::FileDialog::new().set_title(tl("Import translated texts")).add_filter(tl("CSV or TSV"), &["csv", "tsv"]).pick_file()?;
    editor.dispatch("text.import", &json!({ "path": path, "from": from }), None)
}

//! The Game Text panel: the project's languages, and the open text table (`.btext`) as a grid of
//! its keys (rows) by the project's languages (columns). A key is renamed or removed on its row; a
//! text is typed into its cell and written when the cell loses focus. A cell without a text says
//! Missing (in words, not only by its mark), and the search and Only Missing narrow the rows. Every
//! change goes through the `text.*` commands, and files for translators go out and come back as CSV
//! or TSV through `text.export` and `text.import`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bayleaf_engine::scene::text::{MAX_KEY, MAX_LANGUAGE, MAX_TEXT, TextTable};
use serde_json::json;

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Width of the key column and of each language's column.
const KEY_WIDTH: f32 = 180.0;
const CELL_WIDTH: f32 = 200.0;

/// The panel's own state: the table open, as last read, and what is being typed.
#[derive(Default)]
pub(crate) struct GameTextView {
    /// The table open, as a full path.
    pub(crate) path: Option<PathBuf>,
    /// The table as last read, with the file's time then; read again when the file changes.
    read: Option<(Option<SystemTime>, Result<TextTable, String>)>,
    search: String,
    only_missing: bool,
    new_key: String,
    new_language: String,
    /// A language's new name being typed in its column's menu.
    renaming_language: HashMap<String, String>,
    /// Cells being typed into, by key and language ("" for the key itself).
    drafts: HashMap<(String, String), String>,
    /// The cell to give the keyboard focus to when it is next drawn.
    focus: Option<(String, String)>,
}

impl GameTextView {
    /// The panel with `path` open.
    pub(crate) fn open(path: &Path) -> Self {
        Self { path: Some(path.to_path_buf()), ..Self::default() }
    }

    /// The table, read again when the file changed since.
    fn table(&mut self, path: &Path) -> Result<&TextTable, String> {
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if self.read.as_ref().is_none_or(|(at, _)| *at != time || time.is_none()) {
            self.read = Some((time, TextTable::load(path).map_err(|e| e.to_string())));
        }
        match &self.read {
            Some((_, Ok(table))) => Ok(table),
            Some((_, Err(problem))) => Err(problem.clone()),
            None => Err(String::new()),
        }
    }

    /// Reads the table again at the next frame (after a command wrote it).
    fn stale(&mut self) {
        self.read = None;
    }
}

/// What a click in the grid asks for, done after the grid is drawn.
enum Change {
    Text { key: String, language: String, text: String },
    RenameKey { key: String, to: String },
    RemoveKey(String),
    AddKey(String),
    AddLanguage(String),
    RenameLanguage { language: String, to: String },
    RemoveLanguage(String),
    SetDefault(String),
    Export(char),
    Import,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let settings = bayleaf_engine::project_cmds::settings_of(&editor.session).text;
    let in_project = editor.session.project_dir().is_some();
    let mut view = std::mem::take(&mut editor.game_text_view);
    let mut changes = Vec::new();

    egui::ScrollArea::vertical().id_salt("game text panel").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        languages(ui, t, &settings, in_project, &mut view, &mut changes);
        ui.add_space(theme::SECTION_GAP);
        match view.path.clone() {
            Some(path) => table(editor, ui, t, &path, &settings, &mut view, &mut changes),
            None => crate::inspector::empty_state(ui, "No text table open", "Double-click a game text table (.btext) in the Project panel to edit it here."),
        }
    });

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
            (Change::Text { key, language, text }, Some(path)) => {
                editor.dispatch("text.set", &json!({ "path": path, "key": key, "language": language, "text": text }), None)
            }
            (Change::RenameKey { key, to }, Some(path)) => editor.dispatch("text.key.rename", &json!({ "path": path, "key": key, "to": to }), None),
            (Change::RemoveKey(key), Some(path)) => editor.dispatch("text.key.remove", &json!({ "path": path, "key": key }), None),
            (Change::AddKey(key), Some(path)) => editor.dispatch("text.key.add", &json!({ "path": path, "key": key }), None).inspect(|_| {
                view.new_key.clear();
                view.focus = settings.languages.first().map(|language| (key.clone(), language.clone()));
            }),
            (Change::Export(separator), Some(path)) => export(editor, path, separator),
            (Change::Import, Some(path)) => import(editor, path),
            (_, None) => None,
        };
        if wrote.is_some() {
            view.stale();
        }
    }
    editor.game_text_view = view;
}

/// The project's languages: each code, the default marked in words, and a field to add one.
fn languages(
    ui: &mut egui::Ui,
    t: &Tokens,
    settings: &bayleaf_engine::project_cmds::TextSettings,
    in_project: bool,
    view: &mut GameTextView,
    changes: &mut Vec<Change>,
) {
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

/// The open table: its file, the search, the grid, and a field to add a key.
fn table(
    editor: &Editor,
    ui: &mut egui::Ui,
    t: &Tokens,
    path: &Path,
    settings: &bayleaf_engine::project_cmds::TextSettings,
    view: &mut GameTextView,
    changes: &mut Vec<Change>,
) {
    let base = editor.session.script_dir();
    let relative = path.strip_prefix(&base).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let table = match view.table(path) {
        Ok(table) => table.clone(),
        Err(problem) => {
            ui.label(egui::RichText::new(&relative).strong());
            ui.add(egui::Label::new(egui::RichText::new(tf("This text table does not read: {problem}", &[("problem", &problem)])).color(t.text)).wrap());
            return;
        }
    };
    let languages = &settings.languages;
    let missing_in = |key: &str| languages.iter().filter(|l| table.get(key, l).is_none()).count();
    let gaps: usize = table.texts.keys().map(|k| missing_in(k)).sum();

    theme::headed(t, "Texts").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&relative).strong());
            let counts = format!("{} · {}", tn(table.texts.len() as u64, "{n} key", "{n} keys"), tn(gaps as u64, "{n} text missing", "{n} texts missing"));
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
        ui.add_space(theme::GAP);
        grid(ui, t, &table, languages, &settings.default_language, view, changes);
        ui.add_space(theme::GAP);
        ui.horizontal(|ui| {
            let label = ui.label(tl("New key"));
            let field = ui
                .add_sized([KEY_WIDTH, ROW_HEIGHT], egui::TextEdit::singleline(&mut view.new_key).hint_text("menu.start").char_limit(MAX_KEY))
                .labelled_by(label.id)
                .on_hover_text(tl("Letters, digits and . _ - /, such as menu.start"));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = view.new_key.trim().to_owned();
            if (ui.add_enabled(!typed.is_empty(), egui::Button::new(tl("Add Key"))).clicked() || enter) && !typed.is_empty() {
                changes.push(Change::AddKey(typed));
            }
        });
    });
}

/// The keys the search and Only Missing leave, by language.
fn grid(ui: &mut egui::Ui, t: &Tokens, table: &TextTable, languages: &[String], default: &str, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let needle = view.search.trim().to_lowercase();
    let shown: Vec<&String> = table
        .texts
        .iter()
        .filter(|(key, texts)| needle.is_empty() || key.to_lowercase().contains(&needle) || texts.values().any(|text| text.to_lowercase().contains(&needle)))
        .filter(|(key, _)| !view.only_missing || languages.iter().any(|l| table.get(key, l).is_none()))
        .map(|(key, _)| key)
        .collect();
    if table.texts.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(tl("No keys yet. Add one below.")).color(t.text_muted)).wrap());
        return;
    }
    if shown.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(tl("No key matches.")).color(t.text_muted)).wrap());
        return;
    }
    egui::ScrollArea::horizontal().id_salt("game text grid").show(ui, |ui| {
        egui::Grid::new("game text grid").striped(true).spacing([theme::GAP, 2.0]).show(ui, |ui| {
            ui.label(egui::RichText::new(tl("Key")).strong());
            for language in languages {
                let heading = if language == default { tf("{language} (default)", &[("language", language)]) } else { language.clone() };
                ui.label(egui::RichText::new(heading).strong());
            }
            ui.label("");
            ui.end_row();
            for key in shown {
                ui.push_id(("game text row", key), |ui| key_cell(ui, key, view, changes));
                for language in languages {
                    ui.push_id(("game text cell", key, language), |ui| text_cell(ui, t, table, key, language, view, changes));
                }
                let remove = ui.small_button(tl("Remove"));
                ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(tf("Remove key {key}", &[("key", key)])));
                if remove.on_hover_text(tl("Removes the key and its texts in every language")).clicked() {
                    changes.push(Change::RemoveKey(key.clone()));
                }
                ui.end_row();
            }
        });
    });
}

/// A row's key, renamed when its field loses focus.
fn key_cell(ui: &mut egui::Ui, key: &str, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let slot = (key.to_owned(), String::new());
    let typed = view.drafts.entry(slot.clone()).or_insert_with(|| key.to_owned());
    let field = ui.add_sized([KEY_WIDTH, ROW_HEIGHT], egui::TextEdit::singleline(typed).char_limit(MAX_KEY));
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tf("Key {key}", &[("key", key)])));
    if field.lost_focus() {
        let to = typed.trim().to_owned();
        if !to.is_empty() && to != key {
            changes.push(Change::RenameKey { key: key.to_owned(), to });
        }
        view.drafts.remove(&slot);
    } else if !field.has_focus() {
        key.clone_into(typed);
    }
}

/// One text: written when its field loses focus; an empty one says Missing.
fn text_cell(ui: &mut egui::Ui, t: &Tokens, table: &TextTable, key: &str, language: &str, view: &mut GameTextView, changes: &mut Vec<Change>) {
    let stored = table.get(key, language);
    let slot = (key.to_owned(), language.to_owned());
    let typed = view.drafts.entry(slot.clone()).or_insert_with(|| stored.unwrap_or_default().to_owned());
    let field = egui::TextEdit::singleline(typed).char_limit(MAX_TEXT).hint_text(egui::RichText::new(tl("Missing")).italics().color(t.warning));
    let field = ui.add_sized([CELL_WIDTH, ROW_HEIGHT], field);
    if stored.is_none() {
        // A mark beside the word, so the gap shows in a glance down the column.
        let rect = field.rect;
        ui.painter().vline(rect.left() + 1.0, rect.y_range().shrink(3.0), egui::Stroke::new(2.0, t.warning));
    }
    let name = match stored {
        Some(_) => tf("{key} in {language}", &[("key", key), ("language", language)]),
        None => tf("{key} in {language}, missing", &[("key", key), ("language", language)]),
    };
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(name));
    if view.focus.as_ref() == Some(&slot) {
        field.request_focus();
        view.focus = None;
    }
    if field.lost_focus() {
        if typed.as_str() != stored.unwrap_or_default() {
            changes.push(Change::Text { key: key.to_owned(), language: language.to_owned(), text: typed.clone() });
        }
        view.drafts.remove(&slot);
    } else if !field.has_focus() {
        stored.unwrap_or_default().clone_into(typed);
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

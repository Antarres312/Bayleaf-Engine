//! The Game tab's Saves section: the project's save slots, newest first, with Save and Load while
//! the game plays and Delete at any time. Everything it does goes through the `save.slot.*`
//! commands; a slot is chosen from the list or typed, and every control is reached by keyboard.

use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme;

/// How often the list is read again from the project's files.
const REFRESH: std::time::Duration = std::time::Duration::from_secs(2);
/// Longest slot name and label the engine takes, in characters here (bytes there; the engine says
/// when a name in other letters is too long).
const MAX_NAME: usize = 64;
const MAX_LABEL: usize = 256;

#[derive(Default)]
pub(crate) struct Saves {
    /// The slot chosen in the list, or typed.
    name: String,
    /// The label a save is given.
    label: String,
    /// Whether a save keeps a small picture of the game.
    picture: bool,
    /// The slots as last listed, and when.
    listed: Option<(std::time::Instant, Vec<Slot>)>,
    /// What the last Save, Load or Delete did, read out when it changes.
    said: String,
}

struct Slot {
    name: String,
    label: String,
    shown: String,
    /// Why the file cannot be read, for a slot that cannot.
    problem: Option<String>,
}

#[derive(Clone, Copy)]
enum Action {
    Save,
    Load,
    Delete,
}

fn listed(editor: &mut Editor) -> Vec<Slot> {
    let Ok(result) = editor.registry.execute(&mut editor.session, "save.slot.list", &Value::Null) else { return Vec::new() };
    let text = |slot: &Value, key: &str| slot[key].as_str().unwrap_or_default().to_owned();
    result["slots"]
        .as_array()
        .map(|slots| {
            slots
                .iter()
                .map(|slot| Slot {
                    name: text(slot, "name"),
                    label: text(slot, "label"),
                    shown: text(slot, "shown"),
                    problem: slot["problem"].as_str().map(str::to_owned),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn show(saves: &mut Saves, editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    if saves.listed.as_ref().is_none_or(|(at, _)| at.elapsed() >= REFRESH) {
        saves.listed = Some((std::time::Instant::now(), listed(editor)));
    }
    let playing = editor.session.is_playing();
    let in_project = editor.session.project_dir().is_some();
    let mut action = None;
    theme::headed(t, "Saves").show(ui, |ui| {
        if !in_project {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(egui::RichText::new(tl("No project")).color(t.text_muted)));
                crate::hint::info(ui, tl("Saves"), tl("Save games are kept only in a project."));
            });
            return;
        }
        let slots = saves.listed.as_ref().map_or(&[][..], |(_, slots)| slots.as_slice());
        if slots.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(tl("No saves yet.")).color(t.text_muted)).wrap());
        }
        for slot in slots {
            let text = match (&slot.problem, slot.label.is_empty()) {
                (Some(problem), _) => tf("{name}, not read: {problem}", &[("name", &slot.name), ("problem", problem)]),
                (None, true) => tf("{name}, saved {time}", &[("name", &slot.name), ("time", &slot.shown)]),
                (None, false) => tf("{name}: {label}, saved {time}", &[("name", &slot.name), ("label", &slot.label), ("time", &slot.shown)]),
            };
            let chosen = saves.name == slot.name;
            let row = ui.add_sized([ui.available_width(), theme::ROW_HEIGHT - 4.0], egui::Button::selectable(chosen, text).truncate());
            if row.clicked() {
                saves.name.clone_from(&slot.name);
            }
        }
        ui.add_space(4.0);
        let width = ui.available_width();
        for (label, value, limit) in [(tl("Slot"), &mut saves.name, MAX_NAME), (tl("Label"), &mut saves.label, MAX_LABEL)] {
            ui.horizontal(|ui| {
                let shown = ui.add_sized([theme::LABEL_WIDTH.min(width * 0.4), theme::ROW_HEIGHT - 4.0], egui::Label::new(label));
                ui.add(egui::TextEdit::singleline(value).char_limit(limit).desired_width(ui.available_width())).labelled_by(shown.id);
            });
        }
        ui.checkbox(&mut saves.picture, tl("With Picture")).on_hover_text(tl("Keep a small picture of the game with the save"));
        let named = !saves.name.trim().is_empty();
        let exists = slots.iter().any(|s| s.name == saves.name);
        let readable = slots.iter().any(|s| s.name == saves.name && s.problem.is_none());
        ui.horizontal(|ui| {
            let save = ui
                .add_enabled(playing && named, egui::Button::new(tl("Save")))
                .on_hover_text(tl("Save the playing game to this slot, over a save of that name"));
            if save.clicked() {
                action = Some(Action::Save);
            }
            let load = ui.add_enabled(playing && readable, egui::Button::new(tl("Load"))).on_hover_text(tl("Load this save into the playing game"));
            if load.clicked() {
                action = Some(Action::Load);
            }
            let delete = ui.add_enabled(exists, egui::Button::new(tl("Delete"))).on_hover_text(tl("Delete this save's file"));
            if delete.clicked() {
                action = Some(Action::Delete);
            }
        });
        if !playing {
            ui.add(egui::Label::new(egui::RichText::new(tl("Save and Load work while the game plays.")).small().color(t.text_muted)).wrap());
        }
        if !saves.said.is_empty() {
            let said = ui.add(egui::Label::new(egui::RichText::new(&saves.said).color(t.text)).wrap());
            // Said by screen readers when it changes, wherever the focus is.
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
        }
    });
    if let Some(action) = action {
        perform(saves, editor, action);
    }
}

/// Runs the action's command on the chosen slot and says what came of it.
fn perform(saves: &mut Saves, editor: &mut Editor, action: Action) {
    let name = saves.name.clone();
    let (id, params) = match action {
        Action::Save => ("save.slot.save", json!({ "name": name, "label": saves.label, "picture": saves.picture })),
        Action::Load => ("save.slot.load", json!({ "name": name })),
        Action::Delete => ("save.slot.delete", json!({ "name": name })),
    };
    saves.said = match (editor.dispatch(id, &params, None), action) {
        (None, _) => editor.status.clone(),
        (Some(result), Action::Save) if result["pictureProblem"].is_string() => {
            tf("Saved {name}, without a picture: the console says why.", &[("name", &name)])
        }
        (Some(_), Action::Save) => tf("Saved {name}.", &[("name", &name)]),
        (Some(result), Action::Load) if result["problems"].as_array().is_some_and(|p| !p.is_empty()) => {
            tf("Loaded {name}; some of it could not be restored: the console says what.", &[("name", &name)])
        }
        (Some(_), Action::Load) => tf("Loaded {name}.", &[("name", &name)]),
        (Some(result), Action::Delete) if result["removed"] == true => tf("Deleted {name}.", &[("name", &name)]),
        (Some(_), Action::Delete) => tf("There was no save {name}.", &[("name", &name)]),
    };
    saves.listed = None;
}

//! A file picked from outside the project for a scene, graph or keyframe edit (an engine image
//! dragged onto a material's texture, a model from another folder): an exported game takes only
//! the project's files, so before the edit names it, the editor asks. Copy, the default, copies it
//! into the project (`project.files.bringIn`) and names the copy; Link Anyway names the file where
//! it is, which the export check then warns of; Esc drops the edit.

use std::path::Path;

use bayleaf_engine::Mutates;
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};

/// An edit held while the editor asks what to do with the outside file it names.
pub(crate) struct Offer {
    id: String,
    params: Value,
    merge_key: Option<String>,
    /// The outside file, a full path with `/`.
    path: String,
}

/// The first file `value` names outside the project folder `project` that is there, as a full
/// path with `/`. A full path into the project is not one: commands make it relative themselves.
fn outside_file(project: &Path, value: &Value) -> Option<String> {
    match value {
        Value::String(text) if bayleaf_engine::usages::can_be_named(text) => {
            let found = bayleaf_engine::uses::outside(project, text.clone(), text)?;
            (found.inside.is_none() && Path::new(&found.path).is_file()).then_some(found.path)
        }
        Value::Array(items) => items.iter().find_map(|item| outside_file(project, item)),
        Value::Object(map) => map.values().find_map(|item| outside_file(project, item)),
        _ => None,
    }
}

/// `value` with each string naming `path` (as [`outside_file`] reads names) naming `to` instead.
fn renamed(project: &Path, value: &Value, path: &str, to: &str) -> Value {
    match value {
        Value::String(text) if bayleaf_engine::uses::outside(project, text.clone(), text).is_some_and(|o| o.path == path) => json!(to),
        Value::Array(items) => Value::Array(items.iter().map(|item| renamed(project, item, path, to)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, item)| (key.clone(), renamed(project, item, path, to))).collect()),
        other => other.clone(),
    }
}

/// Holds `id` when it is an edit of the scene, a graph or a timeline that names a file outside the
/// open project, and asks about it; whether it was held. Play mode's edits are not kept, so they
/// are not held.
pub(crate) fn hold(editor: &mut Editor, id: &str, params: &Value, merge_key: Option<&str>) -> bool {
    if editor.outside_allowed || editor.session.is_playing() {
        return false;
    }
    let edits = editor.registry.get(id).is_some_and(|spec| matches!(spec.mutates, Mutates::Scene | Mutates::Graph | Mutates::Timeline));
    let Some(project) = editor.session.project_dir().map(Path::to_path_buf) else { return false };
    if !edits {
        return false;
    }
    let Some(path) = outside_file(&project, params) else { return false };
    if editor.outside_offer.is_none() {
        editor.outside_offer = Some(Offer { id: id.to_owned(), params: params.clone(), merge_key: merge_key.map(str::to_owned), path });
    }
    true
}

/// Runs a held edit as it was asked, the outside file named where it is.
fn run_held(editor: &mut Editor, offer: &Offer, params: &Value) {
    editor.outside_allowed = true;
    editor.dispatch(&offer.id, params, offer.merge_key.as_deref());
    editor.outside_allowed = false;
}

/// Asks about the held edit's outside file while there is one.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(offer) = editor.outside_offer.as_ref() else { return };
    let name = Path::new(&offer.path).file_name().map_or_else(|| offer.path.clone(), |n| n.to_string_lossy().into_owned());
    let title = tl("Copy the file into the project?");
    let key = format!("outside file {}", offer.path);
    let path = offer.path.clone();
    let (asked, closed) = crate::rebuild_view::dialog(ctx, &key, title, |ui, t, opened| {
        use crate::rebuild_view::{main_button, para, plain_button};
        para(ui, t.text, &tf("{file} is outside the project folder.", &[("file", &path)]));
        ui.add_space(crate::theme::GAP);
        para(
            ui,
            t.text_muted,
            &tf(
                "An exported game takes only the project's files, so it would not have {name}. Copy puts a copy in {folder} and names the copy; Link Anyway names the file where it is.",
                &[("name", &name), ("folder", bayleaf_engine::outside_files::IMPORTED_FOLDER)],
            ),
        );
        ui.add_space(crate::theme::GAP * 2.0);
        let mut asked = None;
        ui.horizontal(|ui| {
            if main_button(ui, t, tl("Copy"), opened).on_hover_text(tl("Copy the file into the project and name the copy")).clicked() {
                asked = Some(true);
            }
            if plain_button(ui, tl("Link Anyway")).on_hover_text(tl("Name the file where it is: the exported game will not have it")).clicked() {
                asked = Some(false);
            }
        });
        asked
    });
    let Some(answer) = asked else {
        // Esc, or a click outside the question: the edit is dropped.
        if closed {
            editor.outside_offer = None;
            editor.status = tl("Nothing changed: the file outside the project was not used").to_owned();
        }
        return;
    };
    let Some(offer) = editor.outside_offer.take() else { return };
    if !answer {
        let params = offer.params.clone();
        run_held(editor, &offer, &params);
        return;
    }
    let Some(result) = editor.dispatch(bayleaf_engine::outside_files::BRING_IN, &json!({ "path": offer.path }), None) else { return };
    let to = result["copied"].as_array().into_iter().flatten().find(|c| c["from"] == offer.path.as_str()).and_then(|c| c["to"].as_str()).map(str::to_owned);
    let Some(to) = to else { return };
    let Some(project) = editor.session.project_dir().map(Path::to_path_buf) else { return };
    let params = renamed(&project, &offer.params, &offer.path, &to);
    run_held(editor, &offer, &params);
    editor.status = tf("Copied {file} into the project", &[("file", &to)]);
}

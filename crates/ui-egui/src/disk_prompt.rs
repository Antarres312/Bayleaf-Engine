//! Files open in the editor that another program changed (an agent through `bayleaf-cli`, a
//! version control tool). About twice a second, and when the window gets the focus, the editor
//! asks `edit.changedOnDisk`. A document without unsaved changes is read again at once
//! (`edit.reloadFromDisk`), which the status bar and the console say; the selection stays where its
//! objects still are. One with unsaved changes is not: a question names the file and offers Keep
//! Mine (`edit.keepMine`: the next save writes over the file) or Reload from Disk (losing the
//! changes made here). Esc puts the question off; saving then asks again.
//!
//! The files saved with the scene are watched the same way: a Terrain's height map (read again
//! when it has no unsaved sculpting) and a file a plugin keeps until saving (always asked about).
//! A prefab waiting under another opened from it, like the scene under a prefab, is looked at again
//! after going back to it.
//!
//! A save the engine refuses because the file changed since it was opened or last saved
//! ([`bayleaf_engine::CommandError::ChangedOnDisk`]) is held, and the editor asks: Overwrite (the
//! save again with `force`), Reload from Disk, or Cancel. A scene or prefab save refused for a
//! height map or a kept file asks about that file.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};

/// Seconds between looks at the files.
const EVERY: f64 = 0.5;

/// The editor's watch over its open files.
#[derive(Default)]
pub(crate) struct DiskWatch {
    /// When to look next (the window's clock).
    pub(crate) next: f64,
    /// Whether the window had the focus last frame: getting it looks at once.
    focused: bool,
    /// A changed file with unsaved changes here, while the editor asks about it.
    asking: Option<Asked>,
    /// The changed files whose question was put off (Esc), by document and version: asked again
    /// only when the file changes once more.
    put_off: Vec<(Value, String)>,
    /// A save refused because its file changed, held while the editor asks.
    held_save: Option<HeldSave>,
    /// What the status bar said of the last reload, read out as it happens away from the person.
    pub(crate) said: Option<String>,
}

/// A changed file the editor asks about.
struct Asked {
    /// The document, as the `edit.*` commands name it: `{kind, id?}`.
    held: Value,
    file: String,
    version: String,
}

/// A save held while the editor asks whether to write over the changed file.
struct HeldSave {
    id: String,
    params: Value,
    held: Value,
    file: String,
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// `{kind, id?, depth?, path?}` of a changed document as `edit.changedOnDisk` lists it: a graph by
/// its id, a prefab waiting underneath by its depth, a height map or kept file by its path.
fn held_of(changed: &Value) -> Value {
    let mut held = json!({ "kind": changed["kind"] });
    if let Some(id) = changed.get("id") {
        held["id"] = id.clone();
    }
    if let Some(depth) = changed.get("depth") {
        held["depth"] = depth.clone();
    }
    if matches!(changed["kind"].as_str(), Some("terrain" | "pluginFile")) {
        held["path"] = changed["path"].clone();
    }
    held
}

/// Looks at the open files about twice a second, and when the window gets the focus. Not while
/// the game plays: play mode puts the scene back when it stops, and the files are looked at then.
pub(crate) fn poll(editor: &mut Editor, ctx: &egui::Context) {
    let (now, focused) = ctx.input(|i| (i.time, i.focused));
    let gained = focused && !editor.disk.focused;
    editor.disk.focused = focused;
    if editor.session.is_playing() || (now < editor.disk.next && !gained) {
        return;
    }
    editor.disk.next = now + EVERY;
    let Ok(result) = editor.registry.execute(&mut editor.session, "edit.changedOnDisk", &Value::Null) else { return };
    let changed = result["changed"].as_array().cloned().unwrap_or_default();
    // A question about a file no longer changed (saved, read again) is answered.
    if let Some(asked) = &editor.disk.asking
        && !changed.iter().any(|c| held_of(c) == asked.held)
    {
        editor.disk.asking = None;
    }
    editor.disk.put_off.retain(|(held, version)| changed.iter().any(|c| held_of(c) == *held && c["version"] == version.as_str()));
    for item in &changed {
        let held = held_of(item);
        let file = item["path"].as_str().map(|p| file_name(Path::new(p))).unwrap_or_default();
        if item["underneath"] == true {
            // The scene, or a prefab, under an open prefab is looked at again after going back.
            continue;
        }
        let version = item["version"].as_str().unwrap_or_default().to_owned();
        let put_off = editor.disk.put_off.iter().any(|(h, v)| *h == held && *v == version);
        if put_off {
            continue;
        }
        if item["dirty"] == false {
            // A file that does not read (a merge left conflicts in it) is tried again once it changes.
            if !reload_quietly(editor, &held, &file) {
                editor.disk.put_off.push((held, version));
            }
            continue;
        }
        if editor.disk.asking.is_none() {
            editor.disk.asking = Some(Asked { held, file, version });
        }
    }
}

/// Reads a document without unsaved changes again, saying so; whether it was read.
fn reload_quietly(editor: &mut Editor, held: &Value, file: &str) -> bool {
    let (said, read) = match editor.registry.execute(&mut editor.session, "edit.reloadFromDisk", held) {
        Ok(_) => (tf("{file} changed on disk and was reloaded", &[("file", file)]), true),
        Err(error) => (tf("{file} changed on disk and could not be reloaded: {error}", &[("file", file), ("error", &crate::i18n::failure(&error))]), false),
    };
    editor.status.clone_from(&said);
    editor.disk.said = Some(said);
    read
}

/// The document a save command writes, as the `edit.*` commands name it, and its file's name: for
/// the scene or a prefab whose own file did not change, the height map or kept file saved with it
/// that did.
fn saved_by(editor: &mut Editor, id: &str) -> Option<(Value, String)> {
    let own = own_file(editor, id)?;
    if matches!(id, "scene.save" | "scene.saveAs" | "prefab.save")
        && let Ok(result) = editor.registry.execute(&mut editor.session, "edit.changedOnDisk", &Value::Null)
    {
        let changed = result["changed"].as_array().cloned().unwrap_or_default();
        let own_changed = changed.iter().any(|c| held_of(c) == own.0 && c["underneath"] != true);
        let with_it = changed.iter().find(|c| matches!(c["kind"].as_str(), Some("terrain" | "pluginFile")) && c["dirty"] == true);
        if !own_changed && let Some(item) = with_it {
            return Some((held_of(item), item["path"].as_str().map(|p| file_name(Path::new(p))).unwrap_or_default()));
        }
    }
    Some(own)
}

/// The document a save command writes, by its own file.
fn own_file(editor: &Editor, id: &str) -> Option<(Value, String)> {
    let session = &editor.session;
    let (held, path): (Value, PathBuf) = match id {
        "scene.save" | "scene.saveAs" => (json!({ "kind": "scene" }), session.scene_path()?.to_path_buf()),
        "prefab.save" => (json!({ "kind": "prefab" }), PathBuf::from(session.open_prefabs().last()?)),
        "graph.save" => {
            let graph = session.graph()?;
            (json!({ "kind": "graph", "id": graph.id }), graph.path.clone()?)
        }
        "timeline.save" => (json!({ "kind": "timeline" }), session.timeline()?.path.clone()?),
        _ => return None,
    };
    Some((held, file_name(&path)))
}

/// Holds a save the engine refused because its file changed on disk, to ask about; whether it was
/// held.
pub(crate) fn hold_save(editor: &mut Editor, id: &str, params: &Value, error: &bayleaf_engine::CommandError) -> bool {
    if !matches!(error, bayleaf_engine::CommandError::ChangedOnDisk(_)) {
        return false;
    }
    let Some((held, file)) = saved_by(editor, id) else { return false };
    editor.disk.held_save = Some(HeldSave { id: id.to_owned(), params: params.clone(), held, file });
    true
}

/// Asks about a held save, else about a changed file with unsaved changes here.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    if editor.disk.held_save.is_some() {
        show_save(editor, ctx);
    } else if editor.disk.asking.is_some() {
        show_changed(editor, ctx);
    }
}

#[derive(Clone, Copy)]
enum SaveAnswer {
    Overwrite,
    Reload,
    Cancel,
}

fn show_save(editor: &mut Editor, ctx: &egui::Context) {
    let Some(held) = editor.disk.held_save.as_ref() else { return };
    let file = held.file.clone();
    let title = tf("{file} changed on disk", &[("file", &file)]);
    let key = format!("save over {file}");
    let (asked, closed) = crate::rebuild_view::dialog(ctx, &key, &title, |ui, t, opened| {
        use crate::rebuild_view::{para, plain_button};
        para(ui, t.text, &tf("Another program wrote {file} after it was opened or last saved here.", &[("file", &file)]));
        ui.add_space(crate::theme::GAP);
        para(
            ui,
            t.text_muted,
            tl("Overwrite replaces its changes with the ones made here. Reload from Disk reads the file again and loses the changes made here."),
        );
        ui.add_space(crate::theme::GAP * 2.0);
        let mut asked = None;
        ui.horizontal(|ui| {
            if plain_button(ui, tl("Overwrite")).on_hover_text(tl("Save, writing over the other program's changes")).clicked() {
                asked = Some(SaveAnswer::Overwrite);
            }
            if plain_button(ui, tl("Reload from Disk")).on_hover_text(tl("Read the file again, losing the changes made here")).clicked() {
                asked = Some(SaveAnswer::Reload);
            }
            // The keyboard starts on the answer that loses nothing.
            let cancel = plain_button(ui, tl("Cancel")).on_hover_text(tl("Do not save now"));
            if opened {
                cancel.request_focus();
            }
            if cancel.clicked() {
                asked = Some(SaveAnswer::Cancel);
            }
        });
        asked
    });
    let answer = match asked {
        Some(answer) => answer,
        None if closed => SaveAnswer::Cancel,
        None => return,
    };
    let Some(held) = editor.disk.held_save.take() else { return };
    match answer {
        SaveAnswer::Overwrite => {
            let mut params = if held.params.is_object() { held.params.clone() } else { json!({}) };
            params["force"] = json!(true);
            editor.dispatch(&held.id, &params, None);
        }
        SaveAnswer::Reload => reload_discarding(editor, &held.held, &held.file),
        SaveAnswer::Cancel => editor.status = tf("Not saved: {file} changed on disk", &[("file", &held.file)]),
    }
}

/// Reads a document again from its file, losing the changes made here.
fn reload_discarding(editor: &mut Editor, held: &Value, file: &str) {
    let mut params = held.clone();
    params["discard"] = json!(true);
    if editor.dispatch("edit.reloadFromDisk", &params, None).is_some() {
        editor.status = tf("{file} was reloaded from disk", &[("file", file)]);
    }
}

fn show_changed(editor: &mut Editor, ctx: &egui::Context) {
    let Some(asked) = editor.disk.asking.as_ref() else { return };
    let file = asked.file.clone();
    let title = tf("{file} changed on disk", &[("file", &file)]);
    let key = format!("changed {file} {}", asked.version);
    let (answer, closed) = crate::rebuild_view::dialog(ctx, &key, &title, |ui, t, opened| {
        use crate::rebuild_view::{main_button, para, plain_button};
        para(ui, t.text, &tf("Another program wrote {file} while it was open here, and it has changes here that are not saved.", &[("file", &file)]));
        ui.add_space(crate::theme::GAP);
        para(
            ui,
            t.text_muted,
            tl("Keep Mine keeps the changes made here, and the next save writes over the file. Reload from Disk reads the file again and loses them."),
        );
        ui.add_space(crate::theme::GAP * 2.0);
        let mut answer = None;
        ui.horizontal(|ui| {
            if main_button(ui, t, tl("Keep Mine"), opened).on_hover_text(tl("Keep the changes made here; the next save writes over the file")).clicked() {
                answer = Some(true);
            }
            if plain_button(ui, tl("Reload from Disk")).on_hover_text(tl("Read the file again, losing the changes made here")).clicked() {
                answer = Some(false);
            }
        });
        answer
    });
    let Some(asked) = (if answer.is_some() || closed { editor.disk.asking.take() } else { None }) else { return };
    match answer {
        Some(true) => {
            if editor.dispatch("edit.keepMine", &asked.held, None).is_some() {
                editor.status = tf("Kept the changes made here: saving writes over {file}", &[("file", &asked.file)]);
            }
        }
        Some(false) => reload_discarding(editor, &asked.held, &asked.file),
        // Esc: asked again when the file changes once more, and saving asks first.
        None => {
            editor.status = tf("{file} changed on disk: saving it asks first", &[("file", &asked.file)]);
            editor.disk.put_off.push((asked.held, asked.version));
        }
    }
}

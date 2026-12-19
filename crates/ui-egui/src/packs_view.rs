//! Packs in the editor: Project Settings > Packs (name them, choose what each builds on, check
//! them against what the scenes use), the file Inspector's Packs section and the Project panel's
//! pack filter and Packs menu. What each pack holds is read through `bayleaf_engine::packs` when
//! another project opens and after a `pack.*` command; every few seconds another thread looks
//! whether the project's files changed, and only then works it out again. Every change goes
//! through the `pack.*` commands.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use bayleaf_engine::packs::{BASE, Finding, Packs, Plan, Severity, SharedFiles};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

/// How often another thread looks whether the project's files changed, while the packs are shown.
const REFRESH: Duration = Duration::from_secs(3);

/// The project's packs, and what they hold or why that cannot be worked out.
type Read = Option<(Packs, Result<Plan, String>)>;

/// What a look on another thread found: the project's files, and the packs read again when those
/// changed.
struct Looked {
    stamp: u64,
    read: Option<Read>,
}

/// The open project's packs, what each holds and what the check found, as last read.
#[derive(Default)]
pub(crate) struct PackCache {
    /// When the project's files were last looked at; `None` reads them again at once.
    looked_at: Option<Instant>,
    project: Option<PathBuf>,
    /// The project's files (`packs::stamp`) when the packs were read.
    stamp: u64,
    pub(crate) packs: Packs,
    pub(crate) plan: Plan,
    /// Why what the packs hold could not be worked out; the packs still show.
    pub(crate) problem: Option<String>,
    /// What the pack check found, worked out when Project Settings shows it.
    findings: Option<Vec<Finding>>,
    /// A look running on another thread.
    looking: Option<Receiver<Looked>>,
    /// How often the packs were worked out, for the tests.
    #[cfg(test)]
    worked_out: usize,
}

impl PackCache {
    /// Reads them again the next time they are shown.
    pub(crate) fn forget(&mut self) {
        self.looked_at = None;
        self.findings = None;
        // What a look still running finds may be older than the change: it is not taken.
        self.looking = None;
    }

    /// The packs holding a file of the project (relative, with `/`): the base's name first.
    pub(crate) fn holding(&self, relative: &str) -> Vec<String> {
        if self.packs.list.is_empty() {
            return Vec::new();
        }
        self.plan.holding(relative).into_iter().map(str::to_owned).collect()
    }

    /// Whether the project names any pack.
    pub(crate) fn any(&self) -> bool {
        !self.packs.list.is_empty()
    }

    /// Takes what was read; the findings go, as they may no longer hold.
    fn take(&mut self, stamp: u64, read: Read) {
        let (packs, plan, problem) = match read {
            None => (Packs::default(), Plan::default(), None),
            Some((packs, Ok(plan))) => (packs, plan, None),
            Some((packs, Err(problem))) => (packs, Plan::default(), Some(problem)),
        };
        self.stamp = stamp;
        self.packs = packs;
        self.plan = plan;
        self.problem = problem;
        self.findings = None;
        #[cfg(test)]
        {
            self.worked_out += 1;
        }
    }
}

/// Reads the open project's packs at once when another project opened or after a change; else,
/// every few seconds, has another thread look whether the project's files changed and read them
/// again only then, so a big project is not read over and over while nothing changes.
pub(crate) fn refresh(editor: &mut Editor) {
    let project = editor.session.project_dir().map(Path::to_path_buf);
    let cache = &mut editor.packs;
    if cache.project != project || cache.looked_at.is_none() {
        if cache.project != project {
            // Nothing of the other project's stays, its check's findings least of all.
            *cache = PackCache { project: project.clone(), ..PackCache::default() };
        }
        let stamp = project.as_deref().map_or(0, bayleaf_engine::packs::stamp);
        cache.take(stamp, bayleaf_engine::packs::plan_of(&editor.session));
        cache.looking = None;
        cache.looked_at = Some(Instant::now());
        return;
    }
    if let Some(looking) = &cache.looking {
        match looking.try_recv() {
            Ok(Looked { stamp, read: Some(read) }) => cache.take(stamp, read),
            Ok(Looked { read: None, .. }) | Err(TryRecvError::Disconnected) => {}
            Err(TryRecvError::Empty) => return,
        }
        cache.looking = None;
        cache.looked_at = Some(Instant::now());
        return;
    }
    let Some(dir) = project else { return };
    if cache.looked_at.is_some_and(|at| at.elapsed() < REFRESH) {
        return;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let known = cache.stamp;
    let look = move || {
        let stamp = bayleaf_engine::packs::stamp(&dir);
        let read = (stamp != known).then(|| bayleaf_engine::packs::plan_in(&dir));
        // Nobody waits for it when the packs were read again meanwhile.
        sender.send(Looked { stamp, read }).ok();
    };
    match std::thread::Builder::new().name("pack look".to_owned()).spawn(look) {
        Ok(_) => cache.looking = Some(receiver),
        // No thread to look with: look again later.
        Err(_) => cache.looked_at = Some(Instant::now()),
    }
}

/// A change asked for by a pack panel: a command and its params, dispatched after drawing.
pub(crate) type Change = (&'static str, Value);

/// Dispatches the changes and reads the packs again. The Project panel's pack filter follows a
/// pack renamed here.
pub(crate) fn apply(editor: &mut Editor, changes: Vec<Change>) {
    if changes.is_empty() {
        return;
    }
    for (id, params) in changes {
        let done = editor.dispatch(id, &params, None).is_some();
        if done
            && id == "pack.rename"
            && let (Some(from), Some(to)) = (params["name"].as_str(), params["to"].as_str())
        {
            editor.project.pack_renamed(from, to);
        }
    }
    editor.packs.forget();
}

/// Project Settings > Packs: the packs, each with its name, what it holds, what it builds on and
/// a way to delete it; a field to add one; and what the check finds.
pub(crate) fn settings_section(editor: &mut Editor, ui: &mut egui::Ui, t: &theme::Tokens) -> Vec<Change> {
    refresh(editor);
    if editor.packs.findings.is_none() {
        editor.packs.findings = Some(bayleaf_engine::packs::check_of(&editor.session));
    }
    let cache = &editor.packs;
    let mut changes: Vec<Change> = Vec::new();
    theme::headed(t, "Packs")
        .about(tl("Group the game's files into packs it loads when a scene needs them. Tag a file with a pack in the Project panel or the Inspector: it brings the files it uses along, unless a pack it builds on already has them. The base pack holds what the start scene uses and every file no pack holds, and is always loaded."))
        .show(ui, |ui| {
            ui.add_space(theme::GAP);
            if let Some(problem) = &cache.problem {
                ui.add(egui::Label::new(egui::RichText::new(cannot_work_out(problem)).color(t.warning)).wrap());
            } else {
                let base_files = cache.plan.base.len() as u64;
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(tf("{base}: always loaded, {files}", &[("base", tl(BASE)), ("files", &files_count(base_files))])).color(t.text_muted));
                    version_field(ui, t, BASE, cache.packs.base_version, &mut changes);
                });
            }
            for pack in &cache.packs.list {
                ui.add_space(theme::GAP);
                pack_row(ui, t, cache, &pack.name, &mut changes);
            }
            ui.add_space(theme::GAP);
            new_pack_row(ui, &mut changes);
            if cache.packs.list.len() > 1 {
                ui.add_space(theme::GAP);
                shared_files_row(ui, t, cache, &mut changes);
            }
        });
    ui.add_space(theme::SECTION_GAP);
    if cache.any() {
        let findings = cache.findings.clone().unwrap_or_default();
        let names: Vec<String> = cache.packs.list.iter().map(|p| p.name.clone()).collect();
        let mut again = false;
        theme::headed(t, "Pack Check")
            .about(tl("Files a scene uses that none of its packs nor the base holds, and packs no scene uses. A file a script names only while playing is not seen here."))
            .show(ui, |ui| {
                ui.add_space(theme::GAP);
                if let Some(problem) = &cache.problem {
                    // The check cannot run either: it is not said that every scene finds its files.
                    ui.add(egui::Label::new(egui::RichText::new(cannot_work_out(problem)).color(t.warning)).wrap());
                } else if findings.is_empty() {
                    ui.label(tl("Every scene finds the files it uses."));
                }
                for (n, finding) in findings.iter().enumerate() {
                    finding_row(ui, t, n, finding, &names, &mut changes);
                }
                ui.add_space(theme::GAP);
                again = ui.button(tl("Check Again")).clicked();
            });
        if again {
            editor.packs.forget();
        }
    }
    changes
}

fn files_count(n: u64) -> String {
    crate::i18n::tn(n, "1 file", "{n} files")
}

/// Why what the packs hold is not shown.
fn cannot_work_out(problem: &str) -> String {
    tf("What the packs hold cannot be worked out: {problem}", &[("problem", problem)])
}

/// Where asking before a pack is deleted has got to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// Delete was pressed: the confirm button takes the keyboard.
    Opened,
    /// The question shows.
    Shown,
    /// Cancelled: Delete takes the keyboard back.
    Cancelled,
}

/// One pack: its name (typed changes count once the field is left; Escape keeps the old one), how
/// many files it holds, Delete (which asks first), and the packs it may build on.
fn pack_row(ui: &mut egui::Ui, t: &theme::Tokens, cache: &PackCache, name: &str, changes: &mut Vec<Change>) {
    let holds = cache.plan.pack(name).map_or(0, |p| p.holds.len()) as u64;
    let tagged = cache.packs.tagged(name).len() as u64;
    theme::section(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let ask = ui.make_persistent_id(("pack delete", name));
        let mut asking = ui.data(|d| d.get_temp::<Asking>(ask));
        ui.horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            let id = ui.make_persistent_id(("pack name", name));
            let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| name.to_owned());
            let width = (ui.available_width() - 90.0).clamp(60.0, 240.0);
            let response = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut text).char_limit(bayleaf_engine::packs::MAX_NAME));
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tf("Name of the pack {name}", &[("name", name)])));
            if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text.clone()));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
            // Escape leaves the field too, but keeps the old name.
            let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if response.lost_focus() && !escaped && text.trim() != name && !text.trim().is_empty() {
                changes.push(("pack.rename", json!({ "name": name, "to": text.trim() })));
            }
            let delete = ui.button(tl("Delete")).on_hover_text(tl("Remove the pack: its files lose its tag and stay in the project"));
            ui.ctx().accesskit_node_builder(delete.id, |node| node.set_label(tf("Delete the pack {name}", &[("name", name)])));
            if asking == Some(Asking::Cancelled) {
                delete.request_focus();
                asking = None;
            }
            if delete.clicked() {
                asking = Some(Asking::Opened);
            }
        });
        if matches!(asking, Some(Asking::Opened | Asking::Shown)) {
            asking = ask_delete(ui, t, name, tagged, asking == Some(Asking::Opened), changes);
        }
        ui.data_mut(|d| match asking {
            Some(asking) => {
                d.insert_temp(ask, asking);
            }
            None => d.remove::<Asking>(ask),
        });
        let held = if cache.problem.is_some() {
            tf("{files} tagged", &[("files", &files_count(tagged))])
        } else {
            tf("{files} tagged, {held} held", &[("files", &files_count(tagged)), ("held", &files_count(holds))])
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(held).small().color(t.text_muted));
            version_field(ui, t, name, cache.packs.version_of(name), changes);
        });
        let others: Vec<&str> = cache.packs.list.iter().map(|p| p.name.as_str()).filter(|n| *n != name).collect();
        if !others.is_empty() {
            let below = cache.packs.find(name).map(|p| p.builds_on.clone()).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tl("Builds on")).color(t.text_muted));
                for other in others {
                    let mut on = below.iter().any(|b| b == other);
                    let response = ui.checkbox(&mut on, other);
                    // The name starts with the pack shown beside the box.
                    let spoken = tf("{other}, a pack {pack} builds on", &[("pack", name), ("other", other)]);
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(spoken));
                    if response.changed() {
                        let mut list: Vec<String> = below.iter().filter(|b| *b != other).cloned().collect();
                        if on {
                            list.push(other.to_owned());
                        }
                        changes.push(("pack.buildsOn", json!({ "name": name, "packs": list })));
                    }
                }
            });
        }
    });
}

/// A pack's version: a number from 1 the game checks a pack against, to be raised when a changed pack
/// ships again. A drag counts once it ends, typing once the field is left.
fn version_field(ui: &mut egui::Ui, t: &theme::Tokens, name: &str, version: u32, changes: &mut Vec<Change>) {
    let id = ui.make_persistent_id(("pack version", name));
    let mut value = ui.data(|d| d.get_temp::<u32>(id)).unwrap_or(version);
    ui.label(egui::RichText::new(tl("Version")).small().color(t.text_muted));
    let response = ui.add(egui::DragValue::new(&mut value).range(bayleaf_engine::packs::FIRST_VERSION..=bayleaf_engine::packs::MAX_VERSION).speed(1.0));
    let spoken = tf("Version of the pack {name}, which the game checks a pack against: raise it when the changed pack ships again", &[("name", name)]);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(spoken));
    let settled = response.drag_stopped() || (response.changed() && !response.dragged());
    if settled && value != version {
        changes.push(("pack.version", json!({ "name": name, "version": value })));
    }
    if response.dragged() || response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, value));
    } else {
        ui.data_mut(|d| d.remove::<u32>(id));
    }
}

/// Where a file goes that two packs hold and neither builds on: copied into each, or once into a
/// shared pack they build on; and the shared packs that makes.
fn shared_files_row(ui: &mut egui::Ui, t: &theme::Tokens, cache: &PackCache, changes: &mut Vec<Change>) {
    ui.label(egui::RichText::new(tl("A file two packs hold that neither builds on")).color(t.text_muted));
    let now = cache.packs.shared_files;
    let choices = [
        (SharedFiles::Copy, "copy", tl("Copy it into each pack"), tl("Each pack loads with nothing more; the file takes room in each")),
        (
            SharedFiles::SharedPack,
            "sharedPack",
            tl("Put it once into a shared pack"),
            tl("A pack made for the packs sharing files, which they build on and load with them"),
        ),
    ];
    for (choice, mode, label, about) in choices {
        let response = ui.radio(now == choice, label).on_hover_text(about);
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tf("{choice}: where a file two packs hold goes", &[("choice", label)])));
        if response.clicked() && now != choice {
            changes.push(("pack.sharedFiles", json!({ "mode": mode })));
        }
    }
    if now == SharedFiles::SharedPack && cache.problem.is_none() {
        for pack in cache.plan.packs.iter().filter(|p| p.shared) {
            let line = tf("{pack}: {files}, made by the export", &[("pack", &pack.name), ("files", &files_count(pack.holds.len() as u64))]);
            ui.label(egui::RichText::new(line).small().color(t.text_muted));
        }
    }
}

/// Asks in place before a pack is deleted, as that cannot be undone: what it changes, a button that
/// deletes it, which takes the keyboard when the question opens, and Cancel; Escape cancels too.
/// Gives where the asking has got to, `None` once it is answered.
fn ask_delete(ui: &mut egui::Ui, t: &theme::Tokens, name: &str, tagged: u64, opened: bool, changes: &mut Vec<Change>) -> Option<Asking> {
    let question = tf(
        "Delete the pack {name}? {files} lose its tag and stay in the project, the packs building on it no longer do, and the scenes that need it no longer list it. This cannot be undone.",
        &[("name", name), ("files", &files_count(tagged))],
    );
    ui.add(egui::Label::new(egui::RichText::new(question).color(t.text)).wrap());
    let (confirmed, cancelled, held) = ui
        .horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            let confirm = ui.add(egui::Button::new(egui::RichText::new(tl("Delete Pack")).color(t.on_accent)).fill(t.accent));
            ui.ctx().accesskit_node_builder(confirm.id, |node| node.set_label(tf("Delete Pack {name}, which cannot be undone", &[("name", name)])));
            let cancel = ui.button(tl("Cancel"));
            ui.ctx().accesskit_node_builder(cancel.id, |node| node.set_label(tf("Cancel, keep the pack {name}", &[("name", name)])));
            if opened {
                confirm.request_focus();
            }
            // Escape takes the keyboard off a button as it is pressed, so a button that just lost it counts.
            let held = [&confirm, &cancel].iter().any(|r| r.has_focus() || r.lost_focus());
            (confirm.clicked(), cancel.clicked(), held || opened)
        })
        .inner;
    // Escape answers only while the question has the keyboard: elsewhere it is another field's.
    let escaped = held && ui.input(|i| i.key_pressed(egui::Key::Escape));
    if confirmed {
        changes.push(("pack.delete", json!({ "name": name })));
        None
    } else if cancelled || escaped {
        Some(Asking::Cancelled)
    } else {
        Some(Asking::Shown)
    }
}

/// A field for a new pack's name and the button that adds it (Enter too).
fn new_pack_row(ui: &mut egui::Ui, changes: &mut Vec<Change>) {
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        let id = ui.make_persistent_id("new pack name");
        let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
        let width = (ui.available_width() - 90.0).clamp(60.0, 240.0);
        let field = ui
            .add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut text).char_limit(bayleaf_engine::packs::MAX_NAME).hint_text(tl("Name a new pack")));
        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tl("Name a new pack")));
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let add = ui.add_enabled(!text.trim().is_empty(), egui::Button::new(tl("Add Pack"))).clicked();
        if (add || entered) && !text.trim().is_empty() {
            changes.push(("pack.create", json!({ "name": text.trim() })));
            text.clear();
        }
        ui.data_mut(|d| d.insert_temp(id, text));
    });
}

/// One finding of the pack check; a file a scene misses offers to tag it with a pack.
fn finding_row(ui: &mut egui::Ui, t: &theme::Tokens, n: usize, finding: &Finding, names: &[String], changes: &mut Vec<Change>) {
    let (mark, color) = match finding.severity {
        Severity::Error => (tl("Error"), t.error),
        Severity::Warning => (tl("Warning"), t.warning),
        Severity::Note => (tl("Note"), t.text_muted),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(mark).strong().color(color));
        ui.add(egui::Label::new(&finding.message).wrap());
        if let Some(file) = &finding.file {
            ui.push_id(("pack finding", n), |ui| {
                ui.menu_button(tl("Tag with…"), |ui| {
                    for name in names {
                        if ui.button(name).clicked() {
                            changes.push(("pack.tag", json!({ "files": [file], "pack": name })));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tf("Tag {file} with a pack", &[("file", file)]));
            });
        }
    });
}

/// The file Inspector's Packs section: a switch for each pack the file may be tagged with, and the
/// packs holding it once files bring what they use.
pub(crate) fn file_section(editor: &mut Editor, ui: &mut egui::Ui, t: &theme::Tokens, relative: &str) -> Vec<Change> {
    refresh(editor);
    let cache = &editor.packs;
    let mut changes = Vec::new();
    if !cache.any() {
        return changes;
    }
    let tagged = cache.packs.tags_of(relative).to_vec();
    let holding = cache.holding(relative);
    theme::headed(t, "Packs")
        .about(tl("The packs this file is tagged with. A file brings the files it uses into its packs; one no pack holds is in the base pack."))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for pack in &cache.packs.list {
                    let mut on = tagged.contains(&pack.name);
                    let response = ui.checkbox(&mut on, &pack.name);
                    // The name starts with the pack shown beside the box.
                    let spoken = tf("{pack}, a pack to tag this file with", &[("pack", &pack.name)]);
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(spoken));
                    if response.changed() {
                        changes.push(("pack.tag", json!({ "files": [relative], "pack": pack.name, "tagged": on })));
                    }
                }
            });
            let shown: Vec<&str> = holding.iter().map(|h| if h == BASE { tl(BASE) } else { h.as_str() }).collect();
            if let Some(problem) = &cache.problem {
                ui.add(egui::Label::new(egui::RichText::new(cannot_work_out(problem)).small().color(t.warning)).wrap());
                return;
            }
            let text = if shown.is_empty() {
                tl("Held by no pack: the game leaves it out").to_owned()
            } else {
                tf("Held by {packs}", &[("packs", &shown.join(", "))])
            };
            ui.label(egui::RichText::new(text).small().color(t.text_muted));
        });
    changes
}

/// The Project panel's Packs menu for some files: a switch per pack, on when every file is tagged
/// with it.
pub(crate) fn tag_menu(ui: &mut egui::Ui, packs: &Packs, files: &[String], changes: &mut Vec<Change>) {
    if packs.list.is_empty() {
        ui.label(tl("Name packs in Project Settings > Packs first"));
        return;
    }
    for pack in &packs.list {
        let mut on = files.iter().all(|f| packs.tags_of(f).contains(&pack.name));
        if ui.checkbox(&mut on, &pack.name).changed() {
            changes.push(("pack.tag", json!({ "files": files, "pack": pack.name, "tagged": on })));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bayleaf_engine::packs::BASE;
    use serde_json::json;

    use super::{REFRESH, refresh};
    use crate::Editor;

    /// As if the packs were last looked at long enough ago to look again.
    fn age(editor: &mut Editor) {
        editor.packs.looked_at = Instant::now().checked_sub(REFRESH * 2);
        assert!(editor.packs.looked_at.is_some());
    }

    /// Refreshes until the look on another thread, when one started, is taken.
    fn settle(editor: &mut Editor) {
        refresh(editor);
        let waited = Instant::now();
        while editor.packs.looking.is_some() {
            assert!(waited.elapsed() < Duration::from_secs(60), "the look ends");
            std::thread::sleep(Duration::from_millis(5));
            refresh(editor);
        }
    }

    #[test]
    fn the_packs_are_worked_out_again_only_when_the_projects_files_change() {
        let dir = std::env::temp_dir().join(format!("bayleaf-ui-pack-looks-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let mut editor = Editor::default();
        editor.dispatch("project.new", &json!({ "path": dir }), None);
        editor.dispatch("pack.create", &json!({ "name": "Forest" }), None);
        refresh(&mut editor);
        let first = editor.packs.worked_out;
        assert!(editor.packs.any() && editor.packs.holding("art/new.png").is_empty());

        age(&mut editor);
        settle(&mut editor);
        assert_eq!(editor.packs.worked_out, first, "nothing changed: the packs are not worked out again");
        assert!(editor.packs.looked_at.is_some_and(|at| at.elapsed() < REFRESH), "it looks again only later");

        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::write(dir.join("art/new.png"), b"").unwrap();
        age(&mut editor);
        settle(&mut editor);
        assert!(editor.packs.worked_out > first, "a new file: they are worked out again");
        assert_eq!(editor.packs.holding("art/new.png"), [BASE], "and the base holds the new file");
        std::fs::remove_dir_all(&dir).ok();
    }
}

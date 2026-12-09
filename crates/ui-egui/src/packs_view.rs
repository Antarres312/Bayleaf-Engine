//! Packs in the editor: Project Settings > Packs (name them, choose what each builds on, check
//! them against what the scenes use), the file Inspector's Packs section and the Project panel's
//! pack filter and Packs menu. What each pack holds is read through `bayleaf_engine::packs` every
//! few seconds and again after a `pack.*` command; every change goes through those commands.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bayleaf_engine::packs::{BASE, Finding, Packs, Plan, Severity};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

/// How often what the packs hold is worked out again while shown.
const REFRESH: Duration = Duration::from_secs(3);

/// The open project's packs, what each holds and what the check found, as last read.
#[derive(Default)]
pub(crate) struct PackCache {
    read_at: Option<Instant>,
    project: Option<PathBuf>,
    pub(crate) packs: Packs,
    pub(crate) plan: Plan,
    /// What the pack check found, worked out when Project Settings shows it.
    findings: Option<Vec<Finding>>,
}

impl PackCache {
    /// Reads them again the next time they are shown.
    pub(crate) fn forget(&mut self) {
        self.read_at = None;
        self.findings = None;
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
}

/// Reads the open project's packs when they are older than a few seconds or another project opened.
pub(crate) fn refresh(editor: &mut Editor) {
    let project = editor.session.project_dir().map(std::path::Path::to_path_buf);
    let cache = &mut editor.packs;
    if cache.project == project && cache.read_at.is_some_and(|at| at.elapsed() < REFRESH) {
        return;
    }
    let (packs, plan) = bayleaf_engine::packs::plan_of(&editor.session).unwrap_or_default();
    *cache = PackCache { read_at: Some(Instant::now()), project, packs, plan, findings: cache.findings.take() };
}

/// A change asked for by a pack panel: a command and its params, dispatched after drawing.
pub(crate) type Change = (&'static str, Value);

/// Dispatches the changes and reads the packs again.
pub(crate) fn apply(editor: &mut Editor, changes: Vec<Change>) {
    if changes.is_empty() {
        return;
    }
    for (id, params) in changes {
        editor.dispatch(id, &params, None);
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
            let base_files = cache.plan.base.len() as u64;
            ui.label(egui::RichText::new(tf("{base}: always loaded, {files}", &[("base", tl(BASE)), ("files", &files_count(base_files))])).color(t.text_muted));
            for pack in &cache.packs.list {
                ui.add_space(theme::GAP);
                pack_row(ui, t, cache, &pack.name, &mut changes);
            }
            ui.add_space(theme::GAP);
            new_pack_row(ui, &mut changes);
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
                if findings.is_empty() {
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

/// One pack: its name (typed changes count once the field is left), how many files it holds,
/// Delete, and the packs it may build on.
fn pack_row(ui: &mut egui::Ui, t: &theme::Tokens, cache: &PackCache, name: &str, changes: &mut Vec<Change>) {
    let holds = cache.plan.pack(name).map_or(0, |p| p.holds.len()) as u64;
    let tagged = cache.plan.pack(name).map_or(0, |p| p.tagged.len()) as u64;
    theme::section(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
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
            if response.lost_focus() && text.trim() != name && !text.trim().is_empty() {
                changes.push(("pack.rename", json!({ "name": name, "to": text.trim() })));
            }
            let delete = ui.button(tl("Delete")).on_hover_text(tl("Remove the pack: its files lose its tag and stay in the project"));
            ui.ctx().accesskit_node_builder(delete.id, |node| node.set_label(tf("Delete the pack {name}", &[("name", name)])));
            if delete.clicked() {
                changes.push(("pack.delete", json!({ "name": name })));
            }
        });
        let held = tf("{files} tagged, {held} held", &[("files", &files_count(tagged)), ("held", &files_count(holds))]);
        ui.label(egui::RichText::new(held).small().color(t.text_muted));
        let others: Vec<&str> = cache.packs.list.iter().map(|p| p.name.as_str()).filter(|n| *n != name).collect();
        if !others.is_empty() {
            let below = cache.packs.find(name).map(|p| p.builds_on.clone()).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(egui::RichText::new(tl("Builds on")).color(t.text_muted));
                for other in others {
                    let mut on = below.iter().any(|b| b == other);
                    let response = ui.checkbox(&mut on, other).labelled_by(label.id);
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tf("{pack} builds on {other}", &[("pack", name), ("other", other)])));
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
                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(tf("Tagged with {pack}", &[("pack", &pack.name)])));
                    if response.changed() {
                        changes.push(("pack.tag", json!({ "files": [relative], "pack": pack.name, "tagged": on })));
                    }
                }
            });
            let shown: Vec<&str> = holding.iter().map(|h| if h == BASE { tl(BASE) } else { h.as_str() }).collect();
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

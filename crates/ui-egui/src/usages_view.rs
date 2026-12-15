//! Where a file is used, in the editor: the file Inspector's Used By section, the Project panel's
//! Find Usages window and its Unused Files filter. What names what is the engine's index
//! (`bayleaf_engine::usages`), looked at again on another thread every few seconds (reading only
//! the files that changed) and at once after an `asset.*` command or a save. Opening a usage opens
//! its file in the panel that edits it and selects the object or node naming the file.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use bayleaf_engine::usages::{Usage, UsageIndex};
use serde_json::json;

use crate::Editor;
use crate::dock::Panel;
use crate::i18n::{tf, tl, tn};
use crate::theme;

/// How often another thread looks at the project's files again.
const REFRESH: Duration = Duration::from_secs(3);
/// Most usages the Inspector lists; Find Usages lists them all.
const SHOWN: usize = 8;

/// The open project's index of what names what, as last looked at.
#[derive(Default)]
pub(crate) struct UsageCache {
    project: Option<PathBuf>,
    index: UsageIndex,
    /// The files no other file names (`bayleaf_engine::usages::unused_in`), worked out with the index.
    unused: BTreeSet<String>,
    /// The index has been looked at once for this project.
    ready: bool,
    /// When the files were last looked at; `None` looks again at once.
    looked_at: Option<Instant>,
    /// A look running on another thread.
    looking: Option<Receiver<UsageIndex>>,
    /// The file or folder the Find Usages window lists the usages of.
    pub(crate) finding: Option<PathBuf>,
}

impl UsageCache {
    /// Looks again the next time usages are shown (after a file moved or was saved).
    pub(crate) fn forget(&mut self) {
        self.looked_at = None;
        // What a look still running finds may be older than the change: it is not taken.
        self.looking = None;
    }

    /// Looks again soon, reading again the files a move or rename mended (`done`, its result),
    /// whatever their size and time say.
    pub(crate) fn forget_mended(&mut self, done: &serde_json::Value) {
        self.forget();
        for file in done["mended"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str) {
            self.index.forget(file);
        }
    }

    fn take(&mut self, index: UsageIndex) {
        self.unused = bayleaf_engine::usages::unused_in(&index, index.project()).into_iter().collect();
        self.index = index;
        self.ready = true;
    }

    /// The project file `path` is, relative to the project folder; `None` outside it.
    fn relative(&self, path: &Path) -> Option<String> {
        let project = self.project.as_deref()?;
        let rest = path.strip_prefix(project).ok()?;
        let parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    /// Whether no other file names the project file at `path`, of a kind a file may name.
    pub(crate) fn is_unused(&self, path: &Path) -> bool {
        self.relative(path).is_some_and(|r| self.unused.contains(&r))
    }

    /// Every file naming the file or folder at `path`.
    pub(crate) fn usages_of(&self, path: &Path) -> Vec<Usage> {
        self.relative(path).map(|r| self.index.usages_of(&r)).unwrap_or_default()
    }

    /// The index has been looked at for the open project.
    pub(crate) fn ready(&self) -> bool {
        self.ready
    }
}

/// Looks at the open project's files at once when another project opened or after a change, the
/// first time on this thread only in the tests; else, every few seconds, on another thread.
pub(crate) fn refresh(editor: &mut Editor) {
    let project = editor.session.project_dir().map(Path::to_path_buf);
    let cache = &mut editor.usages;
    if cache.project != project {
        let finding = cache.finding.take().filter(|f| project.as_deref().is_some_and(|p| f.starts_with(p)));
        *cache = UsageCache { project: project.clone(), finding, ..UsageCache::default() };
    }
    if let Some(looking) = &cache.looking {
        match looking.try_recv() {
            Ok(index) => cache.take(index),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
        }
        cache.looking = None;
        cache.looked_at = Some(Instant::now());
        return;
    }
    let Some(dir) = project else { return };
    let soon = cache.looked_at.is_none_or(|at| at.elapsed() >= REFRESH);
    if !soon {
        return;
    }
    // The tests look at once, so what they check is there in the frame after a change.
    if cfg!(test) || (cache.ready && cache.looked_at.is_none()) {
        let mut index = std::mem::take(&mut cache.index);
        index.refresh(&dir, &|_| true);
        cache.take(index);
        cache.looked_at = Some(Instant::now());
        return;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut index = cache.index.clone();
    let look = move || {
        index.refresh(&dir, &|_| true);
        // Nobody waits for it when the files were looked at again meanwhile.
        sender.send(index).ok();
    };
    match std::thread::Builder::new().name("usage look".to_owned()).spawn(look) {
        Ok(_) => cache.looking = Some(receiver),
        // No thread to look with: look again later.
        Err(_) => cache.looked_at = Some(Instant::now()),
    }
}

/// `status` with what a move or rename (`done`, its result) mended said after it: how many files
/// naming what moved were mended, and how many names a model keeps beside it could not be.
pub(crate) fn with_mended(status: String, done: &serde_json::Value) -> String {
    let mended = done["mended"].as_array().map_or(0, Vec::len) as u64;
    let left = done["notMended"].as_array().map_or(0, Vec::len) as u64;
    let mut parts = vec![status];
    if mended > 0 {
        parts.push(tn(mended, "1 file naming it was mended.", "{n} files naming them were mended."));
    }
    if left > 0 {
        parts.push(tn(
            left,
            "1 name in a model could not be mended: a model names its files only beside it.",
            "{n} names in models could not be mended: a model names its files only beside it.",
        ));
    }
    parts.join(" ")
}

/// A usage in words, its file first: `scenes/main.bscene: Crate > mesh.material`.
fn said(usage: &Usage) -> String {
    if usage.place.text.is_empty() { usage.file.clone() } else { format!("{}: {}", usage.file, usage.place.text) }
}

/// How many files name it, in words.
fn count_text(usages: &[Usage]) -> String {
    let files: BTreeSet<&str> = usages.iter().map(|u| u.file.as_str()).collect();
    if files.is_empty() { tl("No other file names it").to_owned() } else { tn(files.len() as u64, "Used by 1 file", "Used by {n} files") }
}

/// One usage as a link: its file and where in it; returns whether it was chosen.
fn usage_row(ui: &mut egui::Ui, usage: &Usage) -> bool {
    ui.link(said(usage))
        .on_hover_text(tf("Open {file} at {where} ({kind})", &[("file", &usage.file), ("where", &usage.place.text), ("kind", tl(usage.kind))]))
        .clicked()
}

/// The file Inspector's Used By section for a file or folder of the project: how many files name
/// it, the first of them (each opening where it names it) and Find Usages for all of them.
pub(crate) fn file_section(editor: &mut Editor, ui: &mut egui::Ui, t: &theme::Tokens, path: &Path) {
    refresh(editor);
    let cache = &editor.usages;
    if cache.relative(path).is_none() {
        return;
    }
    let usages = cache.usages_of(path);
    let ready = cache.ready();
    let mut chosen = None;
    let mut find = false;
    theme::headed(t, "Used By")
        .about(tl("The project's files that name this one: scenes, prefabs, materials, data files and the others. Renaming or moving it mends them."))
        .show(ui, |ui| {
            if !ready {
                ui.label(egui::RichText::new(tl("Looking for the files that name it…")).color(t.text_muted));
                return;
            }
            let count = ui.label(egui::RichText::new(count_text(&usages)).color(t.text));
            // Read out when it changes, as it may while the file is shown.
            ui.ctx().accesskit_node_builder(count.id, |node| node.set_live(egui::accesskit::Live::Polite));
            for usage in usages.iter().take(SHOWN) {
                if usage_row(ui, usage) {
                    chosen = Some(usage.clone());
                }
            }
            if usages.len() > SHOWN {
                ui.label(egui::RichText::new(tn((usages.len() - SHOWN) as u64, "and 1 more", "and {n} more")).color(t.text_muted));
            }
            if !usages.is_empty() && ui.button(tl("Find Usages…")).on_hover_text(tl("List every file that names it")).clicked() {
                find = true;
            }
        });
    if find {
        editor.usages.finding = Some(path.to_path_buf());
    }
    if let Some(usage) = chosen {
        open(editor, &usage);
    }
}

/// The Find Usages window, while a file's usages are asked for: each opens where it names the
/// file; Escape or Close closes it.
pub(crate) fn window(editor: &mut Editor, ctx: &egui::Context) {
    let Some(path) = editor.usages.finding.clone() else { return };
    refresh(editor);
    let t = theme::tokens_for(ctx);
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let usages = editor.usages.usages_of(&path);
    let ready = editor.usages.ready();
    let mut chosen = None;
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("find usages")).show(ctx, |ui| {
        ui.set_max_width(520.0);
        ui.heading(tf("Usages of {name}", &[("name", &name)]));
        ui.add_space(theme::GAP);
        if !ready {
            ui.label(egui::RichText::new(tl("Looking for the files that name it…")).color(t.text_muted));
        } else {
            ui.label(egui::RichText::new(count_text(&usages)).color(t.text));
        }
        ui.add_space(theme::GAP);
        egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
            for usage in &usages {
                if usage_row(ui, usage) {
                    chosen = Some(usage.clone());
                }
            }
        });
        ui.add_space(theme::GAP * 2.0);
        let button = ui.button(tl("Close"));
        // The keyboard starts in the window, on Close; Tab goes on to the usages.
        let opened = egui::Id::unique("find usages focused");
        if !ui.ctx().data(|d| d.get_temp::<bool>(opened).unwrap_or(false)) {
            button.request_focus();
            ui.ctx().data_mut(|d| d.insert_temp(opened, true));
        }
        close = button.clicked();
    });
    if modal.should_close() || close || chosen.is_some() {
        editor.usages.finding = None;
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::unique("find usages focused")));
    }
    if let Some(usage) = chosen {
        open(editor, &usage);
    }
}

/// Whether two paths are the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b)
}

/// Opens the file a usage is in, in the panel that edits it, and selects the object or node
/// naming the file where it can: a scene opens (asking first when the open one has changes) with
/// the object selected, a prefab opens on its own, a graph opens with the node in view, an
/// interface, keyframe animation or game text table opens in its panel, the project file in
/// Project Settings; any other file shows in the Inspector.
pub(crate) fn open(editor: &mut Editor, usage: &Usage) {
    let Some(project) = editor.session.project_dir().map(Path::to_path_buf) else { return };
    let path = bayleaf_engine::uses::inside(&project, &usage.file);
    let object = usage.place.object.as_deref().and_then(|id| bayleaf_core::StableId::parse_hex(id).ok());
    let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "bscene" => {
            if !editor.session.scene_path().is_some_and(|open| same_file(open, &path)) {
                editor.open_scene(&path);
            }
            if editor.session.scene_path().is_some_and(|open| same_file(open, &path)) {
                if let Some(id) = object.filter(|id| editor.session.scene().contains(*id)) {
                    editor.select_only(Some(id));
                }
                editor.show_panel(Panel::Hierarchy);
            }
        }
        "bprefab" => {
            if editor.dispatch("prefab.open", &json!({ "path": path }), None).is_some() {
                // The level the prefab opens in takes the selection now, so the object stays selected.
                editor.follow_prefab_levels();
                if let Some(id) = object.filter(|id| editor.session.scene().contains(*id)) {
                    editor.select_only(Some(id));
                }
                editor.show_panel(Panel::Hierarchy);
            }
        }
        "bmaterial" | "bscript" | "banim" | "bbehaviour" => {
            editor.open_graph(&path);
            if let Some(node) = usage.place.node {
                editor.show_node = Some((path, node));
            }
        }
        "bui" => editor.open_interface(&path),
        "btimeline" => crate::timeline_view::open(editor, &path),
        "btext" => editor.open_game_text(&path),
        "bproject" => editor.show_panel(Panel::ProjectSettings),
        _ => {
            if let Some(folder) = path.parent() {
                editor.project.current = folder.to_path_buf();
            }
            editor.project.selected = Some(path.clone());
            editor.inspect_file(path);
        }
    }
}

/// Whether the graph shown from `path` should select and show `node`, asked by opening a usage:
/// the node, taken from the editor once it is shown.
pub(crate) fn node_to_show(editor: &mut Editor, path: Option<&Path>) -> Option<u32> {
    let path = path?;
    let (_, node) = editor.show_node.take_if(|(wanted, _)| same_file(wanted, path))?;
    Some(node)
}

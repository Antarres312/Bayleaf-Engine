//! The Mend Conflicts window: a scene or prefab file a merge could not decide everywhere. Each
//! conflict is a card: where it is (the object, its component and field), what it was in the base
//! and what each side made of it, with Keep Ours and Keep Theirs; the header keeps one side for
//! every conflict at once. Ours is the version merged into (the branch checked out), theirs the one
//! merged in.
//!
//! It opens instead of the file when a conflicted scene or prefab is opened, or from File > Mend
//! Merge Conflicts…. It reads the conflicts with `merge.conflicts` and chooses with
//! `merge.resolve`, so it does what an agent can; once none are left the file is a plain scene or
//! prefab again, and Open opens it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Width of a button that keeps a side.
const KEEP_WIDTH: f32 = 112.0;
/// The most of a value a card shows.
const SHOWN_CHARS: usize = 240;

/// What was asked of the window this frame.
enum Action {
    /// Keep a side for one conflict (by its index), or for all.
    Keep(Option<usize>, &'static str),
    Open,
}

/// The file being mended, its conflicts as `merge.conflicts` lists them, and what was said.
pub(crate) struct MendWindow {
    path: PathBuf,
    rows: Vec<Value>,
    /// The file held a line merge's conflict markers.
    markers: bool,
    /// What the last choice did, said to screen readers; an error when it failed.
    said: Option<(String, bool)>,
    /// The conflict whose Keep Ours takes the keyboard next (the first as the window opens).
    focus: Option<usize>,
    /// Open takes the keyboard next (every conflict mended).
    focus_open: bool,
}

impl MendWindow {
    /// The window for `path`, its conflicts read.
    pub(crate) fn new(editor: &mut Editor, path: &Path) -> Self {
        let mut window = Self { path: path.to_path_buf(), rows: Vec::new(), markers: false, said: None, focus: Some(0), focus_open: false };
        window.reload(editor);
        window
    }

    fn reload(&mut self, editor: &mut Editor) {
        match editor.registry.execute(&mut editor.session, "merge.conflicts", &json!({ "path": self.path })) {
            Ok(listed) => {
                self.rows = listed["conflicts"].as_array().cloned().unwrap_or_default();
                self.markers = listed["markers"] == true;
            }
            Err(error) => {
                self.rows.clear();
                self.said = Some((tf("The conflicts cannot be read: {error}", &[("error", &crate::i18n::failure(&error))]), true));
            }
        }
    }

    fn file_name(&self) -> String {
        self.path.file_name().map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    fn is_prefab(&self) -> bool {
        self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case(bayleaf_engine::prefab_cmds::PREFAB_EXTENSION))
    }
}

/// Whether the scene or prefab file at `path` holds conflicts from a merge (listed by a merge, or
/// a line merge's conflict markers). A file that cannot be read has none here; opening it says why.
pub(crate) fn conflicted(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| bayleaf_engine::scene::merge::may_be_conflicted(&text))
}

/// Opens the window for `path` instead of the file, and says why.
pub(crate) fn open(editor: &mut Editor, path: &Path) {
    let window = MendWindow::new(editor, path);
    editor.status = tf("{file} has conflicts from a merge: mend them first.", &[("file", &window.file_name())]);
    editor.mend_window = Some(window);
}

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.mend_window.take() else { return };
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("Mend Merge Conflicts")).with_inner_size([980.0, 640.0]).with_min_inner_size([760.0, 420.0]);
    let mut actions = Vec::new();
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("mend conflicts"), builder, |ui, _| {
        if ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) || ui.ctx().input(|i| i.viewport().close_requested()) {
            keep = false;
        }
        let t = theme::tokens(ui);
        egui::Panel::top("mend header")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 16, right: 16, top: 12, bottom: 10 }))
            .show(ui, |ui| header(ui, t, &window, &mut actions));
        egui::Panel::bottom("mend footer")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ui, |ui| footer(ui, t, &mut window, &mut keep, &mut actions));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 16, right: 12, top: 4, bottom: 8 })).show(
            ui,
            |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| list(ui, t, &mut window, &mut actions));
            },
        );
    });
    for action in actions {
        act(editor, &mut window, action, &mut keep);
    }
    if keep {
        editor.mend_window = Some(window);
    }
}

/// The title, the file, how many conflicts are left, and keeping one side for all of them.
fn header(ui: &mut egui::Ui, t: &Tokens, window: &MendWindow, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let title = ui.label(egui::RichText::new(tl("Mend Merge Conflicts")).size(20.0).color(t.text));
        title.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, tl("Mend Merge Conflicts")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let left = if window.rows.is_empty() { tl("None left").to_owned() } else { tn(window.rows.len() as u64, "1 conflict left", "{n} conflicts left") };
            egui::Frame::new()
                .fill(t.surface_active)
                .corner_radius(theme::CARD_RADIUS)
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| ui.label(egui::RichText::new(left).color(t.text)));
        });
    });
    ui.label(egui::RichText::new(window.path.display().to_string()).small().monospace().color(t.text_muted));
    ui.add(
        egui::Label::new(
            egui::RichText::new(tl(
                "A merge could not combine these changes. For each, keep ours (the version merged into) or theirs (the version merged in); the file holds ours until you choose, and opens once none are left.",
            ))
            .color(t.text_muted),
        )
        .wrap(),
    );
    if window.markers {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl(
                    "The file held a line merge's conflict markers: its two sides were merged by object here. Choosing writes it as a scene again.",
                ))
                .small()
                .color(t.warning),
            )
            .wrap(),
        );
    }
    ui.add_space(theme::GAP * 2.0);
    ui.add_enabled_ui(!window.rows.is_empty(), |ui| {
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(tl("Keep Ours for All")).min_size(egui::vec2(KEEP_WIDTH + 40.0, ROW_HEIGHT + 2.0))).clicked() {
                actions.push(Action::Keep(None, "ours"));
            }
            if ui.add(egui::Button::new(tl("Keep Theirs for All")).min_size(egui::vec2(KEEP_WIDTH + 40.0, ROW_HEIGHT + 2.0))).clicked() {
                actions.push(Action::Keep(None, "theirs"));
            }
        });
    });
}

/// What the last choice did, Open once nothing is left, and Close.
fn footer(ui: &mut egui::Ui, t: &Tokens, window: &mut MendWindow, keep: &mut bool, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(tl("Close")).min_size(egui::vec2(88.0, ROW_HEIGHT + 4.0))).clicked() {
                *keep = false;
            }
            if window.rows.is_empty() && window.said.as_ref().is_none_or(|(_, error)| !error) {
                let open =
                    ui.add(egui::Button::new(egui::RichText::new(tl("Open")).color(t.on_accent)).fill(t.accent).min_size(egui::vec2(88.0, ROW_HEIGHT + 4.0)));
                if std::mem::take(&mut window.focus_open) {
                    open.request_focus();
                }
                if open.clicked() {
                    actions.push(Action::Open);
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let (text, error) = window.said.clone().unwrap_or_default();
                let color = if error { t.error } else { t.text_muted };
                // Screen readers hear each choice as it is made.
                let said = ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate());
                ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            });
        });
    });
}

/// Every conflict left, each a card.
fn list(ui: &mut egui::Ui, t: &Tokens, window: &mut MendWindow, actions: &mut Vec<Action>) {
    if window.rows.is_empty() {
        ui.add_space(theme::GAP * 4.0);
        let text = if window.said.as_ref().is_some_and(|(_, error)| *error) {
            tl("Nothing to show.")
        } else {
            tl("No conflicts are left. The file opens as it is now.")
        };
        ui.label(egui::RichText::new(text).color(t.text_muted));
        return;
    }
    let rows = window.rows.clone();
    for (n, row) in rows.iter().enumerate() {
        ui.add_space(theme::GAP + 2.0);
        card(ui, t, window, n, row, actions);
    }
}

/// What a kind of conflict is called on its card.
fn kind_name(kind: &str) -> &'static str {
    match kind {
        "object" => "Whole object",
        "parent" => "Parent",
        "component" => "Component",
        "settings" => "Scene settings",
        _ => "Value",
    }
}

/// One side of a conflict in words: a value, `Not there`, `Deleted`, or the objects it keeps.
fn side_text(row: &Value, side: &str) -> String {
    let kind = row["kind"].as_str().unwrap_or_default();
    if side == "base" && row["baseUnknown"] == true {
        return tl("Unknown: the merge had no base").to_owned();
    }
    let Some(value) = row.get(side) else {
        return match kind {
            "object" => tl("Deleted").to_owned(),
            _ => tl("Not there").to_owned(),
        };
    };
    match kind {
        "object" => {
            let objects = value.as_array().map(Vec::as_slice).unwrap_or_default();
            let names: Vec<&str> = objects.iter().filter_map(|o| o["components"]["name"].as_str()).collect();
            let head = tn(objects.len() as u64, "Kept: 1 object", "Kept: {n} objects");
            if names.is_empty() { head } else { format!("{head} ({})", names.join(", ")) }
        }
        "parent" => match row["parentNames"].get(side).and_then(Value::as_str) {
            _ if value.is_null() => tl("At the top of the scene").to_owned(),
            Some(name) => tf("Inside {name}", &[("name", name)]),
            None => tf("Inside {name}", &[("name", value.as_str().unwrap_or_default())]),
        },
        _ => {
            let text = serde_json::to_string(value).unwrap_or_default();
            if text.chars().count() > SHOWN_CHARS { format!("{}…", text.chars().take(SHOWN_CHARS).collect::<String>()) } else { text }
        }
    }
}

/// One conflict: where it is, its kind, and the base, ours and theirs side by side, each side with
/// its Keep button.
fn card(ui: &mut egui::Ui, t: &Tokens, window: &mut MendWindow, n: usize, row: &Value, actions: &mut Vec<Action>) {
    let index = row["index"].as_u64().and_then(|i| usize::try_from(i).ok()).unwrap_or(n);
    let place = row["place"].as_str().unwrap_or_default().to_owned();
    let kind = row["kind"].as_str().unwrap_or_default();
    egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.divider)).corner_radius(theme::CARD_RADIUS).inner_margin(egui::Margin::same(10)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let heading = ui.add(egui::Label::new(egui::RichText::new(&place).strong().color(t.text)).truncate());
                heading.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &place));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::tag(ui, tl(kind_name(kind)), t.surface_active, t.text);
                });
            });
            if kind == "object" {
                ui.label(egui::RichText::new(tl("One side deleted this object, the other changed it or what is inside it.")).small().color(t.text_muted));
            }
            ui.add_space(theme::GAP);
            ui.columns(3, |columns| {
                for (column, (side, title)) in columns.iter_mut().zip([("base", "Base"), ("ours", "Ours"), ("theirs", "Theirs")]) {
                    column.label(egui::RichText::new(tl(title)).small().strong().color(t.text_muted));
                    egui::Frame::new().fill(t.field).corner_radius(theme::RADIUS).inner_margin(egui::Margin::symmetric(8, 6)).show(column, |ui| {
                        ui.set_width(ui.available_width());
                        let missing = row.get(side).is_none() || (side == "base" && row["baseUnknown"] == true);
                        let color = if missing { t.text_muted } else { t.text };
                        let text = side_text(row, side);
                        let shown = ui.add(egui::Label::new(egui::RichText::new(&text).monospace().color(color)).wrap());
                        let named = tf("{side}: {value}", &[("side", tl(title)), ("value", &text)]);
                        shown.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &named));
                    });
                    if side == "base" {
                        continue;
                    }
                    column.add_space(theme::GAP);
                    let label = if side == "ours" { tl("Keep Ours") } else { tl("Keep Theirs") };
                    let button = column.add(egui::Button::new(label).min_size(egui::vec2(KEEP_WIDTH, ROW_HEIGHT + 2.0)));
                    // Its name starts with what it shows, then says which conflict it is for.
                    let named = format!("{label}: {place}");
                    column.ctx().accesskit_node_builder(button.id, |node| node.set_label(named));
                    if side == "ours" && window.focus == Some(n) {
                        window.focus = None;
                        button.request_focus();
                    }
                    if button.clicked() {
                        actions.push(Action::Keep(Some(index), if side == "ours" { "ours" } else { "theirs" }));
                    }
                }
            });
        },
    );
}

/// Does what was asked: keeps a side through `merge.resolve`, or opens the mended file.
fn act(editor: &mut Editor, window: &mut MendWindow, action: Action, keep: &mut bool) {
    match action {
        Action::Keep(which, pick) => {
            let mut params = json!({ "path": window.path, "pick": pick });
            if let Some(index) = which {
                params["conflicts"] = json!([index]);
            }
            let before = window.rows.iter().position(|r| which.is_some_and(|w| r["index"].as_u64() == Some(w as u64))).unwrap_or(0);
            match editor.dispatch("merge.resolve", &params, None) {
                Some(result) => {
                    window.reload(editor);
                    let left = result["remaining"].as_u64().unwrap_or(0);
                    let side = if pick == "ours" { tl("ours") } else { tl("theirs") };
                    let text = if left == 0 {
                        tf("Kept {side}. Every conflict is mended: {file} is a plain file again.", &[("side", side), ("file", &window.file_name())])
                    } else {
                        let kept = tf("Kept {side}.", &[("side", side)]);
                        format!("{kept} {}", tn(left, "1 conflict left.", "{n} conflicts left."))
                    };
                    window.said = Some((text, false));
                    if window.rows.is_empty() {
                        window.focus_open = true;
                    } else {
                        window.focus = Some(before.min(window.rows.len() - 1));
                    }
                }
                None => window.said = Some((editor.status.clone(), true)),
            }
        }
        Action::Open => {
            let path = window.path.clone();
            *keep = false;
            if window.is_prefab() {
                editor.dispatch("prefab.open", &json!({ "path": path }), None);
            } else {
                editor.open_scene(&path);
            }
        }
    }
}

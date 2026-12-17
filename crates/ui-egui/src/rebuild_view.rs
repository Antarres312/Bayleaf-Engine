//! The editor rebuilding itself with the open project's built-in plugins
//! (`bayleaf_engine::plugins::rebuild`). When the project needs an editor build other than the
//! one running (opened, a plugin turned on or off or changed to built in, a built-in plugin's
//! source changed, a safe start), a dialog says why and asks: rebuild now, or later, the plugins
//! not running meanwhile. It never rebuilds unasked. While cargo builds, a notice at the lower
//! right shows how far it is with Cancel (or the status bar, once hidden); when the build is done
//! the dialog asks to restart, and when it fails it says which plugin and why, offering to run
//! that plugin isolated or turn it off. Everything goes through the `project.plugins.*` and
//! `project.plugin.set` commands, so agents can do the same.

use std::time::{Duration, Instant};

use bayleaf_engine::plugins::rebuild::{self, BuildState, Need, Reason, Why};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// How often the need is looked at again while nothing changed (a plugin's source may).
const RECHECK: Duration = Duration::from_secs(5);

/// What the editor knows and was told about rebuilding.
#[derive(Default)]
pub(crate) struct RebuildView {
    /// Whether the editor running is the one the project needs, as last looked at.
    pub(crate) need: Option<Need>,
    checked: Option<Instant>,
    /// What the need was looked at for: the project and its plugins' entries.
    watched: String,
    /// The need the person answered (Later, or Rebuild Now while it builds): not asked again.
    answered: Option<String>,
    /// How the last rebuild ended was shown and closed.
    ended_seen: bool,
    /// The progress notice is hidden; the status bar shows how far it is.
    hidden: bool,
    /// The failed build's log is shown.
    details: bool,
    /// A rebuild was running last frame: its end is told once, however it ended (a command, Cancel).
    was_building: bool,
}

/// What a button asked for, done after drawing.
enum Asked {
    Command(&'static str, Value),
    /// Rebuild Now: asked, so the question stays closed while it builds.
    Rebuild,
    /// Later: not asked again for this need.
    Later,
    /// The failure or the question closed.
    Close,
    Hide(bool),
    /// The failed build's log shown or not.
    Details(bool),
}

/// The plugins' names, in a list for a sentence.
fn names(list: &[String]) -> String {
    list.join(", ")
}

/// What the project's plugins and the project are, to look at the need again when they change.
fn watched(editor: &Editor) -> String {
    let plugins = editor.session.plugins().list();
    let entries: Vec<_> = plugins.iter().map(|p| (&p.entry, p.manifest.as_ref().ok().map(|m| &m.version))).collect();
    format!("{:?}{entries:?}", editor.session.project_dir())
}

/// Looks at the need again when the project or its plugins changed, and every few seconds.
fn refresh(editor: &mut Editor) {
    let now = watched(editor);
    let stale = editor.rebuild.checked.is_none_or(|at| at.elapsed() >= RECHECK);
    if now != editor.rebuild.watched || stale {
        editor.rebuild.need = Some(rebuild::need(&editor.session));
        editor.rebuild.checked = Some(Instant::now());
        editor.rebuild.watched = now;
    }
}

/// A reason in the person's language.
fn reason_text(reason: &Reason) -> String {
    let name = [("name", reason.name.as_str())];
    match reason.why {
        Why::NotBuiltIn => tf("{name} runs built in, and this editor does not have it built in.", &name),
        Why::OtherVersion => tf("This editor has another version of {name} built in.", &name),
        Why::Changed => tf("{name}'s source changed since this editor was built; it runs its old code.", &name),
        Why::NotUsed => tf("This editor has {name} built in, which the project no longer runs built in.", &name),
        Why::SafeStart => tl("This editor started safely, without its built-in plugins.").to_owned(),
    }
}

/// What runs until the person answers yes, in words: the plugins not running, or running old code.
fn meanwhile(need: &Need) -> Option<String> {
    let of = |why: &[Why]| -> Vec<String> { need.reasons.iter().filter(|r| why.contains(&r.why)).map(|r| r.name.clone()).collect() };
    if need.reasons.iter().any(|r| r.why == Why::SafeStart) {
        return Some(counted(&need.names, "Until then, {plugins} does not run.", "Until then, {plugins} do not run."));
    }
    let off = of(&[Why::NotBuiltIn, Why::OtherVersion]);
    if !off.is_empty() {
        return Some(counted(
            &off,
            "Until then, {plugins} does not run; you can run it isolated instead in Project Settings > Modules > Plugins.",
            "Until then, {plugins} do not run; you can run them isolated instead in Project Settings > Modules > Plugins.",
        ));
    }
    let changed = of(&[Why::Changed]);
    (!changed.is_empty()).then(|| {
        counted(
            &changed,
            "Until then, {plugins} runs as it was when this editor was built.",
            "Until then, {plugins} run as they were when this editor was built.",
        )
    })
}

/// A sentence about the plugins `list`, in the form their count takes in the editor's language.
fn counted(list: &[String], one: &str, other: &str) -> String {
    craft_i18n::fmt(&crate::i18n::tn(list.len() as u64, one, other), &[("plugins", &names(list))])
}

/// The time a build took, in words.
fn took(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    if seconds < 60 {
        crate::i18n::tn(seconds, "1 second", "{n} seconds")
    } else {
        tf("{minutes} min {seconds} s", &[("minutes", &(seconds / 60).to_string()), ("seconds", &(seconds % 60).to_string())])
    }
}

/// The rebuild's bar: its parts done of all when cargo has counted them.
fn bar(ui: &mut egui::Ui, done: usize, total: usize, width: f32) -> egui::Response {
    let known = total > 0;
    let text = if known {
        tf("Building the editor: {done} of {total} parts", &[("done", &done.to_string()), ("total", &total.to_string())])
    } else {
        tl("Building the editor: getting ready…").to_owned()
    };
    let fraction = if known { done as f32 / total as f32 } else { 0.0 };
    ui.add(egui::ProgressBar::new(fraction).desired_width(width).text(text).animate(!known))
}

/// Each frame: takes the rebuild's answer, looks at the need, and shows the question, the
/// progress or how it ended; then starts a restart that was asked for.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    rebuild::poll(&mut editor.session);
    let building = rebuild::building(&editor.session);
    let ended = editor.rebuild.was_building && !building;
    editor.rebuild.was_building = building;
    if ended {
        editor.rebuild.checked = None;
        editor.rebuild.ended_seen = false;
        editor.rebuild.details = false;
        editor.status = match rebuild::state(&editor.session) {
            BuildState::Built { .. } => {
                // Asked again, now to restart.
                editor.rebuild.answered = None;
                tl("The editor is built with the project's plugins").to_owned()
            }
            BuildState::Cancelled { .. } => {
                editor.rebuild.ended_seen = true;
                tl("The editor's rebuild was cancelled").to_owned()
            }
            BuildState::Failed { why, .. } => tf("The editor did not build: {why}", &[("why", &why)]),
            _ => editor.status.clone(),
        };
    }
    if editor.session.project_dir().is_none() && !rebuild::building(&editor.session) {
        editor.rebuild.need = None;
        editor.rebuild.watched.clear();
    } else {
        refresh(editor);
    }
    let state = rebuild::state(&editor.session);
    let asked = match &state {
        BuildState::Building { done, total, doing, seconds, .. } => {
            ctx.request_repaint_after(Duration::from_millis(250));
            if editor.rebuild.hidden { None } else { progress(ctx, editor, *done, *total, doing, *seconds) }
        }
        BuildState::Failed { plugin, name, why, log, seconds } if !editor.rebuild.ended_seen => {
            failure(ctx, editor, plugin.as_deref(), name.as_deref(), why, log, *seconds)
        }
        _ => question(ctx, editor),
    };
    if let Some(asked) = asked {
        apply(editor, asked);
    }
    editor.take_restart(ctx);
}

fn apply(editor: &mut Editor, asked: Asked) {
    match asked {
        Asked::Command(id, params) => {
            // Choosing what to do with a plugin that failed closes the failure.
            if matches!(rebuild::state(&editor.session), BuildState::Failed { .. }) {
                editor.rebuild.ended_seen = true;
            }
            editor.dispatch(id, &params, None);
            editor.rebuild.checked = None;
        }
        Asked::Rebuild => {
            editor.rebuild.answered = editor.rebuild.need.as_ref().map(|n| n.key.clone());
            editor.rebuild.hidden = false;
            editor.dispatch("project.plugins.rebuild", &json!({}), None);
            // Its end is told next frame, also when it ended at once (a kept build).
            editor.rebuild.was_building = true;
            editor.rebuild.checked = None;
        }
        Asked::Later => {
            editor.rebuild.answered = editor.rebuild.need.as_ref().map(|n| n.key.clone());
            editor.status = tl("The editor's rebuild is left for later: Project Settings > Modules > Plugins offers it again").to_owned();
        }
        Asked::Close => {
            editor.rebuild.ended_seen = true;
            editor.rebuild.answered = editor.rebuild.need.as_ref().map(|n| n.key.clone());
        }
        Asked::Hide(hidden) => editor.rebuild.hidden = hidden,
        Asked::Details(shown) => editor.rebuild.details = shown,
    }
}

/// A dialog's frame: a heading read out when it opens, then `body`. Each title is a window of its
/// own, sized afresh, so one question following another does not open where the last one was.
pub(crate) fn dialog<R>(ctx: &egui::Context, key: &str, title: &str, body: impl FnOnce(&mut egui::Ui, &Tokens, bool) -> R) -> (R, bool) {
    let mut opened = false;
    let modal = egui::Modal::new(egui::Id::unique(("editor rebuild", title))).show(ctx, |ui| {
        let t = theme::tokens(ui);
        ui.set_width(460.0);
        let heading = ui.heading(title);
        ui.ctx().accesskit_node_builder(heading.id, |node| node.set_live(egui::accesskit::Live::Polite));
        ui.add_space(theme::GAP * 2.0);
        opened = ui.ctx().data_mut(|d| {
            let seen = d.get_temp::<String>(egui::Id::unique("editor rebuild shown"));
            d.insert_temp(egui::Id::unique("editor rebuild shown"), key.to_owned());
            seen.as_deref() != Some(key)
        });
        body(ui, t, opened)
    });
    let closed = modal.should_close();
    (modal.inner, closed)
}

/// A text paragraph that wraps.
pub(crate) fn para(ui: &mut egui::Ui, color: egui::Color32, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
}

/// The dialog's main button: accent filled, taking the keyboard when the dialog opens.
pub(crate) fn main_button(ui: &mut egui::Ui, t: &Tokens, label: &str, focus: bool) -> egui::Response {
    let button = ui.add(egui::Button::new(egui::RichText::new(label).color(t.on_accent)).fill(t.accent).min_size(egui::vec2(0.0, ROW_HEIGHT)));
    if focus {
        button.request_focus();
    }
    button
}

pub(crate) fn plain_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(label).min_size(egui::vec2(0.0, ROW_HEIGHT)))
}

/// The question: rebuild (or restart) now, or later. Shown while the project needs another
/// editor build and the person has not answered this need.
fn question(ctx: &egui::Context, editor: &Editor) -> Option<Asked> {
    let need = editor.rebuild.need.as_ref().filter(|n| n.needed)?;
    if editor.rebuild.answered.as_deref() == Some(need.key.as_str()) {
        return None;
    }
    let only_safe = need.reasons.iter().all(|r| r.why == Why::SafeStart);
    let title = if only_safe {
        tl("Start with the built-in plugins?")
    } else if need.built && need.set.is_none() {
        tl("Restart in the editor without plugins?")
    } else if need.built {
        tl("Restart in the editor this project needs?")
    } else if need.cannot_build.is_some() {
        tl("These plugins cannot run built in here")
    } else {
        tl("Rebuild the editor with this project's plugins?")
    };
    // A new title is a new question (built now, asked to restart): the keyboard goes to it again.
    let (asked, closed) = dialog(ctx, &format!("{} {title}", need.key), title, |ui, t, opened| {
        let mut asked = None;
        if only_safe && need.crashed {
            para(
                ui,
                t.text,
                &tf(
                    "The last start of this editor did not finish, so it started safely, without its built-in plugins ({plugins}). One of them may have stopped it.",
                    &[("plugins", &names(&need.names))],
                ),
            );
        } else {
            for reason in &need.reasons {
                para(ui, t.text, &reason_text(reason));
            }
        }
        ui.add_space(theme::GAP);
        if let Some(why) = need.cannot_build.as_ref().filter(|_| !need.built) {
            para(ui, t.warning, &tf("The editor cannot rebuild itself: {why}", &[("why", why)]));
            para(ui, t.text_muted, tl("Built in is not offered here; run these plugins isolated instead, or turn them off."));
        } else if need.built && !only_safe {
            para(ui, t.text_muted, tl("That editor is built already. It starts with this project open; you are asked about unsaved changes first."));
            if need.crashed {
                para(
                    ui,
                    t.warning,
                    tl("Its last start did not finish: a built-in plugin may have stopped it. You can start it safely, without its built-in plugins."),
                );
            }
        } else if !need.built {
            para(
                ui,
                t.text_muted,
                tl(
                    "The editor builds a version of itself with them, with Rust; the first build takes many minutes, later ones less. You can keep working meanwhile, and the editor asks before it restarts with this project open.",
                ),
            );
        }
        if let Some(meanwhile) = meanwhile(need) {
            para(ui, t.text_muted, &meanwhile);
        }
        ui.add_space(theme::GAP * 2.0);
        ui.horizontal(|ui| {
            if let Some(_why) = need.cannot_build.as_ref().filter(|_| !need.built) {
                if main_button(ui, t, tl("Run Them Isolated"), opened).on_hover_text(tl("Run these plugins in a sandbox, which needs no rebuild")).clicked() {
                    asked = Some(isolated(need));
                }
            } else if only_safe {
                if main_button(ui, t, tl("Start as Usual"), opened).on_hover_text(tl("Restart this editor with its built-in plugins")).clicked() {
                    asked = Some(Asked::Command("project.plugins.restart", json!({})));
                }
            } else if need.built {
                if main_button(ui, t, tl("Restart Now"), opened).on_hover_text(tl("End this editor and start the one this project needs")).clicked() {
                    asked = Some(Asked::Command("project.plugins.restart", json!({})));
                }
                if need.crashed && plain_button(ui, tl("Restart Safely")).on_hover_text(tl("Start that editor without its built-in plugins")).clicked() {
                    asked = Some(Asked::Command("project.plugins.restart", json!({"safe": true})));
                }
            } else if main_button(ui, t, tl("Rebuild Now"), opened)
                .on_hover_text(tl("Build the editor with these plugins; it asks before restarting"))
                .clicked()
            {
                asked = Some(Asked::Rebuild);
            }
            let later = if only_safe { tl("Stay Safe") } else { tl("Later") };
            if plain_button(ui, later).on_hover_text(tl("Keep this editor as it is; Project Settings > Modules > Plugins offers this again")).clicked() {
                asked = Some(Asked::Later);
            }
        });
        asked
    });
    if closed && asked.is_none() {
        return Some(Asked::Later);
    }
    asked
}

/// What runs the plugins `need` wants built in isolated instead.
fn isolated(need: &Need) -> Asked {
    // One at a time: the first now, the others when the question comes again.
    match need.plugins.first() {
        Some(id) => Asked::Command("project.plugin.set", json!({"id": id, "mode": "isolated"})),
        None => Asked::Later,
    }
}

/// How far the rebuild is, at the lower right above the status bar, with Cancel and Hide.
fn progress(ctx: &egui::Context, editor: &Editor, done: usize, total: usize, doing: &str, seconds: f64) -> Option<Asked> {
    let plugins = editor.rebuild.need.as_ref().map(|n| names(&n.names)).unwrap_or_default();
    egui::Area::new(egui::Id::unique("editor rebuild progress"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -40.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let t = theme::tokens(ui);
            egui::Frame::new()
                .fill(t.surface)
                .stroke(egui::Stroke::new(1.0, t.divider))
                .corner_radius(theme::CARD_RADIUS)
                .inner_margin(egui::Margin::same(12))
                .shadow(ui.visuals().popup_shadow)
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    let mut asked = None;
                    let title = ui.add(egui::Label::new(egui::RichText::new(tl("Rebuilding the editor")).strong().color(t.text)));
                    ui.ctx().accesskit_node_builder(title.id, |node| node.set_live(egui::accesskit::Live::Polite));
                    if !plugins.is_empty() {
                        para(ui, t.text_muted, &tf("With {plugins}", &[("plugins", &plugins)]));
                    }
                    ui.add_space(theme::GAP);
                    bar(ui, done, total, ui.available_width());
                    if !doing.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(tf("Now: {what}", &[("what", doing)])).color(t.text_muted)).truncate());
                    }
                    ui.label(egui::RichText::new(tf("Time: {time}", &[("time", &took(seconds))])).color(t.text_muted));
                    para(ui, t.text_muted, tl("You can keep working; the editor asks before it restarts."));
                    ui.add_space(theme::GAP);
                    ui.horizontal(|ui| {
                        if plain_button(ui, tl("Cancel")).on_hover_text(tl("Stop the rebuild; this editor keeps running as it is")).clicked() {
                            asked = Some(Asked::Command("project.plugins.rebuildCancel", json!({})));
                        }
                        if plain_button(ui, tl("Hide")).on_hover_text(tl("Show how far it is in the status bar instead")).clicked() {
                            asked = Some(Asked::Hide(true));
                        }
                    });
                    asked
                })
                .inner
        })
        .inner
}

/// While the progress notice is hidden: how far the rebuild is, in the status bar, with a button
/// that shows the notice again.
pub(crate) fn status_indicator(editor: &mut Editor, ui: &mut egui::Ui) {
    if !editor.rebuild.hidden {
        return;
    }
    let BuildState::Building { done, total, .. } = rebuild::state(&editor.session) else { return };
    bar(ui, done, total, 220.0);
    if ui.small_button(tl("Show Rebuild")).on_hover_text(tl("Show the editor's rebuild with Cancel")).clicked() {
        editor.rebuild.hidden = false;
    }
}

/// How a failed build ended: which plugin and why, what to do with it, and cargo's last lines.
fn failure(ctx: &egui::Context, editor: &Editor, plugin: Option<&str>, name: Option<&str>, why: &str, log: &str, seconds: f64) -> Option<Asked> {
    let show_log = editor.rebuild.details;
    let (asked, closed) = dialog(ctx, &format!("failed {seconds}"), tl("The editor did not build"), |ui, t, opened| {
        let mut asked = None;
        let said = match name.or(plugin) {
            Some(name) => tf("The plugin {name} did not compile: {why}", &[("name", name), ("why", why)]),
            None => tf("The build stopped: {why}", &[("why", why)]),
        };
        para(ui, t.error, &said);
        ui.label(egui::RichText::new(tf("Took {time}", &[("time", &took(seconds))])).color(t.text_muted));
        if let Some(name) = name.or(plugin) {
            para(
                ui,
                t.text_muted,
                &tf(
                    "This editor keeps running as it is. Run {name} isolated, which needs no rebuild, or turn it off; or mend its code and rebuild.",
                    &[("name", name)],
                ),
            );
        }
        if show_log && !log.is_empty() {
            ui.add_space(theme::GAP);
            ui.label(egui::RichText::new(tl("The build's last lines")).small().color(t.text_muted));
            egui::ScrollArea::vertical().max_height(160.0).id_salt("rebuild log").show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(log).monospace().small()).wrap().selectable(true));
            });
        }
        ui.add_space(theme::GAP * 2.0);
        ui.horizontal_wrapped(|ui| {
            if let (Some(id), Some(name)) = (plugin, name.or(plugin)) {
                if main_button(ui, t, &tf("Run {name} Isolated", &[("name", name)]), opened).clicked() {
                    asked = Some(Asked::Command("project.plugin.set", json!({"id": id, "mode": "isolated"})));
                }
                if plain_button(ui, &tf("Turn {name} Off", &[("name", name)])).clicked() {
                    asked = Some(Asked::Command("project.plugin.set", json!({"id": id, "on": false})));
                }
            }
            if !log.is_empty() {
                let label = if show_log { tl("Hide Details") } else { tl("Show Details") };
                if plain_button(ui, label).clicked() {
                    asked = Some(Asked::Details(!show_log));
                }
            }
            let close = plain_button(ui, tl("Close"));
            if plugin.is_none() && opened {
                close.request_focus();
            }
            if close.clicked() {
                asked = Some(Asked::Close);
            }
        });
        asked
    });
    if closed && asked.is_none() {
        return Some(Asked::Close);
    }
    asked
}

/// The rebuild's part of Project Settings > Modules > Plugins: whether the editor is the one the
/// project needs, with Rebuild Now or Restart Now (asking first), or how far the rebuild is.
pub(crate) fn section(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens) {
    let mut asked = None;
    match rebuild::state(&editor.session) {
        BuildState::Building { done, total, .. } => {
            bar(ui, done, total, ui.available_width());
            if plain_button(ui, tl("Cancel Rebuild")).on_hover_text(tl("Stop the rebuild; this editor keeps running as it is")).clicked() {
                asked = Some(Asked::Command("project.plugins.rebuildCancel", json!({})));
            }
        }
        _ => {
            let Some(need) = editor.rebuild.need.as_ref() else { return };
            if !need.needed {
                if !need.plugins.is_empty() {
                    para(ui, t.text_muted, &tf("This editor has the project's built-in plugins: {plugins}.", &[("plugins", &names(&need.names))]));
                }
                return;
            }
            let only_safe = need.reasons.iter().all(|r| r.why == Why::SafeStart);
            let (said, button) = if only_safe {
                (tl("The editor started safely: plugins chosen to run built in do not run until it starts as usual.").to_owned(), tl("Start as Usual…"))
            } else if let Some(why) = need.cannot_build.as_ref().filter(|_| !need.built) {
                (tf("Built-in plugins cannot run here: the editor cannot rebuild itself ({why}).", &[("why", why)]), tl("Show Why…"))
            } else if need.built {
                (tl("The editor this project needs is built: restart in it to run its built-in plugins.").to_owned(), tl("Restart Now…"))
            } else {
                (tl("The editor needs a rebuild to run this project's built-in plugins.").to_owned(), tl("Rebuild Now…"))
            };
            let line = ui.add(egui::Label::new(egui::RichText::new(said).color(t.warning)).wrap());
            ui.ctx().accesskit_node_builder(line.id, |node| node.set_live(egui::accesskit::Live::Polite));
            if plain_button(ui, button).on_hover_text(tl("Ask again what to do")).clicked() {
                editor.rebuild.answered = None;
                ui.ctx().data_mut(|d| d.remove::<String>(egui::Id::unique("editor rebuild shown")));
            }
        }
    }
    if let Some(asked) = asked {
        apply(editor, asked);
    }
}

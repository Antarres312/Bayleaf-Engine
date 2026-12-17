//! An export running in the background, and what it said when it finished. While it runs, how far
//! it is (its step, the parts of it done, the time it has taken) shows in the Export window, and in
//! the status bar while that window is closed; Cancel stops it in the steps that stop cleanly. When
//! it finishes, a notice in the window and one in the editor say how it went (read out by screen
//! readers), and on success the game's folder opens in the system's file manager unless the
//! person turned that off (Open the folder when done, kept in their personalization).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use bayleaf_engine::export::{Finished, Progress, Step};
use serde_json::Value;

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// An export running on a thread of its own.
pub(crate) struct Running {
    pub(crate) started: Instant,
    pub(crate) progress: Arc<Mutex<Progress>>,
    /// Set to stop the export.
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) answer: mpsc::Receiver<Result<Finished, bayleaf_engine::CommandError>>,
    /// It is a web export: what it builds is the game's web player with its plugins.
    pub(crate) web: bool,
}

impl Running {
    /// How far it is now.
    fn now(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

/// How the last export went, and how long it took.
pub(crate) enum Outcome {
    /// The game is in `folder`; `program` is its program (or page), shown in the file manager.
    Done { folder: String, program: PathBuf, took: Duration, bytes: Option<u64> },
    /// Cancel stopped it before it wrote the game's folder.
    Stopped { took: Duration },
    /// Why it failed, and the last lines of the build's log when it has one.
    Failed { why: String, log: String, took: Duration },
}

impl Outcome {
    /// A failure from its message: the reason on its first line, a build's log on the others.
    fn failed(message: &str, took: Duration) -> Self {
        let (why, log) = message.split_once('\n').unwrap_or((message, ""));
        Outcome::Failed { why: why.trim_end_matches(':').to_owned(), log: log.trim().to_owned(), took }
    }
}

/// The editor's exports: the one running, and how the last one went.
#[derive(Default)]
pub(crate) struct Exports {
    pub(crate) running: Option<Running>,
    pub(crate) last: Option<Outcome>,
    /// The editor shows the last outcome's notice until it is dismissed.
    pub(crate) notice: bool,
    /// The folders the editor asked the system to show, instead of showing them (tests).
    #[cfg(test)]
    pub(crate) opened: Vec<PathBuf>,
}

/// Starts an export with `project.export`'s params (`wait` aside): checked and settled now, then
/// written on a thread of its own while the editor stays in use. A refusal shows as its outcome.
pub(crate) fn start(editor: &mut Editor, params: &Value) {
    editor.exports.last = None;
    editor.exports.notice = false;
    let job = match bayleaf_engine::export::prepare(&editor.session, params) {
        Ok(job) => job,
        Err(error) => {
            let outcome = Outcome::failed(&crate::i18n::failure(&error), Duration::ZERO);
            finish(editor, outcome);
            return;
        }
    };
    let progress = Arc::new(Mutex::new(Progress::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, answer) = mpsc::channel();
    let (told, stopping) = (Arc::clone(&progress), Arc::clone(&stop));
    std::thread::spawn(move || {
        let mut report = |now: &Progress| {
            if let Ok(mut shared) = told.lock() {
                shared.clone_from(now);
            }
        };
        let _ = sender.send(bayleaf_engine::export::run(&job, &mut report, &stopping));
    });
    let web = params["platform"] == "web";
    editor.exports.running = Some(Running { started: Instant::now(), progress, stop, answer, web });
}

/// Takes the export's answer once it came: the outcome, the status bar's line, the console's, and
/// the game's folder opened when it succeeded and the person wants that.
pub(crate) fn poll(editor: &mut Editor, ctx: &egui::Context) {
    let Some(running) = &editor.exports.running else { return };
    let answer = match running.answer.try_recv() {
        Ok(answer) => Some(answer),
        Err(mpsc::TryRecvError::Disconnected) => None,
        Err(mpsc::TryRecvError::Empty) => {
            // The time taken goes on, and the progress with it.
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }
    };
    let took = running.started.elapsed();
    let asked_to_stop = running.stop.load(Ordering::Relaxed);
    editor.exports.running = None;
    let outcome = match answer {
        Some(Ok(finished)) => {
            finished.tell(&mut editor.session);
            let text = |key: &str| finished.result[key].as_str().unwrap_or_default().to_owned();
            Outcome::Done { folder: text("path"), program: PathBuf::from(text("program")), took, bytes: finished.result["bytes"].as_u64() }
        }
        Some(Err(_)) if asked_to_stop => Outcome::Stopped { took },
        Some(Err(error)) => Outcome::failed(&crate::i18n::failure(&error), took),
        None => Outcome::failed(tl("the export stopped without an answer"), took),
    };
    let open = matches!(outcome, Outcome::Done { .. }) && editor.personalization.open_export_folder;
    finish(editor, outcome);
    if open {
        open_folder(editor);
    }
}

/// Keeps `outcome` as the last one, shows its notice and says it in the status bar.
fn finish(editor: &mut Editor, outcome: Outcome) {
    editor.status = match &outcome {
        Outcome::Done { folder, .. } => tf("Exported to {path}", &[("path", folder)]),
        Outcome::Stopped { .. } => tl("Export cancelled").to_owned(),
        Outcome::Failed { why, .. } => tf("Not exported: {problem}", &[("problem", why)]),
    };
    editor.exports.last = Some(outcome);
    editor.exports.notice = true;
}

/// Shows the last export's game in the system's file manager: its program selected in its folder.
fn open_folder(editor: &mut Editor) {
    let Some(Outcome::Done { folder, program, .. }) = &editor.exports.last else { return };
    // A program not there yet (a native player still to build) leaves the folder to open.
    let (path, reveal) = if program.exists() { (program.clone(), true) } else { (PathBuf::from(folder), false) };
    #[cfg(test)]
    {
        let _ = reveal;
        editor.exports.opened.push(path);
    }
    #[cfg(not(test))]
    if let Err(error) = crate::project::system_open(&path, reveal) {
        editor.status = tf("Could not show {path}: {error}", &[("path", &path.display().to_string()), ("error", &error.to_string())]);
    }
}

/// The time an export took, in words.
fn took_text(took: Duration) -> String {
    let seconds = took.as_secs();
    if seconds < 60 {
        tn(seconds, "1 second", "{n} seconds")
    } else {
        tf("{minutes} min {seconds} s", &[("minutes", &(seconds / 60).to_string()), ("seconds", &(seconds % 60).to_string())])
    }
}

/// How far the export is, as a bar `width` wide: its step, and how many of its parts are done when
/// that is known. The bar's value is the part done.
fn bar(ui: &mut egui::Ui, progress: &Progress, width: f32) -> egui::Response {
    let known = progress.total > 0;
    let (done, total) = (progress.done.to_string(), progress.total.to_string());
    let text = match (progress.step, known) {
        (Step::Building, true) => tf("Building the game's player: {done} of {total} parts", &[("done", &done), ("total", &total)]),
        (Step::Building, false) => tl("Building the game's player: getting ready…").to_owned(),
        (step, true) => tf("{step}: {done} of {total}", &[("step", tl(step.label())), ("done", &done), ("total", &total)]),
        (step, false) => tf("{step}…", &[("step", tl(step.label()))]),
    };
    let fraction = if known { progress.done as f32 / progress.total as f32 } else { 0.0 };
    ui.add(egui::ProgressBar::new(fraction).desired_width(width).text(text).animate(!known))
}

/// While the Export window is closed: how far the export is, in the status bar. Clicked, it opens
/// the window.
pub(crate) fn status_indicator(editor: &mut Editor, ui: &mut egui::Ui) {
    if editor.export_window.is_some() {
        return;
    }
    let Some(running) = &editor.exports.running else { return };
    let progress = running.now();
    let took = took_text(running.started.elapsed());
    let shown = bar(ui, &progress, 260.0).interact(egui::Sense::click()).on_hover_text(tl("Show the export"));
    ui.label(egui::RichText::new(took).small().color(theme::tokens(ui).text_muted));
    if shown.clicked() {
        editor.export_window = Some(crate::export_window::ExportWindow::new(editor));
    }
}

/// In the Export window, below Export: how far a running export is with Cancel, whether the folder
/// opens when it is done, and how the last one went.
pub(crate) fn panel(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens) {
    if let Some(running) = &editor.exports.running {
        let progress = running.now();
        let stopping = running.stop.load(Ordering::Relaxed);
        ui.add_space(theme::GAP);
        bar(ui, &progress, ui.available_width());
        if !progress.doing.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(tf("Now: {what}", &[("what", &progress.doing)])).color(t.text_muted)).truncate());
        }
        ui.horizontal(|ui| {
            let took = tf("Time: {time}", &[("time", &took_text(running.started.elapsed()))]);
            ui.label(egui::RichText::new(took).color(t.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cancel = ui
                    .add_enabled(progress.step.can_stop() && !stopping, egui::Button::new(tl("Cancel")).min_size(egui::vec2(0.0, ROW_HEIGHT)))
                    .on_hover_text(tl("Stop the export; nothing is written to the game's folder"))
                    .on_disabled_hover_text(if stopping {
                        tl("Stopping…")
                    } else {
                        tl("The game's folder is being written, which cannot be stopped halfway")
                    });
                if cancel.clicked() {
                    running.stop.store(true, Ordering::Relaxed);
                }
            });
        });
        if stopping {
            ui.label(egui::RichText::new(tl("Stopping…")).color(t.text_muted));
        } else if progress.step == Step::Building {
            let said = if running.web {
                tl(
                    "The game's web player builds with its plugins; the first build takes many minutes. You can close this window: the status bar shows how far it is.",
                )
            } else {
                tl(
                    "The game's player builds with its Rust scripts; the first build takes several minutes. You can close this window: the status bar shows how far it is.",
                )
            };
            ui.add(egui::Label::new(egui::RichText::new(said).small().color(t.text_muted)).wrap());
        }
    }
    ui.add_space(theme::GAP);
    ui.checkbox(&mut editor.personalization.open_export_folder, tl("Open the folder when done"))
        .on_hover_text(tl("Show the game's folder in the system's file manager when the export succeeds"));
    let Some(outcome) = &editor.exports.last else { return };
    ui.add_space(theme::GAP);
    let asked = notice(ui, t, outcome, true, true);
    asked.apply(editor, ui.ctx());
}

/// What a notice's buttons asked for.
#[derive(Default)]
struct Asked {
    open: bool,
    copy: Option<String>,
    details: bool,
    dismiss: bool,
}

impl Asked {
    fn apply(self, editor: &mut Editor, ctx: &egui::Context) {
        if self.open {
            open_folder(editor);
        }
        if let Some(text) = self.copy {
            ctx.copy_text(text);
            editor.status = tl("The build's log is copied").to_owned();
        }
        if self.details && editor.export_window.is_none() {
            editor.export_window = Some(crate::export_window::ExportWindow::new(editor));
        }
        if self.dismiss {
            editor.exports.notice = false;
        }
    }
}

/// How `outcome` went, in words and not only in colour: a line read out when it appears (`live`),
/// then where the game is, how long it took and its size, or the build's log (`log`, the Export
/// window's), with buttons for what to do next.
fn notice(ui: &mut egui::Ui, t: &Tokens, outcome: &Outcome, live: bool, log: bool) -> Asked {
    let mut asked = Asked::default();
    let (said, color) = match outcome {
        Outcome::Done { folder, .. } => (tf("Export finished: the game is in {path}", &[("path", folder)]), t.text),
        Outcome::Stopped { .. } => (tl("Export cancelled: nothing was written to the game's folder").to_owned(), t.text),
        Outcome::Failed { why, .. } => (tf("Export failed: {problem}", &[("problem", why)]), t.error),
    };
    let line = ui.add(egui::Label::new(egui::RichText::new(said).strong().color(color)).wrap());
    if live {
        ui.ctx().accesskit_node_builder(line.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
    match outcome {
        Outcome::Done { took, bytes, .. } => {
            let took = took_text(*took);
            let details = match bytes {
                Some(bytes) => tf("Took {time}; {size} in all", &[("time", &took), ("size", &crate::file_inspector::file_size(*bytes))]),
                None => tf("Took {time}", &[("time", &took)]),
            };
            ui.label(egui::RichText::new(details).color(t.text_muted));
            asked.open = ui.button(tl("Open Folder")).on_hover_text(tl("Show the game in the system's file manager")).clicked();
        }
        Outcome::Stopped { took } => {
            ui.label(egui::RichText::new(tf("Took {time}", &[("time", &took_text(*took))])).color(t.text_muted));
        }
        Outcome::Failed { log: text, took, .. } => {
            // A refusal before it started took no time to speak of.
            if !took.is_zero() {
                ui.label(egui::RichText::new(tf("Took {time}", &[("time", &took_text(*took))])).color(t.text_muted));
            }
            if text.is_empty() {
                return asked;
            }
            if log {
                ui.label(egui::RichText::new(tl("The build's last lines")).small().color(t.text_muted));
                egui::ScrollArea::vertical().max_height(140.0).id_salt("export log").show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).monospace().small()).wrap().selectable(true));
                });
                if ui.button(tl("Copy Log")).on_hover_text(tl("Put the build's last lines on the clipboard")).clicked() {
                    asked.copy = Some(text.clone());
                }
            } else {
                asked.details = ui.button(tl("Show Log")).on_hover_text(tl("Open the Export window, which shows the build's last lines")).clicked();
            }
        }
    }
    asked
}

/// The last export's notice in the editor, at its lower right above the status bar, until it is
/// dismissed. It is read out when it appears unless the Export window, which says the same, is open.
pub(crate) fn toast(editor: &mut Editor, ctx: &egui::Context) {
    if !editor.exports.notice {
        return;
    }
    let Some(outcome) = &editor.exports.last else { return };
    let live = editor.export_window.is_none();
    let shown = egui::Area::new(egui::Id::unique("export notice"))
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
                    ui.set_max_width(360.0);
                    let mut asked = notice(ui, t, outcome, live, false);
                    ui.add_space(theme::GAP);
                    asked.dismiss = ui.button(tl("Dismiss")).on_hover_text(tl("Close this notice")).clicked();
                    asked
                })
                .inner
        });
    shown.inner.apply(editor, ctx);
}

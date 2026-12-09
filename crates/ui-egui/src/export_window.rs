//! The Export Game window: where a game goes (platform and folder), how its scripts run (the
//! script mode, saved per platform in the project's settings), and what `project.export.check`
//! says about the project for that choice, before `project.export` writes anything. It opens as a
//! window of its own, or inside the editor where a second window cannot open.

use bayleaf_engine::export::{Platform, ScriptMode};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

/// The window's choices and what the last check and export said.
pub(crate) struct ExportWindow {
    platform: Platform,
    mode: ScriptMode,
    folder: String,
    /// A player built for another system, for exporting there.
    player: String,
    /// The last check, for the platform and mode it was made for: its report, or why it failed.
    report: Option<(CheckedFor, Result<Value, String>)>,
    /// What the last export said: where it went, or why not.
    outcome: Option<Result<String, String>>,
}

/// A native player building in the background: the game's folder, how far the build is, and its
/// answer. The editor keeps it, so closing the Export window leaves the build going and its
/// progress in the status bar.
pub(crate) struct Building {
    pub(crate) path: String,
    pub(crate) progress: std::sync::Arc<std::sync::Mutex<bayleaf_engine::native_export::Progress>>,
    pub(crate) answer: std::sync::mpsc::Receiver<Result<(), String>>,
}

/// Takes the build's answer once it came: the status bar says how it went, and an open Export
/// window too.
pub(crate) fn poll_build(editor: &mut Editor, ctx: &egui::Context) {
    let Some(build) = &editor.native_build else { return };
    let outcome = match build.answer.try_recv() {
        Ok(result) => result.map(|()| build.path.clone()),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(tl("the build stopped without an answer").to_owned()),
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
    };
    editor.status = match &outcome {
        Ok(path) => tf("Exported to {path}", &[("path", path)]),
        Err(why) => tf("Not exported: {problem}", &[("problem", why.lines().next().unwrap_or_default())]),
    };
    if let Some(window) = editor.export_window.as_mut() {
        window.outcome = Some(outcome);
    }
    editor.native_build = None;
}

/// How far the build is, as a bar `width` wide saying how many parts of how many are built.
pub(crate) fn progress_bar(ui: &mut egui::Ui, build: &Building, width: f32) -> bayleaf_engine::native_export::Progress {
    let progress = build.progress.lock().map(|p| p.clone()).unwrap_or_default();
    let (fraction, text) = if progress.total == 0 {
        (0.0, tl("Building the game's player: getting ready…").to_owned())
    } else {
        let shown = [("done", progress.done.to_string()), ("total", progress.total.to_string())];
        let shown: Vec<(&str, &str)> = shown.iter().map(|(k, v)| (*k, v.as_str())).collect();
        (progress.done as f32 / progress.total as f32, tf("Building the game's player: {done} of {total} parts", &shown))
    };
    ui.add(egui::ProgressBar::new(fraction).desired_width(width).text(text).animate(progress.total == 0));
    progress
}

impl ExportWindow {
    /// The window for the open project, on this computer's system and the mode its settings choose.
    pub(crate) fn new(editor: &Editor) -> Self {
        let platform = Platform::current();
        let mode = bayleaf_engine::export::chosen_mode(&editor.session, platform);
        Self { platform, mode, folder: String::new(), player: String::new(), report: None, outcome: None }
    }
}

/// What a check was made for: the platform, the mode and the chosen player.
type CheckedFor = (Platform, ScriptMode, String);

/// Runs the check again when the choices changed since the last one.
fn refresh(editor: &mut Editor, window: &mut ExportWindow) {
    let wanted = (window.platform, window.mode, window.player.trim().to_owned());
    if window.report.as_ref().is_some_and(|(made, _)| *made == wanted) {
        return;
    }
    let params = check_params(window);
    let result = editor.registry.execute(&mut editor.session, "project.export.check", &params).map_err(|e| crate::i18n::failure(&e));
    window.report = Some((wanted, result));
}

/// The platform and mode, and a player for another system when one is chosen.
fn check_params(window: &ExportWindow) -> Value {
    let mut params = json!({ "platform": window.platform, "mode": window.mode });
    if (needs_player(window.platform) || window.platform == Platform::Web) && !window.player.trim().is_empty() {
        params["player"] = json!(window.player.trim());
    }
    params
}

/// Whether exporting for `platform` takes a player built there: another desktop system.
fn needs_player(platform: Platform) -> bool {
    platform != Platform::current() && platform != Platform::Web
}

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.export_window.take() else { return };
    refresh(editor, &mut window);
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("Export Game")).with_inner_size([560.0, 660.0]).with_min_inner_size([420.0, 420.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("export game"), builder, |ui, _| {
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            keep = false;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::tokens(ui).panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| body(editor, ui, &mut window, &mut keep));
        });
    });
    if keep {
        editor.export_window = Some(window);
    }
}

fn body(editor: &mut Editor, ui: &mut egui::Ui, window: &mut ExportWindow, keep: &mut bool) {
    let t = theme::tokens(ui);
    // Everything fits the window's width: long text wraps instead of widening it.
    ui.set_max_width(ui.available_width());
    // Where the game goes.
    theme::headed(t, "Platform").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Platform", |ui, label, width| {
            let shown = |p: Platform| {
                if p == Platform::current() {
                    tl(p.label()).to_owned()
                } else if p == Platform::Web {
                    tf("{platform} (in a browser)", &[("platform", tl(p.label()))])
                } else {
                    tf("{platform} (with a player built there)", &[("platform", tl(p.label()))])
                }
            };
            craft_ui::ComboBox::from_id_salt("export platform")
                .width(width)
                .selected_text(shown(window.platform))
                .show_ui(ui, |ui| {
                    for platform in Platform::ALL {
                        if ui.selectable_label(window.platform == platform, shown(platform)).clicked() && window.platform != platform {
                            window.platform = platform;
                            // A player chosen for one platform is not the one for another.
                            window.player.clear();
                            window.mode = bayleaf_engine::export::chosen_mode(&editor.session, platform);
                        }
                    }
                })
                .response
                .labelled_by(label);
        });
        // Another system's player: this computer cannot build one, so it is chosen.
        if needs_player(window.platform) {
            crate::value_editor::row(ui, t, "Player", |ui, label, width| {
                ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tl("Choose…")).clicked()
                        && let Some(path) = crate::dialog::FileDialog::new().set_title(tl("Choose the player built for that system")).pick_file()
                    {
                        window.player = path.display().to_string();
                    }
                    ui.add_sized(
                        [ui.available_width(), ROW_HEIGHT],
                        egui::TextEdit::singleline(&mut window.player).hint_text(tl("bayleaf-player built on that system")),
                    )
                    .labelled_by(label);
                });
            });
        }
        // The player for browsers: the one built with cargo xtask web-player, or a folder chosen here.
        if window.platform == Platform::Web {
            crate::value_editor::row(ui, t, "Player for browsers", |ui, label, width| {
                ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tl("Choose…")).clicked()
                        && let Some(path) =
                            crate::dialog::FileDialog::new().set_title(tl("Choose the folder the player for browsers was built into")).pick_folder()
                    {
                        window.player = path.display().to_string();
                    }
                    ui.add_sized(
                        [ui.available_width(), ROW_HEIGHT],
                        egui::TextEdit::singleline(&mut window.player).hint_text(tl("the one built with cargo xtask web-player")),
                    )
                    .labelled_by(label);
                });
            });
        }
    });
    ui.add_space(theme::SECTION_GAP);

    // How its scripts run, saved for the platform in the project's settings.
    theme::headed(t, "Scripts").show(ui, |ui| {
        for mode in ScriptMode::ALL {
            let title = if mode.available_for(window.platform) {
                tl(mode.label()).to_owned()
            } else {
                tf("{mode} (not available here)", &[("mode", tl(mode.label()))])
            };
            let picked = ui.horizontal(|ui| {
                let picked = ui.radio(window.mode == mode, title.as_str()).clicked();
                crate::hint::info(ui, &title, tl(mode.summary()));
                picked
            });
            if picked.inner && window.mode != mode {
                window.mode = mode;
                save_mode(editor, window.platform, mode);
            }
        }
    });
    ui.add_space(theme::SECTION_GAP);

    // What the check says about this choice.
    theme::headed(t, "Check").show(ui, |ui| match &window.report {
        Some((_, Ok(report))) => report_ui(ui, t, report),
        Some((_, Err(why))) => {
            ui.add(egui::Label::new(egui::RichText::new(tf("The check could not run: {problem}", &[("problem", why)])).color(t.error)).wrap());
        }
        None => {}
    });
    if ui.button(tl("Check Again")).on_hover_text(tl("Look at the project again, after changing it")).clicked() {
        window.report = None;
        refresh(editor, window);
    }
    ui.add_space(theme::SECTION_GAP);

    // Where to, and the export itself.
    let ready = matches!(&window.report, Some((_, Ok(report))) if report["ready"] == true) && editor.native_build.is_none();
    theme::headed(t, "Export").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Folder", |ui, label, width| {
            ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tl("Choose…")).clicked()
                    && let Some(path) = crate::dialog::FileDialog::new().set_title(tl("Choose the folder to export the game into")).pick_folder()
                {
                    window.folder = path.display().to_string();
                }
                ui.add_sized(
                    [ui.available_width(), ROW_HEIGHT],
                    egui::TextEdit::singleline(&mut window.folder).hint_text(tl("A folder the game's own folder goes into")),
                )
                .labelled_by(label);
            });
        });
        ui.add_space(theme::GAP);
        ui.horizontal(|ui| {
            let can = ready && !window.folder.trim().is_empty();
            let export = ui
                .add_enabled(can, egui::Button::new(egui::RichText::new(tl("Export")).color(t.on_accent)).fill(t.accent))
                .on_disabled_hover_text(tl("Choose a folder, and fix the errors the check lists"));
            if export.clicked() {
                // A native player builds for minutes: the export returns when it can start, and it
                // builds in the background while the editor stays in use.
                let mut params = check_params(window);
                params["folder"] = json!(window.folder.trim());
                params["wait"] = json!(false);
                match editor.registry.execute(&mut editor.session, "project.export", &params) {
                    Ok(result) => {
                        let path = result["path"].as_str().unwrap_or_default().to_owned();
                        // Native mode: the player still to build (`build` is null otherwise).
                        match serde_json::from_value::<bayleaf_engine::native_export::NativeBuild>(result["build"].clone()) {
                            Ok(plan) => {
                                let (sender, answer) = std::sync::mpsc::channel();
                                let progress = std::sync::Arc::new(std::sync::Mutex::new(bayleaf_engine::native_export::Progress::default()));
                                let told = std::sync::Arc::clone(&progress);
                                std::thread::spawn(move || {
                                    let mut report = |now: &bayleaf_engine::native_export::Progress| {
                                        if let Ok(mut shared) = told.lock() {
                                            *shared = now.clone();
                                        }
                                    };
                                    let _ = sender.send(bayleaf_engine::native_export::build_reporting(&plan, &mut report));
                                });
                                editor.native_build = Some(Building { path, progress, answer });
                                window.outcome = None;
                            }
                            Err(_) => window.outcome = Some(Ok(path)),
                        }
                    }
                    Err(e) => window.outcome = Some(Err(e.to_string())),
                }
                // The project may have changed meanwhile; check it again.
                window.report = None;
            }
            if ui.button(tl("Close")).clicked() {
                *keep = false;
            }
        });
        if let Some(build) = &editor.native_build {
            ui.add_space(theme::GAP);
            let progress = progress_bar(ui, build, ui.available_width());
            if !progress.doing.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(tf("Now: {what}", &[("what", &progress.doing)])).color(t.text_muted)).truncate());
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(tl("The game's player builds with its Rust scripts; the first build takes several minutes. You can close this window: the status bar shows how far it is."))
                        .color(t.text),
                )
                .wrap(),
            );
        }
        match &window.outcome {
            Some(Ok(path)) => {
                ui.add(egui::Label::new(egui::RichText::new(tf("Exported to {path}", &[("path", path)])).color(t.text)).wrap());
            }
            Some(Err(why)) => {
                ui.add(egui::Label::new(egui::RichText::new(tf("Not exported: {problem}", &[("problem", why)])).color(t.error)).wrap());
            }
            None => {}
        }
    });
}

/// The check's verdict, its findings (each says what it is in words, not only in colour) and how
/// each script would run.
fn report_ui(ui: &mut egui::Ui, t: &theme::Tokens, report: &Value) {
    let findings = report["findings"].as_array().cloned().unwrap_or_default();
    let errors = findings.iter().filter(|f| f["severity"] == "error").count() as u64;
    let verdict = if report["ready"] == true {
        tl("Ready to export.").to_owned()
    } else {
        crate::i18n::tn(errors, "Not ready: 1 error to fix.", "Not ready: {n} errors to fix.")
    };
    ui.label(egui::RichText::new(verdict).strong());
    for finding in &findings {
        let (word, color) = match finding["severity"].as_str() {
            Some("error") => (tl("Error"), t.error),
            Some("warning") => (tl("Warning"), t.warning),
            _ => (tl("Note"), t.text_muted),
        };
        let message = finding["message"].as_str().unwrap_or_default();
        ui.add(egui::Label::new(egui::RichText::new(format!("{word}: {message}")).color(color)).wrap());
    }
    let scripts = report["scripts"].as_array().cloned().unwrap_or_default();
    if !scripts.is_empty() {
        ui.add_space(theme::GAP);
        ui.label(egui::RichText::new(tl("How each script would run")).small().color(t.text_muted));
        // One script a line or two: its path, then how it runs, wrapped to the window (a grid does not
        // wrap, and long notes would widen the window).
        for script in &scripts {
            let runs = serde_json::from_value::<ScriptMode>(script["runs"].clone()).map(|m| tl(m.label()).to_owned()).unwrap_or_default();
            let note = script["note"].as_str().unwrap_or_default();
            let how = if note.is_empty() { runs } else { format!("{runs}: {}", tl(note)) };
            let path = script["path"].as_str().unwrap_or_default();
            ui.add(egui::Label::new(egui::RichText::new(format!("{path}: {how}"))).wrap());
        }
    }
    ui.label(egui::RichText::new(tf("{files} files go with the game.", &[("files", &report["files"].to_string())])).small().color(t.text_muted));
}

/// Keeps the mode for the platform in the project's settings, so the next export starts with it.
fn save_mode(editor: &mut Editor, platform: Platform, mode: ScriptMode) {
    let mut settings = bayleaf_engine::project_cmds::settings_of(&editor.session);
    settings.game.script_modes.insert(platform, mode);
    if editor.dispatch("project.settings.set", &json!({ "settings": settings }), None).is_some() {
        // The Project Settings panel reads them again.
        crate::project_settings::forget(editor);
    }
}

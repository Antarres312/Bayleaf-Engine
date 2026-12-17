//! The Export Game window, laid out as New Project is. Across the top, four tabs: Platform, a tile
//! for each system the game can go to (and the player for another system or for browsers); Scenes,
//! which scenes go with the game and which one it starts with; Scripts, how its scripts run; and
//! Check, what `project.export.check` says about these choices. The scenes and the script mode are
//! kept in the project's settings (`game.scenes`, `game.startScene`, `game.scriptModes`). On the
//! right, what the chosen tab's item is, then the verdict, the folder and Export. It opens as a
//! window of its own, or inside the editor where a second window cannot open. A web game whose
//! plugins run built in takes a web player of its own, built with them: when that is not built yet,
//! Export first asks (Build Now or Later), as the editor asks before it rebuilds itself.

use bayleaf_engine::export::{Platform, ScriptMode};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// What the left of the window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Platform,
    Scenes,
    Scripts,
    Check,
}

/// The window's choices and what the last check and export said.
pub(crate) struct ExportWindow {
    tab: Tab,
    platform: Platform,
    mode: ScriptMode,
    folder: String,
    /// A player built for another system, for exporting there.
    player: String,
    /// The last check, for the platform and mode it was made for: its report, or why it failed.
    report: Option<(CheckedFor, Result<Value, String>)>,
    /// The game takes every scene, also ones added later (no `game.scenes` list), as the last check
    /// found the settings.
    every_scene: bool,
    /// The project names a scene for the game to start with (`game.startScene`), as the last check
    /// found the settings; else the game starts with the main scene.
    start_chosen: bool,
    /// The scene the details show on the Scenes tab: the one last ticked, chosen or reached.
    scene: Option<String>,
    /// Export asked to build the game's web player with its plugins first: the question is open.
    ask_build: bool,
    /// What the last mend a finding offered did, read out when it changes.
    said: String,
}

impl ExportWindow {
    /// The window for the open project, on this computer's system and the mode its settings choose.
    pub(crate) fn new(editor: &Editor) -> Self {
        let platform = Platform::current();
        let mode = bayleaf_engine::export::chosen_mode(&editor.session, platform);
        Self {
            tab: Tab::Platform,
            platform,
            mode,
            folder: String::new(),
            player: String::new(),
            report: None,
            every_scene: true,
            start_chosen: false,
            scene: None,
            ask_build: false,
            said: String::new(),
        }
    }
}

/// What a check was made for: the platform, the mode and the chosen player.
type CheckedFor = (Platform, ScriptMode, String);

/// Width of the details, the verdict, the folder and Export, on the right.
const SIDE_WIDTH: f32 = 300.0;
/// A platform's tile.
const TILE: egui::Vec2 = egui::vec2(168.0, 84.0);
/// The verdict, the folder and Export, before they are first drawn.
const EXPORT_HEIGHT: f32 = 170.0;

/// Runs the check again when the choices changed since the last one.
fn refresh(editor: &mut Editor, window: &mut ExportWindow) {
    let wanted = (window.platform, window.mode, window.player.trim().to_owned());
    if window.report.as_ref().is_some_and(|(made, _)| *made == wanted) {
        return;
    }
    let params = check_params(window);
    let result = editor.registry.execute(&mut editor.session, "project.export.check", &params).map_err(|e| crate::i18n::failure(&e));
    window.report = Some((wanted, result));
    let game = bayleaf_engine::project_cmds::settings_of(&editor.session).game;
    window.every_scene = game.scenes.is_none();
    window.start_chosen = !game.start_scene.is_empty();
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

/// The last check's report, when it ran.
fn report(window: &ExportWindow) -> Option<&Value> {
    match &window.report {
        Some((_, Ok(report))) => Some(report),
        _ => None,
    }
}

/// How many errors the last check found.
fn errors(report: &Value) -> u64 {
    report["findings"].as_array().map_or(0, |f| f.iter().filter(|f| f["severity"] == "error").count() as u64)
}

/// One scene of the project as the last check saw it.
struct SceneRow {
    path: String,
    included: bool,
    start: bool,
}

fn scene_rows(window: &ExportWindow) -> Vec<SceneRow> {
    let Some(report) = report(window) else { return Vec::new() };
    report["scenes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| SceneRow { path: s["path"].as_str().unwrap_or_default().to_owned(), included: s["included"] == true, start: s["start"] == true })
        .collect()
}

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.export_window.take() else { return };
    refresh(editor, &mut window);
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("Export Game")).with_inner_size([900.0, 600.0]).with_min_inner_size([680.0, 460.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("export game"), builder, |ui, _| {
        // Escape closes the question first, when it is open.
        if ui.ctx().input(|i| i.viewport().close_requested() || (!window.ask_build && i.key_pressed(egui::Key::Escape))) {
            keep = false;
        }
        let t = theme::tokens(ui);
        egui::Panel::top("export tabs")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 0 }))
            .show(ui, |ui| tabs(ui, t, &mut window));
        egui::Panel::right("export side")
            .resizable(false)
            .exact_size(SIDE_WIDTH)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                // The details scroll in what the verdict and Export leave (their height as last
                // drawn), so those stay in sight at the bottom and the keyboard still reaches them
                // in reading order.
                let kept = ui.scope_id().with("export height");
                let below = ui.ctx().data(|d| d.get_temp::<f32>(kept)).unwrap_or(EXPORT_HEIGHT);
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - below).max(ROW_HEIGHT * 3.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| details(ui, t, &window));
                let spare = ui.available_height() - below;
                if spare > 0.0 {
                    ui.add_space(spare);
                }
                let top = ui.cursor().top();
                export_and_close(editor, ui, t, &mut window, &mut keep);
                let height = ui.cursor().top() - top;
                if (height - below).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(kept, height));
                    // Laid out again before anything is shown, so Export never leaves the window.
                    ui.ctx().request_discard("the Export window's lower part changed height");
                }
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // Everything fits the width: long text wraps instead of widening the window.
                ui.set_max_width(ui.available_width());
                match window.tab {
                    Tab::Platform => platforms(editor, ui, t, &mut window),
                    Tab::Scenes => scenes(editor, ui, t, &mut window),
                    Tab::Scripts => scripts(editor, ui, &mut window),
                    Tab::Check => check(editor, ui, t, &mut window),
                }
            });
        });
        build_question(editor, ui.ctx(), &mut window);
    });
    if keep {
        editor.export_window = Some(window);
    }
}

/// Platform, Scenes, Scripts and Check, as tabs along the top. Check says how many errors it found.
fn tabs(ui: &mut egui::Ui, t: &Tokens, window: &mut ExportWindow) {
    let found = report(window).map_or(0, errors);
    let check = if found == 0 { tl("Check").to_owned() } else { tn(found, "Check: 1 error", "Check: {n} errors") };
    ui.horizontal(|ui| {
        for (tab, label) in
            [(Tab::Platform, tl("Platform").to_owned()), (Tab::Scenes, tl("Scenes").to_owned()), (Tab::Scripts, tl("Scripts").to_owned()), (Tab::Check, check)]
        {
            let chosen = window.tab == tab;
            let color = if tab == Tab::Check && found > 0 {
                t.error
            } else if chosen {
                t.text
            } else {
                t.text_muted
            };
            let text = egui::RichText::new(&label).size(15.0).color(color);
            let response = ui.add(egui::Button::new(text).frame(false).min_size(egui::vec2(0.0, ROW_HEIGHT + 6.0)));
            // The chosen tab is underlined as well as brighter.
            if chosen {
                let r = response.rect;
                ui.painter().line_segment([egui::pos2(r.left(), r.bottom()), egui::pos2(r.right(), r.bottom())], egui::Stroke::new(2.0, t.accent));
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, &label));
            if response.clicked() {
                window.tab = tab;
            }
            ui.add_space(8.0);
        }
    });
}

/// How a platform is reached from this computer, in a few words.
fn platform_note(platform: Platform) -> &'static str {
    if platform == Platform::current() {
        "This computer"
    } else if platform == Platform::Web {
        "In a browser"
    } else {
        "With a player built there"
    }
}

/// A tile for each platform: its name and how it is reached. The chosen one is outlined. Below, the
/// player another system or browsers need.
fn platforms(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ExportWindow) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        ui.horizontal_wrapped(|ui| {
            for platform in Platform::ALL {
                let chosen = window.platform == platform;
                let (rect, response) = ui.allocate_exact_size(TILE, egui::Sense::click());
                let fill = if chosen {
                    t.surface_active
                } else if response.hovered() {
                    t.surface_hover
                } else {
                    t.surface
                };
                let painter = ui.painter();
                painter.rect_filled(rect, theme::CARD_RADIUS, fill);
                let outline = if chosen { egui::Stroke::new(2.0, t.accent) } else { egui::Stroke::new(1.0, t.divider) };
                painter.rect_stroke(rect, theme::CARD_RADIUS, outline, egui::StrokeKind::Inside);
                if response.has_focus() {
                    painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
                }
                let at = rect.left_top() + egui::vec2(12.0, 14.0);
                painter.text(at, egui::Align2::LEFT_TOP, tl(platform.label()), egui::FontId::proportional(16.0), t.text);
                painter.text(at + egui::vec2(0.0, 26.0), egui::Align2::LEFT_TOP, tl(platform_note(platform)), egui::FontId::proportional(11.0), t.text_muted);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, tl(platform.label())));
                if response.clicked() && !chosen {
                    window.platform = platform;
                    // A player chosen for one platform is not the one for another.
                    window.player.clear();
                    window.mode = bayleaf_engine::export::chosen_mode(&editor.session, platform);
                }
            }
        });
    });
    ui.add_space(theme::SECTION_GAP);
    // Another system's player: this computer cannot build one, so it is chosen.
    let (label, title, hint, folder) = if needs_player(window.platform) {
        ("Player", "Choose the player built for that system", "bayleaf-player built on that system", false)
    } else if window.platform == Platform::Web {
        ("Player for browsers", "Choose the folder the player for browsers was built into", "the one built with cargo xtask web-player", true)
    } else {
        return;
    };
    crate::value_editor::row(ui, t, label, |ui, label, width| {
        ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tl("Choose…")).clicked() {
                let dialog = crate::dialog::FileDialog::new().set_title(tl(title));
                if let Some(path) = if folder { dialog.pick_folder() } else { dialog.pick_file() } {
                    window.player = path.display().to_string();
                }
            }
            ui.add_sized([ui.available_width(), ROW_HEIGHT], egui::TextEdit::singleline(&mut window.player).hint_text(tl(hint))).labelled_by(label);
        });
    });
}

/// Every scene of the project: a box to tick for each one that goes with the game, and which one
/// starts it. With Every Scene ticked the game takes them all, also ones added later.
fn scenes(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ExportWindow) {
    if report(window).is_none() {
        ui.add(egui::Label::new(egui::RichText::new(tl("The scenes show once the check has run; see Check.")).color(t.text_muted)).wrap());
        return;
    }
    let rows = scene_rows(window);
    if rows.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(tl("The project has no scenes yet.")).color(t.text_muted)).wrap());
        return;
    }
    let mut every = window.every_scene;
    let all = ui.checkbox(&mut every, tl("Every scene, also ones added later"));
    if all.changed() {
        // Unticked, the list starts as every scene there is now.
        let list = (!every).then(|| rows.iter().map(|r| r.path.clone()).collect());
        save_game(editor, window, |game| game.scenes = list);
    }
    ui.add_space(theme::GAP * 2.0);
    for row in &rows {
        let shown = window.scene.as_deref() == Some(row.path.as_str());
        let tile = egui::UiBuilder::new().id_salt(("scene tile", &row.path)).sense(egui::Sense::CLICK);
        let mut picked = false;
        let scope = ui.scope_builder(tile, |ui| {
            egui::Frame::new()
                .fill(if shown { t.surface_active } else { t.surface })
                .corner_radius(theme::SECTION_RADIUS)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let mut included = row.included;
                        // The start scene always goes, and with Every Scene ticked so does each one.
                        let ticked = ui.add_enabled(!every && !row.start, egui::Checkbox::new(&mut included, &row.path)).on_disabled_hover_text(if row.start {
                            tl("The game starts with it, so it always goes")
                        } else {
                            tl("Every scene goes")
                        });
                        if ticked.changed() {
                            let list = rows.iter().filter(|r| if r.path == row.path { included } else { r.included }).map(|r| r.path.clone()).collect();
                            save_game(editor, window, |game| game.scenes = Some(list));
                        }
                        picked |= ticked.clicked() || ticked.gained_focus();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let start = ui.radio(row.start, tl("Start"));
                            // Its name says which scene it starts with, as every row has one.
                            start.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, row.start, format!("{} {}", tl("Start"), row.path)));
                            if start.clicked() && !row.start {
                                let path = row.path.clone();
                                save_game(editor, window, |game| {
                                    if let Some(list) = game.scenes.as_mut()
                                        && !list.contains(&path)
                                    {
                                        list.push(path.clone());
                                    }
                                    game.start_scene = path;
                                });
                            }
                            picked |= start.clicked() || start.gained_focus();
                        });
                    });
                })
        });
        if picked || scope.response.clicked() {
            window.scene = Some(row.path.clone());
        }
        ui.add_space(theme::GAP);
    }
}

/// The script modes, each with what it gives and what it gives up.
fn scripts(editor: &mut Editor, ui: &mut egui::Ui, window: &mut ExportWindow) {
    for mode in ScriptMode::ALL {
        let title =
            if mode.available_for(window.platform) { tl(mode.label()).to_owned() } else { tf("{mode} (not available here)", &[("mode", tl(mode.label()))]) };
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
}

/// What the check says about these choices, and a way to look again after changing the project.
fn check(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ExportWindow) {
    let mut fix = None;
    if !window.said.is_empty() {
        let said = ui.add(egui::Label::new(egui::RichText::new(&window.said).color(t.text)).wrap());
        ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
    match &window.report {
        Some((_, Ok(report))) => fix = report_ui(ui, t, report),
        Some((_, Err(why))) => {
            ui.add(egui::Label::new(egui::RichText::new(tf("The check could not run: {problem}", &[("problem", why)])).color(t.error)).wrap());
        }
        None => {}
    }
    ui.add_space(theme::GAP);
    if ui.button(tl("Check Again")).on_hover_text(tl("Look at the project again, after changing it")).clicked() {
        window.report = None;
        refresh(editor, window);
    }
    // A finding's mend runs as its command; then the project is looked at again.
    if let Some((command, params)) = fix {
        if let Some(result) = editor.dispatch(&command, &params, None) {
            let copied = result["copied"].as_array().map_or(0, |c| c.iter().filter(|c| c["new"] == true).count()) as u64;
            // A full path into the project is only named afresh, with nothing copied.
            let said = if copied == 0 {
                tl("The project names the files from its own folder now").to_owned()
            } else {
                tn(copied, "Copied 1 file into the project", "Copied {n} files into the project")
            };
            editor.status.clone_from(&said);
            window.said = said;
        }
        window.report = None;
        refresh(editor, window);
    }
}

/// What the chosen tab's item is.
fn details(ui: &mut egui::Ui, t: &Tokens, window: &ExportWindow) {
    ui.set_max_width(ui.available_width());
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
    };
    let heading = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).size(17.0).color(t.text)).wrap());
    };
    match window.tab {
        Tab::Platform => {
            heading(ui, tl(window.platform.label()));
            muted(ui, tl(platform_note(window.platform)));
            ui.add_space(theme::GAP);
            let about = if window.platform == Platform::Web {
                "A page with the player for browsers and the game's files, to put on a web server."
            } else if needs_player(window.platform) {
                "This computer cannot build a player for that system: choose one built there (cargo build -p bayleaf-player)."
            } else {
                "A folder with the game's program and its files, for this computer's system."
            };
            ui.add(egui::Label::new(tl(about)).wrap());
            ui.add_space(theme::GAP * 2.0);
            muted(ui, &tf("Scripts: {mode}", &[("mode", tl(window.mode.label()))]));
        }
        Tab::Scenes => {
            let rows = scene_rows(window);
            match window.scene.as_deref().and_then(|s| rows.iter().find(|r| r.path == s)) {
                Some(row) => {
                    heading(ui, &row.path);
                    let state = if row.start {
                        tl("The game starts with it")
                    } else if row.included {
                        tl("Goes with the game")
                    } else {
                        tl("Left out of the game")
                    };
                    muted(ui, state);
                }
                None => heading(ui, tl("Scenes")),
            }
            ui.add_space(theme::GAP);
            ui.add(
                egui::Label::new(tl("Only the scenes ticked go with the game, so a script cannot load one left out; the check names files that do.")).wrap(),
            );
            ui.add_space(theme::GAP * 2.0);
            let going = rows.iter().filter(|r| r.included).count() as u64;
            muted(ui, &tf("{going} of {total} scenes go with the game", &[("going", &going.to_string()), ("total", &rows.len().to_string())]));
            if !window.start_chosen {
                muted(ui, tl("Until a scene is chosen to start with, the game starts with the project's main scene."));
            }
        }
        Tab::Scripts => {
            heading(ui, tl(window.mode.label()));
            if !window.mode.available_for(window.platform) {
                ui.add(egui::Label::new(egui::RichText::new(tl("Not available for this platform here.")).small().color(t.warning)).wrap());
            }
            ui.add_space(theme::GAP);
            ui.add(egui::Label::new(tl(window.mode.summary())).wrap());
            ui.add_space(theme::GAP * 2.0);
            muted(ui, tl("The choice is kept in the project's settings for each platform."));
        }
        Tab::Check => {
            heading(ui, tl("Check"));
            ui.add_space(theme::GAP);
            ui.add(
                egui::Label::new(tl(
                    "What would stop the export, and what to know, for the chosen platform, scenes and script mode. Nothing is written until Export.",
                ))
                .wrap(),
            );
        }
    }
}

/// The verdict, the folder, Export and Close; how far a running export is, and what the last one
/// said (`crate::export_progress`).
fn export_and_close(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ExportWindow, keep: &mut bool) {
    ui.separator();
    let ready = report(window).is_some_and(|r| r["ready"] == true);
    let verdict = match &window.report {
        Some((_, Ok(report))) if ready => egui::RichText::new(tl("Ready to export.")).color(t.text),
        Some((_, Ok(report))) => egui::RichText::new(tn(errors(report), "Not ready: 1 error to fix.", "Not ready: {n} errors to fix.")).color(t.error),
        Some((_, Err(_))) => egui::RichText::new(tl("The check could not run.")).color(t.error),
        None => egui::RichText::new(tl("Checking…")).color(t.text_muted),
    };
    ui.add(egui::Label::new(verdict.strong()).wrap());
    if !ready && window.report.is_some() && window.tab != Tab::Check && ui.link(tl("See what to fix")).clicked() {
        window.tab = Tab::Check;
    }
    ui.add_space(theme::GAP);
    // The side is narrow, so the folder's name is above its field, which takes the whole width.
    let label = ui.label(egui::RichText::new(tl("Folder")).color(t.text_muted)).id;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
    ui.add_space(theme::GAP * 2.0);
    ui.horizontal(|ui| {
        let can = ready && editor.exports.running.is_none() && !window.folder.trim().is_empty();
        let export = ui
            .add_enabled(
                can,
                egui::Button::new(egui::RichText::new(tl("Export")).color(t.on_accent)).fill(t.accent).min_size(egui::vec2(96.0, ROW_HEIGHT + 4.0)),
            )
            .on_disabled_hover_text(tl("Choose a folder, and fix the errors the check lists"));
        if export.clicked() {
            if report(window).is_some_and(|r| r["webPlayer"]["needed"] == true) {
                // Never a long build unasked.
                window.ask_build = true;
            } else {
                start_export(editor, window, false);
            }
        }
        if ui.add(egui::Button::new(tl("Close")).min_size(egui::vec2(0.0, ROW_HEIGHT + 4.0))).clicked() {
            *keep = false;
        }
    });
    crate::export_progress::panel(editor, ui, t);
}

/// Exports with the window's choices, in the background: the window and the status bar show how
/// far it is, and a notice how it went. `build`: build the game's web player with its plugins
/// first, when it is not built yet.
fn start_export(editor: &mut Editor, window: &mut ExportWindow, build: bool) {
    let mut params = check_params(window);
    params["folder"] = json!(window.folder.trim());
    if build {
        params["build"] = json!(true);
    }
    crate::export_progress::start(editor, &params);
    // The project may have changed meanwhile; check it again.
    window.report = None;
}

/// The question before a web export builds the game's web player with its built-in plugins (the
/// check's `webPlayer`): why it is needed, how long it takes, Build Now (export with `build: true`)
/// or Later (nothing is exported; Export asks again).
fn build_question(editor: &mut Editor, ctx: &egui::Context, window: &mut ExportWindow) {
    if !window.ask_build {
        return;
    }
    let need = report(window).map(|r| r["webPlayer"].clone()).unwrap_or_default();
    let list = |key: &str| -> Vec<String> { need[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect() };
    let (names, reasons) = (list("names"), list("reasons"));
    let title = tl("Build the game's web player with its plugins?");
    let key = format!("web player {}", need["set"]);
    let (asked, closed) = crate::rebuild_view::dialog(ctx, &key, title, |ui, t, opened| {
        use crate::rebuild_view::{main_button, para, plain_button};
        for reason in &reasons {
            para(ui, t.text, reason);
        }
        ui.add_space(theme::GAP);
        let said = crate::i18n::tn(
            names.len() as u64,
            "{plugins} runs built in, so the game takes a web player of its own with it compiled in. It is built with Rust: the first build takes many minutes, and later exports use it as it is kept. You can keep working meanwhile; Cancel in this window stops it.",
            "{plugins} run built in, so the game takes a web player of its own with them compiled in. It is built with Rust: the first build takes many minutes, and later exports use it as it is kept. You can keep working meanwhile; Cancel in this window stops it.",
        );
        para(ui, t.text_muted, &craft_i18n::fmt(&said, &[("plugins", &names.join(", "))]));
        ui.add_space(theme::GAP * 2.0);
        let mut asked = None;
        ui.horizontal(|ui| {
            if main_button(ui, t, tl("Build Now"), opened).on_hover_text(tl("Build the game's web player with its plugins, then export the game")).clicked() {
                asked = Some(true);
            }
            if plain_button(ui, tl("Later")).on_hover_text(tl("Export nothing now; Export asks again")).clicked() {
                asked = Some(false);
            }
        });
        asked
    });
    match asked {
        Some(true) => {
            window.ask_build = false;
            start_export(editor, window, true);
        }
        Some(false) => window.ask_build = false,
        None if closed => window.ask_build = false,
        None => {}
    }
}

/// The check's verdict, its findings (each says what it is in words, not only in colour, and a
/// finding a command mends has a button that runs it) and how each script would run. Gives the
/// command a button asked for, with its params.
fn report_ui(ui: &mut egui::Ui, t: &theme::Tokens, report: &Value) -> Option<(String, Value)> {
    let mut fix = None;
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
        if let Some(command) = finding["fix"]["command"].as_str() {
            let label = crate::i18n::tid(command, "Copy Into Project");
            let what = finding["fix"]["params"]["path"].as_str().unwrap_or_default();
            let button = ui.button(label).on_hover_text(tl("Copy the file into the project and name the copy instead"));
            // Its name starts with what it shows, then says which file, as several may show.
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{label}: {what}")));
            if button.clicked() {
                fix = Some((command.to_owned(), finding["fix"]["params"].clone()));
            }
        }
    }
    // Every file named from outside at once.
    let outside = findings.iter().filter(|f| f["fix"]["command"] == bayleaf_engine::outside_files::BRING_IN).count();
    if outside > 1 && ui.button(tl("Copy All Into Project")).on_hover_text(tl("Copy every file the project names outside its folder into it")).clicked() {
        fix = Some((bayleaf_engine::outside_files::BRING_IN.to_owned(), json!({})));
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
    fix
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

/// Changes the game's settings (its scenes) in the project's settings, then checks again.
fn save_game(editor: &mut Editor, window: &mut ExportWindow, change: impl FnOnce(&mut bayleaf_engine::project_cmds::GameSettings)) {
    let mut settings = bayleaf_engine::project_cmds::settings_of(&editor.session);
    change(&mut settings.game);
    if editor.dispatch("project.settings.set", &json!({ "settings": settings }), None).is_some() {
        crate::project_settings::forget(editor);
    }
    window.report = None;
}

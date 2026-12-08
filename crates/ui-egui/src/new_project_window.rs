//! The New Project window. Across the top, two tabs: Presets, a tile for each starting point (which
//! scene the project starts with, which modules it turns on and whether its sample game comes too),
//! and Modules, the list of modules to turn on. On the right, what the chosen tile or module is,
//! then the project's name and the folder it goes in, and Create, which makes it with
//! `project.new`. It opens as a window of its own, or inside the editor where a second window
//! cannot open.

use bayleaf_engine::modules::{MODULES, Module, STARTS, Start, StartScene};
use serde_json::json;

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// What the left of the window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Presets,
    Modules,
}

/// The window's choices and why the last try did not make the project.
pub(crate) struct NewProjectWindow {
    name: String,
    /// The folder the project's own folder goes in.
    location: String,
    start: &'static Start,
    /// The modules to turn on, by id, in the manifest's order.
    modules: Vec<&'static str>,
    /// Adds the starting point's sample game, where it has one.
    sample: bool,
    problem: Option<String>,
    /// Puts the keyboard in the name field when the window opens.
    focus_name: bool,
    tab: Tab,
    /// The module the details show on the Modules tab: the one last ticked or reached.
    module: &'static Module,
}

impl NewProjectWindow {
    /// The usual starting point, in the folder the open project is in, if one is open.
    pub(crate) fn new(editor: &Editor) -> Self {
        let location = editor.session.project_dir().and_then(|dir| dir.parent().map(|p| p.display().to_string())).unwrap_or_default();
        let start = &STARTS[0];
        Self {
            name: tl("My Game").to_owned(),
            location,
            start,
            modules: start.modules.to_vec(),
            sample: false,
            problem: None,
            focus_name: true,
            tab: Tab::Presets,
            module: &MODULES[0],
        }
    }

    /// Where the project would go: its own folder, named after it, in the chosen folder.
    fn folder(&self) -> Option<std::path::PathBuf> {
        let (name, location) = (self.name.trim(), self.location.trim());
        (!name.is_empty() && !location.is_empty()).then(|| std::path::Path::new(location).join(name))
    }

    fn choose_start(&mut self, start: &'static Start) {
        self.start = start;
        self.modules = start.modules.to_vec();
    }
}

/// Width of the details, the project's place and Create, on the right.
const SIDE_WIDTH: f32 = 300.0;
/// A preset's tile.
const TILE: egui::Vec2 = egui::vec2(168.0, 150.0);
/// The project's place and Create, before they are first drawn.
const PLACE_HEIGHT: f32 = 190.0;
/// Height of the picture at the top of a tile.
const PICTURE_HEIGHT: f32 = 92.0;

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.new_project_window.take() else { return };
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("New Project")).with_inner_size([900.0, 600.0]).with_min_inner_size([680.0, 460.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("new project"), builder, |ui, _| {
        if ui.ctx().input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        let t = theme::tokens(ui);
        egui::Panel::top("new project tabs")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 0 }))
            .show(ui, |ui| tabs(ui, t, &mut window));
        egui::Panel::right("new project side")
            .resizable(false)
            .exact_size(SIDE_WIDTH)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| {
                // The details scroll in what the project's place and Create leave (their height as
                // last drawn), so those stay in sight at the bottom and the keyboard still reaches
                // them in reading order.
                let kept = ui.scope_id().with("place height");
                let below = ui.ctx().data(|d| d.get_temp::<f32>(kept)).unwrap_or(PLACE_HEIGHT);
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - below).max(ROW_HEIGHT * 3.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| details(ui, t, &mut window));
                // What the details leave, so the place and Create sit at the bottom. Exactly the room
                // left, so the window is never asked to grow by it.
                let spare = ui.available_height() - below;
                if spare > 0.0 {
                    ui.add_space(spare);
                }
                let top = ui.cursor().top();
                place_and_create(editor, ui, t, &mut window, &mut keep);
                let height = ui.cursor().top() - top;
                if (height - below).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(kept, height));
                    // Laid out again before anything is shown, so Create never leaves the window.
                    ui.ctx().request_discard("the New Project window's place changed height");
                }
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match window.tab {
                Tab::Presets => presets(ui, t, &mut window),
                Tab::Modules => modules(ui, t, &mut window),
            });
        });
    });
    if keep {
        editor.new_project_window = Some(window);
    }
}

/// Presets and Modules, as tabs along the top.
fn tabs(ui: &mut egui::Ui, t: &Tokens, window: &mut NewProjectWindow) {
    ui.horizontal(|ui| {
        for (tab, label) in [(Tab::Presets, "Presets"), (Tab::Modules, "Modules")] {
            let chosen = window.tab == tab;
            let text = egui::RichText::new(tl(label)).size(15.0).color(if chosen { t.text } else { t.text_muted });
            let response = ui.add(egui::Button::new(text).frame(false).min_size(egui::vec2(0.0, ROW_HEIGHT + 6.0)));
            // The chosen tab is underlined as well as brighter.
            if chosen {
                let r = response.rect;
                ui.painter().line_segment([egui::pos2(r.left(), r.bottom()), egui::pos2(r.right(), r.bottom())], egui::Stroke::new(2.0, t.accent));
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, tl(label)));
            if response.clicked() {
                window.tab = tab;
            }
            ui.add_space(8.0);
        }
    });
}

/// A tile for each starting point: its picture and its name. The chosen one is outlined.
fn presets(ui: &mut egui::Ui, t: &Tokens, window: &mut NewProjectWindow) {
    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
    ui.horizontal_wrapped(|ui| {
        for start in STARTS {
            let chosen = std::ptr::eq(window.start, start);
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
            let picture = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), PICTURE_HEIGHT)).shrink(12.0);
            // Kept inside its tile, whatever it draws.
            paint_start(&painter.with_clip_rect(picture.expand(6.0)), t, start, picture);
            let name = egui::Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.top() + PICTURE_HEIGHT), rect.max - egui::vec2(12.0, 8.0));
            painter.text(name.left_top(), egui::Align2::LEFT_TOP, tl(start.name), egui::FontId::proportional(14.0), t.text);
            let count = start.modules.len();
            let what = if count == 0 { tl("No modules").to_owned() } else { crate::i18n::tn(count as u64, "{n} module", "{n} modules") };
            painter.text(name.left_top() + egui::vec2(0.0, 20.0), egui::Align2::LEFT_TOP, what, egui::FontId::proportional(11.0), t.text_muted);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, tl(start.name)));
            if response.clicked() && !chosen {
                window.choose_start(start);
            }
        }
    });
}

/// A small picture of what a starting point begins with, drawn in the theme's colours.
fn paint_start(painter: &egui::Painter, t: &Tokens, start: &Start, rect: egui::Rect) {
    let c = rect.center();
    let ink = egui::Stroke::new(1.5, t.text_muted);
    match (start.scene, start.id) {
        (StartScene::Empty, _) => {
            // An empty frame with a plus: a scene to fill.
            let frame = egui::Rect::from_center_size(c, egui::vec2(56.0, 44.0));
            painter.rect_stroke(frame, 4.0, ink, egui::StrokeKind::Middle);
            painter.line_segment([c - egui::vec2(8.0, 0.0), c + egui::vec2(8.0, 0.0)], ink);
            painter.line_segment([c - egui::vec2(0.0, 8.0), c + egui::vec2(0.0, 8.0)], ink);
        }
        (StartScene::Flat, _) => {
            // A row of ground tiles, a step and a figure standing on them.
            let size = 14.0;
            let ground = c.y + 14.0;
            for i in -3..3 {
                let tile = egui::Rect::from_min_size(egui::pos2(c.x + i as f32 * size, ground), egui::vec2(size - 1.0, size - 1.0));
                painter.rect_filled(tile, 1.0, t.pin_vector);
            }
            let step = egui::Rect::from_min_size(egui::pos2(c.x + size, ground - size), egui::vec2(size * 2.0 - 1.0, size - 1.0));
            painter.rect_filled(step, 1.0, t.pin_vector);
            let figure = egui::Rect::from_min_size(egui::pos2(c.x - 2.0 * size, ground - 2.0 * size), egui::vec2(size - 2.0, 2.0 * size - 2.0));
            painter.rect_filled(figure, 2.0, t.accent);
        }
        (StartScene::Lit, id) => {
            if id == "largeWorld" {
                // Ground lines running to a far horizon under hills: a world larger than the view.
                let horizon = c.y - 4.0;
                painter.add(egui::Shape::line(
                    vec![
                        egui::pos2(rect.left(), horizon),
                        egui::pos2(c.x - 30.0, horizon - 16.0),
                        egui::pos2(c.x - 6.0, horizon - 6.0),
                        egui::pos2(c.x + 22.0, horizon - 22.0),
                        egui::pos2(rect.right(), horizon),
                    ],
                    egui::Stroke::new(1.5, t.pin_vector),
                ));
                for i in -4..=4 {
                    let far = egui::pos2(c.x + i as f32 * 6.0, horizon);
                    let near = egui::pos2(c.x + i as f32 * 28.0, rect.bottom());
                    painter.line_segment([far, near], egui::Stroke::new(1.0, t.guide));
                }
                for depth in [0.25_f32, 0.55, 1.0] {
                    let y = horizon + (rect.bottom() - horizon) * depth;
                    painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, t.guide));
                }
                painter.circle_filled(egui::pos2(rect.right() - 14.0, rect.top() + 8.0), 6.0, t.warning);
            } else {
                // A lit cube on the ground under a sun.
                let s = 22.0;
                let top = [c + egui::vec2(0.0, -s), c + egui::vec2(s, -s * 0.5), c, c + egui::vec2(-s, -s * 0.5)];
                let left = [c + egui::vec2(-s, -s * 0.5), c, c + egui::vec2(0.0, s), c + egui::vec2(-s, s * 0.5)];
                let right = [c, c + egui::vec2(s, -s * 0.5), c + egui::vec2(s, s * 0.5), c + egui::vec2(0.0, s)];
                painter.add(egui::Shape::convex_polygon(top.to_vec(), t.accent, egui::Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(left.to_vec(), t.accent.gamma_multiply(0.7), egui::Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(right.to_vec(), t.accent.gamma_multiply(0.45), egui::Stroke::NONE));
                painter.line_segment([egui::pos2(rect.left(), c.y + s + 4.0), egui::pos2(rect.right(), c.y + s + 4.0)], egui::Stroke::new(1.0, t.guide));
                painter.circle_filled(egui::pos2(rect.right() - 14.0, rect.top() + 8.0), 6.0, t.warning);
            }
        }
    }
}

/// Every module, each a box to tick with a line on what it adds. Ticking or reaching one shows it in
/// the details.
fn modules(ui: &mut egui::Ui, t: &Tokens, window: &mut NewProjectWindow) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(tl("The preset turns these on. Change them here, or later in Project Settings > Modules.")).small().color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(theme::GAP * 2.0);
    for module in MODULES {
        let mut checked = window.modules.contains(&module.id);
        let missing: Vec<&str> =
            module.needs.iter().filter(|n| !window.modules.contains(n)).filter_map(|n| bayleaf_engine::modules::module(n)).map(|m| tl(m.name)).collect();
        let needed = window.modules.iter().any(|on| bayleaf_engine::modules::module(on).is_some_and(|m| m.needs.contains(&module.id)));
        let locked = checked && needed || !checked && !missing.is_empty();
        let shown = std::ptr::eq(window.module, module);
        // A click anywhere on the tile but its box shows it in the details without ticking it. The
        // tile senses below what it holds, so the box keeps its own clicks; the keyboard reaches the
        // tile through its box, so the tile itself takes no focus.
        let tile = egui::UiBuilder::new().id_salt(("module tile", module.id)).sense(egui::Sense::CLICK);
        let row = ui.scope_builder(tile, |ui| {
            egui::Frame::new()
                .fill(if shown { t.surface_active } else { t.surface })
                .corner_radius(theme::SECTION_RADIUS)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let response = ui.add_enabled(!locked, egui::Checkbox::new(&mut checked, tl(module.name)));
                    let response = if missing.is_empty() {
                        response.on_disabled_hover_text(tl("Another module chosen here needs it"))
                    } else {
                        response.on_disabled_hover_text(tf("Needs {modules}: turn it on first", &[("modules", &missing.join(", "))]))
                    };
                    ui.add(egui::Label::new(egui::RichText::new(tl(module.description)).small().color(t.text_muted)).truncate());
                    response
                })
                .inner
        });
        let tile_clicked = row.response.clicked();
        let response = row.inner;
        if response.changed() {
            window.modules = MODULES.iter().map(|m| m.id).filter(|id| if *id == module.id { checked } else { window.modules.contains(id) }).collect();
        }
        // The details follow what was ticked, clicked or reached by the keyboard.
        if response.clicked() || response.gained_focus() || tile_clicked {
            window.module = module;
        }
        ui.add_space(theme::GAP);
    }
}

/// What the chosen preset or module is.
fn details(ui: &mut egui::Ui, t: &Tokens, window: &mut NewProjectWindow) {
    ui.set_max_width(ui.available_width());
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
    };
    let heading = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).size(17.0).color(t.text)).wrap());
    };
    match window.tab {
        Tab::Presets => {
            let start = window.start;
            heading(ui, tl(start.name));
            ui.add_space(theme::GAP);
            ui.add(egui::Label::new(tl(start.description)).wrap());
            ui.add_space(theme::GAP * 3.0);
            muted(ui, tl("Turns on"));
            if start.modules.is_empty() {
                ui.label(tl("No modules"));
            }
            for id in start.modules {
                if let Some(module) = bayleaf_engine::modules::module(id) {
                    ui.label(format!("• {}", tl(module.name)));
                }
            }
            ui.add_space(theme::GAP * 3.0);
            let offered = start.sample.is_some();
            let mut sample = window.sample && offered;
            ui.add_enabled(offered, egui::Checkbox::new(&mut sample, tl("Add a sample game"))).on_disabled_hover_text(tl("This preset has no sample game"));
            if offered {
                window.sample = sample;
            }
            muted(ui, tl("A small game to play and take apart, in the sample folder; its scene opens first. Delete the folder when you no longer need it."));
        }
        Tab::Modules => {
            let module = window.module;
            heading(ui, tl(module.name));
            let on = window.modules.contains(&module.id);
            muted(ui, if on { tl("On for this project") } else { tl("Off for this project") });
            ui.add_space(theme::GAP);
            ui.add(egui::Label::new(tl(module.description)).wrap());
            let names = |ids: &mut dyn Iterator<Item = &'static str>| {
                ids.filter_map(bayleaf_engine::modules::module).map(|m| tl(m.name)).collect::<Vec<_>>().join(", ")
            };
            let needs = names(&mut module.needs.iter().copied());
            if !needs.is_empty() {
                ui.add_space(theme::GAP * 2.0);
                muted(ui, &tf("Needs {modules}", &[("modules", &needs)]));
            }
            let needed_by = names(&mut MODULES.iter().filter(|m| m.needs.contains(&module.id)).map(|m| m.id));
            if !needed_by.is_empty() {
                muted(ui, &tf("Needed by {modules}", &[("modules", &needed_by)]));
            }
            if !module.built {
                ui.add_space(theme::GAP * 2.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(tl("This build of the editor does not have it, so it does nothing here.")).small().color(t.warning))
                        .wrap(),
                );
            }
        }
    }
}

/// The project's name and folder, where it will go, Create and Cancel; and why the last try did
/// not make it.
fn place_and_create(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut NewProjectWindow, keep: &mut bool) {
    ui.separator();
    ui.label(egui::RichText::new(tl("Project")).small().color(t.text_muted));
    crate::value_editor::row(ui, t, "Name", |ui, label, width| {
        let name = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut window.name)).labelled_by(label);
        if std::mem::take(&mut window.focus_name) {
            name.request_focus();
        }
    });
    crate::value_editor::row(ui, t, "Location", |ui, label, width| {
        ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tl("Choose…")).clicked()
                && let Some(path) = crate::dialog::FileDialog::new().set_title(tl("Choose the folder the project's folder goes in")).pick_folder()
            {
                window.location = path.display().to_string();
            }
            ui.add_sized([ui.available_width(), ROW_HEIGHT], egui::TextEdit::singleline(&mut window.location).hint_text(tl("The folder it goes in")))
                .labelled_by(label);
        });
    });
    let folder = window.folder();
    let note = match &folder {
        Some(folder) => tf("The project goes in {path}", &[("path", &folder.display().to_string())]),
        None => tl("Give the project a name and choose where it goes.").to_owned(),
    };
    ui.add(egui::Label::new(egui::RichText::new(note).small().color(t.text_muted)).wrap());
    if let Some(problem) = &window.problem {
        ui.add(egui::Label::new(egui::RichText::new(problem).color(t.error)).wrap());
    }
    ui.add_space(theme::GAP * 2.0);
    ui.horizontal(|ui| {
        let create = ui
            .add_enabled(
                folder.is_some(),
                egui::Button::new(egui::RichText::new(tl("Create")).color(t.on_accent)).fill(t.accent).min_size(egui::vec2(96.0, ROW_HEIGHT + 4.0)),
            )
            .on_disabled_hover_text(tl("Give the project a name and choose where it goes"));
        if create.clicked()
            && let Some(folder) = &folder
        {
            let params = json!({ "path": folder, "name": window.name.trim(), "start": window.start.id, "modules": window.modules,
                "sample": window.sample && window.start.sample.is_some() });
            if editor.dispatch("project.new", &params, None).is_some() {
                *keep = false;
            } else {
                window.problem = Some(editor.status.clone());
            }
        }
        if ui.add(egui::Button::new(tl("Cancel")).min_size(egui::vec2(0.0, ROW_HEIGHT + 4.0))).clicked() {
            *keep = false;
        }
    });
}

//! The New Project window: the project's name and the folder it goes in, a starting point (which
//! scene it starts with, which modules it turns on and whether its sample game comes too) and the
//! modules themselves, before
//! `project.new` makes it. It opens as a window of its own, or inside the editor where a second
//! window cannot open.

use bayleaf_engine::modules::{MODULES, STARTS, Start};
use serde_json::json;

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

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
}

impl NewProjectWindow {
    /// The usual starting point, in the folder the open project is in, if one is open.
    pub(crate) fn new(editor: &Editor) -> Self {
        let location = editor.session.project_dir().and_then(|dir| dir.parent().map(|p| p.display().to_string())).unwrap_or_default();
        let start = &STARTS[0];
        Self { name: tl("My Game").to_owned(), location, start, modules: start.modules.to_vec(), sample: false, problem: None, focus_name: true }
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

/// Height kept below the choices for the buttons and a line on why the project was not made.
const BUTTONS_HEIGHT: f32 = 72.0;

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.new_project_window.take() else { return };
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("New Project")).with_inner_size([520.0, 640.0]).with_min_inner_size([400.0, 420.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("new project"), builder, |ui, _| {
        if ui.ctx().input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::tokens(ui).panel).inner_margin(egui::Margin::same(12))).show(ui, |ui| {
            // Create and Cancel stay in sight below the choices, however far they scroll.
            let room = (ui.available_height() - BUTTONS_HEIGHT).max(ROW_HEIGHT * 4.0);
            egui::ScrollArea::vertical().max_height(room).auto_shrink([false, false]).show(ui, |ui| body(ui, &mut window));
            ui.separator();
            buttons(editor, ui, &mut window, &mut keep);
        });
    });
    if keep {
        editor.new_project_window = Some(window);
    }
}

fn body(ui: &mut egui::Ui, window: &mut NewProjectWindow) {
    let t = theme::tokens(ui);
    // Everything fits the window's width: long text wraps instead of widening it.
    ui.set_max_width(ui.available_width());
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.text_muted)).wrap());
    };

    theme::headed(t, "Project").show(ui, |ui| {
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
                ui.add_sized(
                    [ui.available_width(), ROW_HEIGHT],
                    egui::TextEdit::singleline(&mut window.location).hint_text(tl("The folder the project's own folder goes in")),
                )
                .labelled_by(label);
            });
        });
        match window.folder() {
            Some(folder) => muted(ui, &tf("The project goes in {path}", &[("path", &folder.display().to_string())])),
            None => muted(ui, tl("Give the project a name and choose where it goes.")),
        }
    });
    ui.add_space(theme::SECTION_GAP);

    theme::headed(t, "Start From").show(ui, |ui| {
        for start in STARTS {
            if ui.radio(std::ptr::eq(window.start, start), tl(start.name)).clicked() {
                window.choose_start(start);
            }
            ui.indent(("start summary", start.id), |ui| muted(ui, tl(start.description)));
        }
        ui.add_space(theme::GAP);
        let offered = window.start.sample.is_some();
        let mut sample = window.sample && offered;
        ui.add_enabled(offered, egui::Checkbox::new(&mut sample, tl("Add a sample game"))).on_disabled_hover_text(tl("This starting point has no sample game"));
        if offered {
            window.sample = sample;
        }
        ui.indent("sample summary", |ui| {
            muted(ui, tl("A small game to play and take apart, in the sample folder; its scene opens first. Delete the folder when you no longer need it."))
        });
    });
    ui.add_space(theme::SECTION_GAP);

    theme::headed(t, "Modules").show(ui, |ui| {
        muted(ui, tl("The starting point turns these on. Change them here, or later in Project Settings > Modules."));
        ui.add_space(theme::GAP);
        for module in MODULES {
            let mut checked = window.modules.contains(&module.id);
            let missing: Vec<&str> =
                module.needs.iter().filter(|n| !window.modules.contains(n)).filter_map(|n| bayleaf_engine::modules::module(n)).map(|m| tl(m.name)).collect();
            let needed = window.modules.iter().any(|on| bayleaf_engine::modules::module(on).is_some_and(|m| m.needs.contains(&module.id)));
            let locked = checked && needed || !checked && !missing.is_empty();
            let response = ui.add_enabled(!locked, egui::Checkbox::new(&mut checked, tl(module.name)));
            let response = if missing.is_empty() {
                response.on_disabled_hover_text(tl("Another module chosen here needs it"))
            } else {
                response.on_disabled_hover_text(tf("Needs {modules}: turn it on first", &[("modules", &missing.join(", "))]))
            };
            if response.changed() {
                window.modules = MODULES.iter().map(|m| m.id).filter(|id| if *id == module.id { checked } else { window.modules.contains(id) }).collect();
            }
            ui.indent(("module summary", module.id), |ui| {
                muted(ui, tl(module.description));
                if !module.built {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tl("This build of the editor does not have it, so it does nothing here.")).small().color(t.warning),
                        )
                        .wrap(),
                    );
                }
            });
        }
    });
}

/// Create, which makes the project, and Cancel; and why the last try did not make it.
fn buttons(editor: &mut Editor, ui: &mut egui::Ui, window: &mut NewProjectWindow, keep: &mut bool) {
    let t = theme::tokens(ui);
    ui.horizontal(|ui| {
        let folder = window.folder();
        let create = ui
            .add_enabled(folder.is_some(), egui::Button::new(egui::RichText::new(tl("Create")).color(t.on_accent)).fill(t.accent))
            .on_disabled_hover_text(tl("Give the project a name and choose where it goes"));
        if create.clicked()
            && let Some(folder) = folder
        {
            let params = json!({ "path": folder, "name": window.name.trim(), "start": window.start.id, "modules": window.modules,
                "sample": window.sample && window.start.sample.is_some() });
            if editor.dispatch("project.new", &params, None).is_some() {
                *keep = false;
            } else {
                window.problem = Some(editor.status.clone());
            }
        }
        if ui.button(tl("Cancel")).clicked() {
            *keep = false;
        }
    });
    if let Some(problem) = &window.problem {
        ui.add(egui::Label::new(egui::RichText::new(problem).color(t.error)).wrap());
    }
}

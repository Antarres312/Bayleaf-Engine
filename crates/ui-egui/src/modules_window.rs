//! The Modules window (Window > Modules…): every module of the engine, grouped by the part of a
//! game it belongs to, each a card with a switch, its name and what it adds. On the right, the
//! chosen module's details: what it needs, what needs it, and its components, graph nodes and
//! commands. A search narrows the list; the header counts the modules that are on.
//!
//! A switch changes the project at once through `project.modules.set`, as Project Settings does.
//! A module turned on brings what it needs and says so; turning off one that others need asks
//! first, naming them, and turns them off with it. A module this build of the editor lacks is marked
//! so; a project may still turn it on, for an exported game whose player has it.

use bayleaf_engine::modules::{Area, MODULES, Module, is_on, objects_using_module};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Width of the details on the right.
const SIDE_WIDTH: f32 = 320.0;
/// The track of a switch.
const SWITCH: egui::Vec2 = egui::vec2(36.0, 20.0);
/// Room on the right of a card for its switch and the word beside it.
const SWITCH_AREA: f32 = 84.0;
/// What a module this build of the editor lacks does.
const NOT_BUILT: &str =
    "This build of the editor does not have it, so it does nothing here; a project can still turn it on for an exported game whose player has it.";

/// A module to turn off that others on need, waiting for an answer.
struct Asking {
    module: &'static Module,
    /// The modules that turn off with it, in the manifest's order.
    with: Vec<&'static str>,
    /// Puts the keyboard on the answer the frame it shows.
    focus: bool,
}

/// What was asked of the window this frame.
enum Action {
    TurnOn(&'static Module),
    TurnOff(&'static Module),
    Confirm,
    Cancel,
}

/// The window's search, the module whose details show, and what the last change did.
pub(crate) struct ModulesWindow {
    search: String,
    shown: &'static Module,
    asking: Option<Asking>,
    /// What the last change did, said to screen readers as it changes; an error when it failed.
    said: Option<(String, bool)>,
    /// Puts the keyboard in the search when the window opens.
    focus_search: bool,
    /// The module whose switch takes the keyboard next, after a question it asked is answered.
    refocus: Option<&'static str>,
    /// Each component's label in the editor, by its key in scene files.
    components: Vec<(&'static str, &'static str)>,
}

impl ModulesWindow {
    pub(crate) fn new() -> Self {
        let registry = bayleaf_engine::scene::registry::ComponentRegistry::builtin();
        Self {
            search: String::new(),
            shown: &MODULES[0],
            asking: None,
            said: None,
            focus_search: true,
            refocus: None,
            components: registry.kinds().iter().map(|k| (k.name, k.label)).collect(),
        }
    }

    fn component_label(&self, name: &'static str) -> &'static str {
        self.components.iter().find(|(n, _)| *n == name).map_or(name, |(_, label)| label)
    }

    /// Whether `module` matches the search: by its name, what it adds, its area or its components.
    fn matches(&self, module: &Module) -> bool {
        let needle = self.search.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        let found = |text: &str| text.to_lowercase().contains(&needle);
        found(tl(module.name))
            || found(tl(module.description))
            || found(tl(module.area.name()))
            || found(module.id)
            || module.components.iter().any(|c| found(tl(self.component_label(c))))
    }
}

/// What a frame shows of the project's modules.
struct State {
    /// The modules on, by id.
    on: Vec<&'static str>,
    /// Why the modules cannot change now (no project, play mode), if they cannot.
    locked: Option<String>,
}

impl State {
    fn is_on(&self, id: &str) -> bool {
        self.on.contains(&id)
    }
}

/// Shows the window while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    let Some(mut window) = editor.modules_window.take() else { return };
    let mut keep = true;
    let builder = egui::ViewportBuilder::default().with_title(tl("Modules")).with_inner_size([960.0, 640.0]).with_min_inner_size([720.0, 460.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("modules"), builder, |ui, _| {
        let escape = ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            keep = false;
        }
        let state = state_of(editor);
        let t = theme::tokens(ui);
        let mut actions = Vec::new();
        if escape {
            // Esc answers a question first; then it closes the window.
            if window.asking.is_some() {
                actions.push(Action::Cancel);
            } else {
                keep = false;
            }
        }
        egui::Panel::top("modules header")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 16, right: 16, top: 12, bottom: 10 }))
            .show(ui, |ui| header(ui, t, &mut window, &state));
        egui::Panel::bottom("modules footer")
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ui, |ui| footer(ui, t, &window, &mut keep));
        egui::Panel::right("modules details")
            .resizable(false)
            .exact_size(SIDE_WIDTH)
            .frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::same(14)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| details(editor, ui, t, &window, &state));
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 16, right: 12, top: 4, bottom: 8 })).show(
            ui,
            |ui| {
                if let Some(asking) = &mut window.asking {
                    question(ui, t, asking, &mut actions);
                    ui.add_space(theme::GAP * 2.0);
                }
                if let Some(reason) = &state.locked {
                    ui.add(egui::Label::new(egui::RichText::new(reason).color(t.text_muted)).wrap());
                    ui.add_space(theme::GAP * 2.0);
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| list(editor, ui, t, &mut window, &state, &mut actions));
            },
        );
        for action in actions {
            act(editor, &mut window, &state, action);
        }
    });
    if keep {
        editor.modules_window = Some(window);
    }
}

/// The project's modules and whether they can change now.
fn state_of(editor: &Editor) -> State {
    let on = MODULES.iter().filter(|m| is_on(&editor.session, m.id)).map(|m| m.id).collect();
    let locked = if editor.session.project_dir().is_none() {
        Some(tl("Open a project to choose its modules. Scenes outside a project use every module.").to_owned())
    } else {
        match editor.registry.get("project.modules.set").map(|c| (c.enabled)(&editor.session)) {
            Some(Err(reason)) => Some(tf("The modules cannot change now: {reason}.", &[("reason", &crate::i18n::said(&reason))])),
            _ => None,
        }
    };
    State { on, locked }
}

/// The title, what modules are, how many are on, and the search.
fn header(ui: &mut egui::Ui, t: &Tokens, window: &mut ModulesWindow, state: &State) {
    ui.horizontal(|ui| {
        let title = ui.label(egui::RichText::new(tl("Modules")).size(20.0).color(t.text));
        title.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, tl("Modules")));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let count = tf("{on} of {total} on", &[("on", &state.on.len().to_string()), ("total", &MODULES.len().to_string())]);
            egui::Frame::new()
                .fill(t.surface_active)
                .corner_radius(theme::CARD_RADIUS)
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| ui.label(egui::RichText::new(count).color(t.text)));
        });
    });
    ui.add(
        egui::Label::new(
            egui::RichText::new(tl(
                "Parts of the engine this project uses. A module that is off leaves Add Component, the node menu, play mode and the exported game; what scenes keep of it stays as written and comes back when it is on again. Changes apply at once.",
            ))
            .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(theme::GAP * 2.0);
    ui.horizontal(|ui| {
        let search = ui.add_sized(
            [(ui.available_width() - SIDE_WIDTH).clamp(200.0, 360.0), ROW_HEIGHT],
            egui::TextEdit::singleline(&mut window.search).hint_text(tl("Search modules")),
        );
        ui.ctx().accesskit_node_builder(search.id, |node| node.set_label(tl("Search modules")));
        if std::mem::take(&mut window.focus_search) {
            search.request_focus();
        }
        if !window.search.trim().is_empty() {
            let found = MODULES.iter().filter(|m| window.matches(m)).count();
            let text = if found == 0 { tl("No modules match").to_owned() } else { tn(found as u64, "1 module matches", "{n} modules match") };
            // Said as the list narrows, while the keyboard stays in the search.
            let said = ui.label(egui::RichText::new(text).small().color(t.text_muted));
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
        }
    });
}

/// What the last change did, and Close.
fn footer(ui: &mut egui::Ui, t: &Tokens, window: &ModulesWindow, keep: &mut bool) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(tl("Close")).min_size(egui::vec2(88.0, ROW_HEIGHT + 4.0))).clicked() {
                *keep = false;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let (text, error) = window.said.clone().unwrap_or_default();
                let color = if error { t.error } else { t.text_muted };
                // Screen readers hear each change as it happens.
                let said = ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate());
                ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            });
        });
    });
}

/// The question a module others need asks before it turns off.
fn question(ui: &mut egui::Ui, t: &Tokens, asking: &mut Asking, actions: &mut Vec<Action>) {
    let names = names(&asking.with);
    let text = craft_i18n::fmt(
        &tn(
            asking.with.len() as u64,
            "Turning off {module} also turns off {modules}, which needs it.",
            "Turning off {module} also turns off {modules}, which need it.",
        ),
        &[("module", tl(asking.module.name)), ("modules", &names)],
    );
    egui::Frame::new()
        .fill(t.surface_active)
        .stroke(egui::Stroke::new(1.0, t.accent))
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let said = ui.add(egui::Label::new(egui::RichText::new(text).color(t.text)).wrap());
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            ui.add_space(theme::GAP * 2.0);
            ui.horizontal(|ui| {
                let off = ui
                    .add(egui::Button::new(egui::RichText::new(tl("Turn Off")).color(t.on_accent)).fill(t.accent).min_size(egui::vec2(88.0, ROW_HEIGHT + 2.0)));
                if std::mem::take(&mut asking.focus) {
                    off.request_focus();
                }
                if off.clicked() {
                    actions.push(Action::Confirm);
                }
                if ui.add(egui::Button::new(tl("Keep On")).min_size(egui::vec2(88.0, ROW_HEIGHT + 2.0))).clicked() {
                    actions.push(Action::Cancel);
                }
            });
        });
}

/// Every module that matches the search, under its area, each a card.
fn list(editor: &Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ModulesWindow, state: &State, actions: &mut Vec<Action>) {
    let mut any = false;
    for area in Area::ALL {
        let shown: Vec<&'static Module> = MODULES.iter().filter(|m| m.area == area && window.matches(m)).collect();
        if shown.is_empty() {
            continue;
        }
        any = true;
        let on = MODULES.iter().filter(|m| m.area == area && state.is_on(m.id)).count();
        let total = MODULES.iter().filter(|m| m.area == area).count();
        ui.add_space(theme::GAP * 2.0);
        ui.horizontal(|ui| {
            let heading = ui.label(egui::RichText::new(tl(area.name())).size(15.0).strong().color(t.text));
            heading.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, tl(area.name())));
            ui.label(egui::RichText::new(tf("{on} of {total} on", &[("on", &on.to_string()), ("total", &total.to_string())])).small().color(t.text_muted));
        });
        ui.add_space(theme::GAP);
        for module in shown {
            card(editor, ui, t, window, state, module, actions);
            ui.add_space(theme::GAP + 2.0);
        }
    }
    if !any {
        ui.add_space(theme::GAP * 4.0);
        ui.label(egui::RichText::new(tl("No modules match the search.")).color(t.text_muted));
    }
}

/// One module: its name, what it adds and needs, and its switch on the right. A click on the card
/// shows it in the details; the switch turns it on or off.
fn card(editor: &Editor, ui: &mut egui::Ui, t: &Tokens, window: &mut ModulesWindow, state: &State, module: &'static Module, actions: &mut Vec<Action>) {
    let on = state.is_on(module.id);
    let chosen = std::ptr::eq(window.shown, module);
    // A module this build lacks can still be switched: the project may be made for a player that
    // has it (export picks one), so the card says what it does here instead of refusing.
    let usable = state.locked.is_none();
    // The card senses below what it holds, so the switch keeps its own clicks; the keyboard reaches
    // the card through its switch, so the card itself takes no focus.
    let tile = egui::UiBuilder::new().id_salt(("module card", module.id)).sense(egui::Sense::CLICK);
    let row = ui.scope_builder(tile, |ui| {
        let hovered = ui.response().hovered();
        let fill = if chosen {
            t.surface_active
        } else if hovered {
            t.surface_hover
        } else {
            t.surface
        };
        let outline = if chosen { egui::Stroke::new(1.5, t.accent) } else { egui::Stroke::new(1.0, t.divider) };
        egui::Frame::new()
            .fill(fill)
            .stroke(outline)
            .corner_radius(theme::CARD_RADIUS)
            .inner_margin(egui::Margin { left: 12, right: 10, top: 8, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let text_width = (ui.available_width() - SWITCH_AREA).max(120.0);
                    ui.allocate_ui_with_layout(egui::vec2(text_width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(text_width);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(tl(module.name)).size(14.0).strong().color(t.text)));
                            if !module.built {
                                theme::tag(ui, "Not in this build", t.warning, t.on_warning);
                            }
                        });
                        ui.add(egui::Label::new(egui::RichText::new(tl(module.description)).color(t.text_muted)).wrap());
                        let summary = summary(module);
                        if !summary.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(summary).small().color(t.text_muted)).wrap());
                        }
                        if !module.built {
                            ui.add(egui::Label::new(egui::RichText::new(tl(NOT_BUILT)).small().color(t.warning)).wrap());
                        }
                        if !on {
                            let objects = objects_using_module(&editor.session, module.id);
                            if objects > 0 {
                                let text = tn(
                                    objects as u64,
                                    "1 object in this scene uses it; kept as written.",
                                    "{n} objects in this scene use it; kept as written.",
                                );
                                ui.add(egui::Label::new(egui::RichText::new(text).small().color(t.warning)).wrap());
                            }
                        }
                    });
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let switched = ui.add_enabled_ui(usable, |ui| switch(ui, t, egui::Id::unique(("module switch", module.id)), on, tl(module.name))).inner;
                        let switched = match &state.locked {
                            Some(reason) => switched.on_disabled_hover_text(reason.as_str()),
                            None => switched,
                        };
                        if window.refocus == Some(module.id) {
                            window.refocus = None;
                            switched.request_focus();
                        }
                        // The word says what the switch shows, beside the colour and the knob's side.
                        let word = if on { tl("On") } else { tl("Off") };
                        ui.label(egui::RichText::new(word).small().color(if on { t.text } else { t.text_muted }));
                        switched
                    })
                    .inner
                })
                .inner
            })
            .inner
    });
    let switched = row.inner;
    if switched.clicked() {
        actions.push(if on { Action::TurnOff(module) } else { Action::TurnOn(module) });
    }
    // The details follow what was switched, clicked or reached by the keyboard.
    if switched.clicked() || switched.gained_focus() || row.response.clicked() {
        window.shown = module;
    }
}

/// What a card says it brings, in a line: what it needs and how many things it adds.
fn summary(module: &Module) -> String {
    let mut parts = Vec::new();
    if !module.needs.is_empty() {
        parts.push(tf("Needs {modules}", &[("modules", &names(module.needs))]));
    }
    let counts = [
        (module.components.len(), "1 component", "{n} components"),
        (bayleaf_engine::modules::nodes_of(module).len(), "1 graph node", "{n} graph nodes"),
        (module.commands.len(), "1 command", "{n} commands"),
    ];
    for (count, one, other) in counts {
        if count > 0 {
            parts.push(tn(count as u64, one, other));
        }
    }
    parts.join(" · ")
}

/// A switch drawn as a track with a knob: right and filled when on, left and outlined when off.
/// Space or Enter flips it from the keyboard; screen readers get a switch with its state.
fn switch(ui: &mut egui::Ui, t: &Tokens, id: egui::Id, on: bool, label: &str) -> egui::Response {
    // Its target is a whole row high. Its id stays as the card around it changes, so the keyboard
    // stays on it.
    let (_, rect) = ui.allocate_space(egui::vec2(SWITCH.x + 4.0, ROW_HEIGHT));
    let response = ui.interact(rect, id, egui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, on, label));
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, on);
        let track = egui::Rect::from_center_size(rect.center(), SWITCH);
        let radius = track.height() / 2.0;
        let dim = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let (fill, edge, knob) = if on {
            (t.accent, t.accent, t.on_accent)
        } else if response.hovered() && enabled {
            (t.field_hover, t.text, t.text)
        } else {
            (t.field, t.text_muted, t.text_muted)
        };
        let painter = ui.painter();
        painter.rect(track, radius, dim(fill), egui::Stroke::new(1.5, dim(edge)), egui::StrokeKind::Inside);
        let x = egui::lerp((track.left() + radius)..=(track.right() - radius), how_on);
        painter.circle_filled(egui::pos2(x, track.center().y), radius - 4.0, dim(knob));
        if response.has_focus() {
            painter.rect_stroke(track.expand(2.0), radius + 2.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
        }
    }
    response
}

/// The chosen module: what it is, whether it is on, and what it brings, needs and is needed by.
fn details(editor: &Editor, ui: &mut egui::Ui, t: &Tokens, window: &ModulesWindow, state: &State) {
    let module = window.shown;
    let on = state.is_on(module.id);
    ui.set_max_width(ui.available_width());
    let heading = ui.add(egui::Label::new(egui::RichText::new(tl(module.name)).size(18.0).color(t.text)).wrap());
    heading.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, tl(module.name)));
    ui.horizontal(|ui| {
        if on {
            theme::tag(ui, "On for this project", t.accent, t.on_accent);
        } else {
            theme::tag(ui, "Off for this project", t.surface_active, t.text);
        }
        ui.label(egui::RichText::new(tl(module.area.name())).small().color(t.text_muted));
    });
    ui.add_space(theme::GAP * 2.0);
    ui.add(egui::Label::new(egui::RichText::new(tl(module.description)).color(t.text)).wrap());
    if !module.built {
        ui.add_space(theme::GAP * 2.0);
        ui.add(egui::Label::new(egui::RichText::new(tl(NOT_BUILT)).small().color(t.warning)).wrap());
    }
    let objects = objects_using_module(&editor.session, module.id);
    if objects > 0 {
        ui.add_space(theme::GAP * 2.0);
        let text = tn(objects as u64, "1 object in this scene has its components.", "{n} objects in this scene have its components.");
        ui.add(egui::Label::new(egui::RichText::new(text).small().color(if on { t.text_muted } else { t.warning })).wrap());
    }
    let needed_by: Vec<&'static str> = MODULES.iter().filter(|m| m.needs.contains(&module.id)).map(|m| m.id).collect();
    let part = |ui: &mut egui::Ui, title: &str, items: Vec<String>, mono: bool| {
        if items.is_empty() {
            return;
        }
        ui.add_space(theme::GAP * 3.0);
        let title = tf("{part} ({n})", &[("part", tl(title)), ("n", &items.len().to_string())]);
        let heading = ui.label(egui::RichText::new(&title).strong().color(t.text));
        heading.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &title));
        ui.add_space(theme::GAP / 2.0);
        for item in items {
            let text = egui::RichText::new(format!("• {item}")).color(t.text);
            ui.add(egui::Label::new(if mono { text.monospace().small() } else { text }).wrap());
        }
    };
    part(ui, "Needs", module.needs.iter().filter_map(|id| bayleaf_engine::modules::module(id)).map(|m| tl(m.name).to_owned()).collect(), false);
    part(ui, "Needed by", needed_by.iter().filter_map(|id| bayleaf_engine::modules::module(id)).map(|m| tl(m.name).to_owned()).collect(), false);
    part(ui, "Components", module.components.iter().map(|c| tl(window.component_label(c)).to_owned()).collect(), false);
    let script = bayleaf_engine::script::visual::catalog();
    part(
        ui,
        "Graph nodes",
        bayleaf_engine::modules::nodes_of(module).iter().map(|k| script.get(k).map_or((*k).to_owned(), |d| tl(d.label).to_owned())).collect(),
        false,
    );
    part(ui, "Commands", module.commands.iter().map(|id| (*id).to_owned()).collect(), true);
}

/// The names of the modules `ids` in the editor's language, joined for a sentence.
fn names(ids: &[&str]) -> String {
    ids.iter().filter_map(|id| bayleaf_engine::modules::module(id)).map(|m| tl(m.name)).collect::<Vec<_>>().join(", ")
}

/// The modules on that need `id`, also through others, in the manifest's order.
fn needing(on: &[&'static str], id: &'static str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = Vec::new();
    let mut next = vec![id];
    while let Some(need) = next.pop() {
        let more: Vec<&'static str> =
            MODULES.iter().filter(|m| on.contains(&m.id) && m.needs.contains(&need) && !found.contains(&m.id)).map(|m| m.id).collect();
        found.extend(&more);
        next.extend(more);
    }
    MODULES.iter().map(|m| m.id).filter(|id| found.contains(id)).collect()
}

/// Does what was asked: changes the project's modules through `project.modules.set`, or asks first.
fn act(editor: &mut Editor, window: &mut ModulesWindow, state: &State, action: Action) {
    match action {
        Action::TurnOn(module) => {
            let list: Vec<&'static str> = MODULES.iter().map(|m| m.id).filter(|id| *id == module.id || state.is_on(id)).collect();
            if let Some(result) = set(editor, window, &list) {
                let added: Vec<&str> = result["added"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let text = if added.is_empty() {
                    tf("{module} is on.", &[("module", tl(module.name))])
                } else {
                    tf("{module} is on, with {modules}, which it needs.", &[("module", tl(module.name)), ("modules", &names(&added))])
                };
                say(window, text);
            }
        }
        Action::TurnOff(module) => {
            let with = needing(&state.on, module.id);
            if with.is_empty() {
                let list: Vec<&'static str> = state.on.iter().copied().filter(|id| *id != module.id).collect();
                if set(editor, window, &list).is_some() {
                    say(window, tf("{module} is off.", &[("module", tl(module.name))]));
                }
            } else {
                window.asking = Some(Asking { module, with, focus: true });
            }
        }
        Action::Confirm => {
            let Some(asking) = window.asking.take() else { return };
            let list: Vec<&'static str> = state.on.iter().copied().filter(|id| *id != asking.module.id && !asking.with.contains(id)).collect();
            window.refocus = Some(asking.module.id);
            if set(editor, window, &list).is_some() {
                let text = tf("{module} is off, with {modules}, which needed it.", &[("module", tl(asking.module.name)), ("modules", &names(&asking.with))]);
                say(window, text);
            }
        }
        Action::Cancel => {
            if let Some(asking) = window.asking.take() {
                window.refocus = Some(asking.module.id);
                say(window, tf("{module} stays on.", &[("module", tl(asking.module.name))]));
            }
        }
    }
}

/// Sets the project's modules to `list`; on a refusal, says why in the window.
fn set(editor: &mut Editor, window: &mut ModulesWindow, list: &[&'static str]) -> Option<Value> {
    let result = editor.dispatch("project.modules.set", &json!({ "modules": list }), None);
    if result.is_none() {
        window.said = Some((editor.status.clone(), true));
    }
    result
}

/// Says what a change did, in the window (the status bar says the command was done).
fn say(window: &mut ModulesWindow, text: String) {
    window.said = Some((text, false));
}

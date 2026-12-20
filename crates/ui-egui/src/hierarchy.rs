//! Hierarchy panel: the object tree.
//!
//! Drag an object onto another to make it a child; drop it on the top or bottom edge of a row to
//! place it before or after that object; drop it on the empty space below the tree to move it to
//! the root. Without dragging, the same moves are in each row's context menu and in the Object
//! menu with keyboard shortcuts (accessibility standard: anything done by dragging also works
//! without dragging).
//!
//! A right-click on the empty space below the tree, or on the scene's row, opens the Add menu for
//! a new top object; a row's context menu has the same list under Add, for a new child. The menu
//! key or Shift+F10 opens the context menu of the focused row.
//!
//! The row controls stand in columns at the panel's left edge, lined up whatever the row's depth,
//! and the tree goes to their right. The Columns menu above the list chooses which show; the choice
//! is kept with the editor's settings. Tab reaches a row's controls in the order of the columns, then
//! its name.
//!
//! The first column holds each object's eye of Hidden in Scene View (Space or Enter flips it): the
//! Scene view leaves the object and what is under it out while editing, and only there. A hidden
//! row shows a struck-out eye and says "hidden" ("parent hidden" under a hidden object) after its
//! name. Above the tree a line says how many are hidden, with Show All.
//!
//! The second holds its Active switch (a check box, so Space flips it). An object switched off, and
//! everything under it, is drawn dimmed and says so after its name ("off", or "parent off" for one
//! whose own switch is on), in words, not only by colour, also while the column is not shown.

use crate::i18n::tl;
use bayleaf_core::StableId;
use bayleaf_engine::scene::Scene;
use bayleaf_engine::scene::components::Shape;
use serde_json::{Value, json};

use crate::personalization::HierarchyColumns;
use crate::theme::{self, LIST_ROW, ROW_HEIGHT, Tokens};
use crate::{Editor, inspector};

/// Width of the open/close arrow, so leaves line up with branches.
const ARROW_WIDTH: f32 = 18.0;
/// Width of the column of eyes (Hidden in Scene View) at the panel's left edge.
const EYE_COLUMN: f32 = LIST_ROW;
/// Width of the column of Active switches, after the eyes.
const ACTIVE_COLUMN: f32 = LIST_ROW;
/// Share of a row's height at the top and bottom that means "before" and "after" instead of "into".
const EDGE_ZONE: f32 = 0.28;

/// Row context menu: label and the command it runs on the row's object.
const ROW_MENU: &[(&str, &str)] = &[
    ("Move Up", "scene.object.moveUp"),
    ("Move Down", "scene.object.moveDown"),
    ("Make Child of Previous", "scene.object.indent"),
    ("Move Out of Parent", "scene.object.outdent"),
    ("Duplicate", "scene.object.duplicate"),
    ("Save as Prefab…", SAVE_PREFAB),
    ("Copy", COPY),
    ("Paste After", PASTE),
    ("Delete", "scene.object.delete"),
];

/// Context-menu entries handled by the editor (they use its clipboard), not engine commands.
const COPY: &str = "editor.copy";
const PASTE: &str = "editor.paste";
const SAVE_PREFAB: &str = "editor.savePrefab";

/// Drag-and-drop payload: the object being dragged.
#[derive(Clone, Copy)]
struct Dragged(StableId);

/// The object being dragged from the hierarchy, if one is.
pub(crate) fn dragged_object(ctx: &egui::Context) -> Option<StableId> {
    egui::DragAndDrop::payload::<Dragged>(ctx).map(|d| d.0)
}

/// Where an object would land if dropped now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drop {
    Before(StableId),
    After(StableId),
    Into(StableId),
    Root,
}

/// What the rows report back while the tree is drawn.
#[derive(Default)]
struct RowState {
    selected: Option<StableId>,
    /// The other selected objects.
    also: Vec<StableId>,
    /// A click with Ctrl or Shift held, resolved once every row is drawn.
    modified_click: Option<(StableId, egui::Modifiers)>,
    rows: Vec<(StableId, egui::Rect)>,
    /// Where each row of `rows` begins, at its name (after the indent and the fold arrow).
    starts: Vec<f32>,
    /// A context-menu command and the object it applies to.
    command: Option<(&'static str, StableId)>,
    /// The object being renamed in place, if any.
    renaming: Option<Rename>,
    /// A finished rename to apply: object and new name.
    commit: Option<(StableId, String)>,
    /// The scene's own row is selected.
    scene_selected: bool,
    /// Where the scene's row is, as a place to drop objects to the top.
    scene_row: Option<egui::Rect>,
    /// An object chosen from an Add menu: its parent (`None` for the top) and its
    /// `scene.object.create` params.
    add: Option<(Option<StableId>, Value)>,
    /// An object's Active switch flipped: the object and its new state.
    switch: Option<(StableId, bool)>,
    /// The objects hidden in the Scene view themselves, as the session has them.
    hidden: std::collections::BTreeSet<StableId>,
    /// An object's eye flipped: the object and whether it is now hidden in the Scene view.
    hide: Option<(StableId, bool)>,
    /// Where the columns of row controls begin: the panel's left edge.
    column: f32,
    /// Which of the columns show.
    columns: HierarchyColumns,
}

/// Whether the Scene view shows a row's object: hidden itself, or under a hidden object.
#[derive(Clone, Copy, PartialEq)]
enum Seen {
    Shown,
    Hidden,
    ParentHidden,
}

impl Seen {
    fn of(scene: &Scene, hidden: &std::collections::BTreeSet<StableId>, id: StableId) -> Self {
        if hidden.contains(&id) {
            Self::Hidden
        } else if bayleaf_render::is_hidden(scene, hidden, id) {
            Self::ParentHidden
        } else {
            Self::Shown
        }
    }
}

/// Whether a row's object is on: its own switch, and whether an object above it is off.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    On,
    Off,
    ParentOff,
}

impl Shown {
    fn of(scene: &Scene, id: StableId) -> Self {
        if !scene.is_active_self(id) {
            Self::Off
        } else if !scene.is_active(id) {
            Self::ParentOff
        } else {
            Self::On
        }
    }
}

/// An in-place rename: started by a double-click, F2, or the context menu.
#[derive(Clone, Debug)]
pub(crate) struct Rename {
    pub id: StableId,
    pub text: String,
    /// False until the field has taken keyboard focus once.
    pub focused: bool,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    ui.add_space(4.0);
    toolbar(editor, ui);
    hidden_line(editor, ui);
    ui.add_space(2.0);
    ui.separator();
    let mut state = RowState {
        selected: editor.selected,
        also: editor.also_selected.clone(),
        renaming: editor.renaming.take(),
        scene_selected: editor.scene_selected,
        hidden: editor.session.hidden_in_scene_view().clone(),
        columns: editor.personalization.hierarchy_columns,
        ..RowState::default()
    };
    let scene_name = editor.session.scene_path().and_then(|p| p.file_stem()).map_or_else(|| tl("Untitled").to_owned(), |n| n.to_string_lossy().into_owned());
    let mut moved: Option<(Vec<StableId>, Drop)> = None;
    // A dragged row that is selected brings the rest of the selection (each object at the top of
    // it, in the hierarchy's order).
    let selection = {
        let roots = editor.selection_roots();
        let scene = editor.session.scene();
        scene.world_matrices().into_iter().map(|(id, _)| id).filter(|id| roots.contains(id)).collect::<Vec<_>>()
    };
    let mut script_dropped: Option<(StableId, String)> = None;
    let filter = editor.hierarchy_filter.trim().to_lowercase();
    let area = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::dense(ui);
        // Reserved first, so the stripes are painted under the rows drawn after it.
        let stripe_slot = ui.painter().add(egui::Shape::Noop);
        let full_width = ui.max_rect().x_range();
        // The row controls stand in columns at the panel's left edge, whatever a row's depth; the
        // tree goes to their right.
        state.column = full_width.min;
        let columns = columns_width(state.columns);
        ui.horizontal_top(|ui| {
            if columns > 0.0 {
                ui.add_space(columns);
            }
            ui.vertical(|ui| {
                let scene = editor.session.scene();
                if filter.is_empty() {
                    // The scene itself heads the tree and holds every top object.
                    let state_id = ui.make_persistent_id("hierarchy scene");
                    let mut collapsing = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
                    if new_child_of(scene, &state, None) {
                        collapsing.set_open(true);
                    }
                    collapsing.show_header(ui, |ui| scene_row(ui, &scene_name, &mut state)).body(|ui| {
                        if scene.object_count() == 0 {
                            inspector::empty_state(ui, "Empty scene", "Use + to add an object.");
                        } else {
                            tree(ui, scene, None, &mut state, None);
                        }
                    });
                    theme::stripes(ui, stripe_slot, state.rows.iter().map(|(_, r)| *r), full_width);
                    // The space below the tree, and the scene's row, take drops to the top.
                    let root_zone = empty_space(ui, &mut state);
                    moved = handle_drop(ui, t, scene, &state.rows, (root_zone, state.scene_row), &selection);
                } else {
                    // The object being renamed stays in the list, so a new object can be named.
                    let renaming = state.renaming.as_ref().map(|r| r.id);
                    let matches: Vec<StableId> = scene
                        .world_matrices()
                        .into_iter()
                        .map(|(id, _)| id)
                        .filter(|id| renaming == Some(*id) || scene.name(*id).is_some_and(|n| n.to_lowercase().contains(&filter)))
                        .collect();
                    if matches.is_empty() {
                        inspector::empty_state(ui, "No matches", "No object name contains the filter text.");
                    }
                    for id in matches {
                        let marks = (is_prefab(scene, id), Shown::of(scene, id), Seen::of(scene, &state.hidden, id));
                        ui.horizontal(|ui| draggable_row(ui, id, scene.name(id).unwrap_or("Object"), marks, &mut state));
                    }
                    theme::stripes(ui, stripe_slot, state.rows.iter().map(|(_, r)| *r), full_width);
                    empty_space(ui, &mut state);
                }
                script_dropped = script_drop(ui, t, &state.rows);
            });
        });
    });
    if state.scene_selected && !editor.scene_selected {
        editor.select_scene();
    } else if state.selected.is_some() {
        editor.scene_selected = false;
    }
    if !state.scene_selected || state.selected.is_some() {
        editor.selected = state.selected;
        editor.also_selected = std::mem::take(&mut state.also);
    }
    if let Some((id, modifiers)) = state.modified_click {
        if modifiers.shift
            && let Some(anchor) = editor.selected
        {
            // Shift: everything between the primary object and this row, in the order shown.
            let order: Vec<StableId> = state.rows.iter().map(|(row, _)| *row).collect();
            if let (Some(a), Some(b)) = (order.iter().position(|r| *r == anchor), order.iter().position(|r| *r == id)) {
                let (from, to) = (a.min(b), a.max(b));
                editor.select_only(Some(id));
                editor.also_selected = order[from..=to].iter().copied().filter(|r| *r != id).collect();
            }
        } else {
            editor.toggle_selected(id);
        }
    }
    // Files from the system: models and sounds become objects at the top.
    if let Some(files) = crate::file_drop::take(ui, area.inner_rect) {
        crate::file_drop::bring_in(editor, files, None, crate::file_drop::Place::Top);
    }
    if let Some((objects, mut drop)) = moved {
        // One undo step; each lands after the one before, keeping their order.
        let key = format!("hierarchy move {}", editor.gesture);
        for id in objects {
            if let Some(params) = drop_params(editor.session.scene(), id, drop) {
                editor.dispatch("scene.object.reparent", &params, Some(&key));
            }
            if let Drop::After(_) = drop {
                drop = Drop::After(id);
            }
        }
        editor.gesture += 1;
    }
    if let Some((id, on)) = state.switch {
        set_active(editor, &[id], on);
    }
    if let Some((id, hidden)) = state.hide {
        hide_in_scene_view(editor, id, hidden);
    }
    if let Some((id, module)) = script_dropped {
        editor.dispatch("scene.script.add", &json!({ "id": id, "module": module }), None);
    }
    match state.command {
        Some((COPY, _)) => editor.copy_selection(false),
        Some((PASTE, _)) => editor.paste(None),
        Some((SAVE_PREFAB, id)) => editor.save_as_prefab(id),
        Some((command, id)) => {
            editor.dispatch(command, &json!({ "id": id }), None);
        }
        None => {}
    }
    editor.renaming = state.renaming;
    if let Some((id, name)) = state.commit {
        let unchanged = editor.session.scene().name(id) == Some(name.as_str());
        if !name.is_empty() && !unchanged {
            editor.dispatch("scene.component.set", &json!({ "id": id, "component": "name", "value": name }), None);
        }
    }
    // One command, so one undo step; the new object is selected and named in place.
    if let Some((parent, mut params)) = state.add {
        params["parent"] = json!(parent);
        let created = editor.dispatch("scene.object.create", &params, None).and_then(|result| result["id"].as_str().and_then(|s| StableId::parse_hex(s).ok()));
        if let Some(id) = created {
            editor.select_only(Some(id));
            editor.renaming = Some(Rename { id, text: String::new(), focused: false });
        }
    }
}

/// True when the object being renamed is a new, not yet focused child of `parent` (`None`: the
/// top): its parent opens, so the name field is in view.
fn new_child_of(scene: &Scene, state: &RowState, parent: Option<StableId>) -> bool {
    state.renaming.as_ref().is_some_and(|r| !r.focused && scene.contains(r.id) && scene.parent(r.id) == parent)
}

/// The space below the tree: a right-click there opens the Add menu for a new top object.
/// Returns its rectangle, which also takes drops to the top.
fn empty_space(ui: &mut egui::Ui, state: &mut RowState) -> egui::Rect {
    // Not focusable: the scene's row is the keyboard's way to the same menu.
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ui.available_height().max(ROW_HEIGHT * 2.0)), egui::Sense::CLICK);
    context_menu(&response, false, |ui, by_key| {
        if let Some(params) = add_entries(ui, by_key) {
            state.add = Some((None, params));
        }
    });
    rect
}

/// True on the frame the menu key or Shift+F10 is pressed while `response` has keyboard focus.
pub(crate) fn menu_key(response: &egui::Response) -> bool {
    response.has_focus()
        && response.ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10) || i.consume_key(egui::Modifiers::NONE, egui::Key::Menu))
}

/// A context menu that opens on a right-click at the pointer, or by keyboard (`by_key`) under the
/// widget. `add_contents` is told whether the keyboard opened it, so its first entry can take
/// focus; Escape then gives focus back to the widget.
pub(crate) fn context_menu(response: &egui::Response, by_key: bool, add_contents: impl FnOnce(&mut egui::Ui, bool)) {
    let ctx = &response.ctx;
    let popup_id = egui::Popup::default_response_id(response);
    let place_id = popup_id.with("place");
    let keyboard_id = popup_id.with("keyboard");
    let open = if response.secondary_clicked() || by_key {
        let place = if by_key { response.rect.left_bottom() } else { ctx.pointer_interact_pos().unwrap_or_else(|| response.rect.left_bottom()) };
        ctx.data_mut(|d| {
            d.insert_temp(place_id, place);
            d.insert_temp(keyboard_id, by_key);
        });
        Some(egui::SetOpenCommand::Bool(true))
    } else if response.clicked() {
        Some(egui::SetOpenCommand::Bool(false))
    } else {
        None
    };
    let place = ctx.data(|d| d.get_temp::<egui::Pos2>(place_id)).unwrap_or_else(|| response.rect.left_bottom());
    let shown = egui::Popup::menu(response).open_memory(open).at_position(place).show(|ui| add_contents(ui, by_key));
    let from_keyboard = ctx.data(|d| d.get_temp::<bool>(keyboard_id)).unwrap_or(false);
    if shown.is_some() && from_keyboard && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        response.request_focus();
    }
    if !egui::Popup::is_id_open(ctx, popup_id) {
        ctx.data_mut(|d| d.remove::<bool>(keyboard_id));
    }
}

/// The entries of every Add menu: an empty object, then the ready-made ones. Returns the chosen
/// one's `scene.object.create` params. `focus_first` gives the first entry keyboard focus.
fn add_entries(ui: &mut egui::Ui, focus_first: bool) -> Option<Value> {
    ui.set_min_width(180.0);
    let mut chosen = None;
    let empty = ui.button(tl("Empty Object"));
    if focus_first {
        empty.request_focus();
    }
    if empty.clicked() {
        chosen = Some(json!({ "name": "Object" }));
    }
    ui.separator();
    for (label, params) in presets() {
        if ui.button(tl(label)).clicked() {
            chosen = Some(params);
        }
    }
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// Right-click menu of a row (also the menu key or Shift+F10). Opening it also selects the row's
/// object. Its Add list makes the new object a child of this one.
fn row_menu(response: &egui::Response, id: StableId, state: &mut RowState) {
    let by_key = menu_key(response);
    context_menu(response, by_key, |ui, by_key| {
        state.selected = Some(id);
        let rename = ui.button(tl("Rename")).on_hover_text(tl("F2 or double-click"));
        if by_key {
            rename.request_focus();
        }
        if rename.clicked() {
            state.renaming = Some(Rename { id, text: String::new(), focused: false });
            ui.close();
        }
        ui.menu_button(tl("Add"), |ui| {
            if let Some(params) = add_entries(ui, false) {
                state.add = Some((Some(id), params));
            }
        });
        for (label, command) in ROW_MENU {
            if ui.button(*label).clicked() {
                state.command = Some((command, id));
                ui.close();
            }
        }
    });
}

/// The in-place name field of the object being renamed. Enter or leaving the field keeps the new
/// name; Escape keeps the old one.
fn rename_field(ui: &mut egui::Ui, id: StableId, current: &str, width: f32, state: &mut RowState) {
    let Some(rename) = state.renaming.as_mut() else { return };
    if !rename.focused {
        rename.text = current.to_owned();
    }
    let response = ui.add_sized([width, LIST_ROW], egui::TextEdit::singleline(&mut rename.text).margin(egui::vec2(6.0, 1.0)).align(egui::Align2::LEFT_CENTER));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label("Object name"));
    if !rename.focused {
        response.request_focus();
        response.scroll_to_me(None);
        // Select the whole name, so typing replaces it.
        if let Some(mut text_state) = egui::text_edit::TextEditState::load(ui.ctx(), response.id) {
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(rename.text.chars().count()));
            text_state.cursor.set_char_range(Some(all));
            text_state.store(ui.ctx(), response.id);
        }
        rename.focused = true;
    } else if response.lost_focus() {
        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let text = rename.text.trim().to_owned();
        state.renaming = None;
        if !cancelled {
            state.commit = Some((id, text));
        }
    }
    state.rows.push((id, response.rect));
}

/// How wide the columns shown take, before the tree.
fn columns_width(columns: HierarchyColumns) -> f32 {
    let eye = if columns.hidden_in_scene_view { EYE_COLUMN } else { 0.0 };
    let active = if columns.active { ACTIVE_COLUMN } else { 0.0 };
    eye + active
}

/// An object's Active switch, in its column on the object's row (after the eyes, before the row's
/// indent), so the switches line up whatever the depth.
fn active_switch(ui: &mut egui::Ui, id: StableId, name: &str, shown: Shown, state: &mut RowState) {
    let mut on = shown != Shown::Off;
    let left = state.column + if state.columns.hidden_in_scene_view { EYE_COLUMN } else { 0.0 };
    let rect = egui::Rect::from_min_size(egui::pos2(left, ui.cursor().top()), egui::vec2(ACTIVE_COLUMN, LIST_ROW));
    // A child of its own over the column, so the row's cursor stays where the tree goes on.
    let mut column = ui
        .new_child(egui::UiBuilder::new().id_salt(("hierarchy active", id.as_u128())).max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    column.add_space(((ACTIVE_COLUMN - column.spacing().icon_width) / 2.0).max(0.0));
    let response = column.add(egui::Checkbox::without_text(&mut on));
    // No visible label: the accessible name says which object it switches.
    let label = crate::i18n::tf("Active: {name}", &[("name", name)]);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label.as_str()));
    let hint = match shown {
        Shown::ParentOff => tl("Switched on, but an object above it is off, so it is off too"),
        _ => tl("Switched on: drawn, has physics and runs its scripts. Switched off, it and everything under it are left out"),
    };
    if response.on_hover_text(hint).changed() {
        state.switch = Some((id, on));
    }
}

/// An object's eye of Hidden in Scene View, in the column at the panel's left edge on its row (before
/// the Active switches and the row's indent): open while the Scene view
/// shows it, closed and struck out while it hides it; a check box to screen readers, checked while
/// the object itself is hidden.
fn hide_toggle(ui: &mut egui::Ui, id: StableId, name: &str, seen: Seen, state: &mut RowState) {
    let t = theme::tokens(ui);
    let rect = egui::Rect::from_min_size(egui::pos2(state.column, ui.cursor().top()), egui::vec2(EYE_COLUMN, LIST_ROW));
    let response = ui.interact(rect, ui.make_persistent_id(("hierarchy hide", id.as_u128())), egui::Sense::click());
    let hidden = seen == Seen::Hidden;
    // No visible label: the accessible name says which object it hides.
    let label = crate::i18n::tf("Hidden in Scene View: {name}", &[("name", name)]);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, hidden, &label));
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, theme::RADIUS, t.control_active);
    } else if response.hovered() {
        painter.rect_filled(rect, theme::RADIUS, t.control_hover);
    }
    if response.has_focus() {
        painter.rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    // Hidden, it stands out; shown, it stays quiet. The shape tells them apart as well as the ink.
    let ink = if seen == Seen::Shown { t.text_muted } else { t.text };
    paint_eye(painter, rect.shrink(3.0), seen == Seen::Shown, egui::Stroke::new(1.4, ink));
    let hint = match seen {
        Seen::Shown => tl("Shown in the Scene view. Hide it there, with what is under it, while editing: the game still shows it"),
        Seen::Hidden => tl("Hidden in the Scene view, with what is under it, while editing; the game still shows it. Show it again"),
        Seen::ParentHidden => tl("An object above it is hidden in the Scene view, so it is hidden too. Hide it itself"),
    };
    if response.on_hover_text(hint).clicked() {
        state.hide = Some((id, !hidden));
    }
}

/// An eye in `r`: with its pupil while open, struck through while closed.
fn paint_eye(painter: &egui::Painter, r: egui::Rect, open: bool, stroke: egui::Stroke) {
    let c = r.center();
    let (w, h) = (r.width() * 0.5, r.height() * 0.32);
    let lid = |down: f32| -> Vec<egui::Pos2> {
        (0..=12)
            .map(|i| {
                let x = -1.0 + 2.0 * i as f32 / 12.0;
                egui::pos2(c.x + x * w, c.y + down * h * (1.0 - x * x))
            })
            .collect()
    };
    painter.add(egui::Shape::line(lid(1.0), stroke));
    painter.add(egui::Shape::line(lid(-1.0), stroke));
    if open {
        painter.circle_filled(c, h * 0.55, stroke.color);
    } else {
        painter.line_segment([egui::pos2(r.left() + 1.0, r.bottom() - 1.0), egui::pos2(r.right() - 1.0, r.top() + 1.0)], stroke);
    }
}

/// A row that can also be dragged with the primary button. Records its rectangle for drop targeting.
/// The secondary button stays free for the context menu. `(prefab, shown, seen)`: whether it is a
/// placed prefab, whether it is on, and whether the Scene view shows it.
fn draggable_row(ui: &mut egui::Ui, id: StableId, name: &str, (prefab, shown, seen): (bool, Shown, Seen), state: &mut RowState) {
    state.starts.push(ui.cursor().left());
    if state.columns.hidden_in_scene_view {
        hide_toggle(ui, id, name, seen, state);
    }
    if state.columns.active {
        active_switch(ui, id, name, shown, state);
    }
    let width = ui.available_width();
    if state.renaming.as_ref().is_some_and(|r| r.id == id) {
        rename_field(ui, id, name, width, state);
        return;
    }
    let is_selected = state.selected == Some(id) || state.also.contains(&id);
    // A placed prefab and an object off say so after the name, in words, not only by colour.
    let t = theme::tokens(ui);
    let mut tags = Vec::new();
    if prefab {
        tags.push(tl("prefab"));
    }
    match shown {
        Shown::On => {}
        Shown::Off => tags.push(tl("off")),
        Shown::ParentOff => tags.push(tl("parent off")),
    }
    match seen {
        Seen::Shown => {}
        Seen::Hidden => tags.push(tl("hidden")),
        Seen::ParentHidden => tags.push(tl("parent hidden")),
    }
    // Dimmed while off; the selected row keeps its colours, which contrast with its fill.
    let text = if shown == Shown::On || is_selected { egui::RichText::new(name) } else { egui::RichText::new(name).color(t.text_muted) };
    // No empty marker on other rows: it would add a space to their accessible name.
    let button = if tags.is_empty() {
        egui::Button::selectable(is_selected, (text, egui::Atom::grow()))
    } else {
        egui::Button::selectable(is_selected, (text, egui::Atom::grow(), egui::RichText::new(tags.join(" · ")).small().color(t.text_muted)))
    };
    let button = button.truncate().min_size(egui::vec2(width, LIST_ROW)).sense(egui::Sense::click_and_drag());
    let response = ui.add(button);
    let modifiers = ui.input(|i| i.modifiers);
    let adds = modifiers.command || modifiers.shift;
    if response.clicked() {
        if adds {
            state.modified_click = Some((id, modifiers));
        } else {
            state.selected = Some(id);
            state.also.clear();
        }
    }
    if response.double_clicked() {
        state.selected = Some(id);
        state.renaming = Some(Rename { id, text: String::new(), focused: false });
    }
    // A drag leaves the selection alone, so the Inspector keeps showing what it showed: an object
    // can then be dragged onto one of its fields (a script's object property).
    if response.drag_started_by(egui::PointerButton::Primary) {
        egui::DragAndDrop::set_payload(ui.ctx(), Dragged(id));
    }
    // A press that turned into a drag but ends on its own row was a click with a moving hand
    // (or a slow click): it selects.
    if !adds && response.drag_stopped_by(egui::PointerButton::Primary) && ui.ctx().pointer_interact_pos().is_some_and(|p| response.rect.contains(p)) {
        state.selected = Some(id);
        state.also.clear();
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
    {
        // A ghost of the name follows the pointer.
        let t = theme::tokens(ui);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("hierarchy drag ghost")));
        let galley = painter.layout_no_wrap(name.to_owned(), egui::TextStyle::Body.resolve(ui.style()), t.on_accent);
        let rect = egui::Rect::from_min_size(pointer + egui::vec2(12.0, 4.0), galley.size() + egui::vec2(16.0, 8.0));
        painter.rect_filled(rect, theme::RADIUS, t.accent);
        painter.galley(rect.min + egui::vec2(8.0, 4.0), galley, t.on_accent);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    row_menu(&response, id, state);
    state.rows.push((id, response.rect));
}

/// The scene's own row, named after its file: selecting it shows the scene in the Inspector. It is
/// not an object, so it cannot be dragged, renamed or deleted; objects dropped on it go to the top.
fn scene_row(ui: &mut egui::Ui, name: &str, state: &mut RowState) {
    let t = theme::tokens(ui);
    let selected = state.scene_selected && state.selected.is_none();
    let button = egui::Button::selectable(selected, (name, egui::Atom::grow(), egui::RichText::new(tl("scene")).small().color(t.text_muted)))
        .truncate()
        .min_size(egui::vec2(ui.available_width(), LIST_ROW));
    let response = ui.add(button).on_hover_text(tl("The scene: select it to see its file and settings in the Inspector"));
    if response.clicked() {
        state.scene_selected = true;
        state.selected = None;
        state.also.clear();
    }
    // Its context menu adds a top object, like the empty space below the tree; from the keyboard
    // too, as that space cannot take focus.
    let by_key = menu_key(&response);
    context_menu(&response, by_key, |ui, by_key| {
        if let Some(params) = add_entries(ui, by_key) {
            state.add = Some((None, params));
        }
    });
    state.scene_row = Some(response.rect);
}

fn is_prefab(scene: &Scene, id: StableId) -> bool {
    scene.get::<bayleaf_engine::scene::components::Prefab>(id).is_some()
}

/// Where the lines to an object's children start: under its arrow (`x`), below its row (`top`).
#[derive(Clone, Copy)]
struct Guide {
    x: f32,
    top: f32,
}

/// The rows of `parent`'s children, and theirs while open. Inside an object (`guide`), lines join
/// each child to it, where the personalization has them on.
fn tree(ui: &mut egui::Ui, scene: &Scene, parent: Option<StableId>, state: &mut RowState, guide: Option<Guide>) {
    // Each child's row, and where the line to it ends: before its arrow, or before its name.
    let mut joins: Vec<(egui::Rect, f32)> = Vec::new();
    for &id in scene.children(parent) {
        let name = scene.name(id).unwrap_or("Object").to_owned();
        let first_row = state.rows.len();
        let leaf = scene.children(Some(id)).is_empty();
        if leaf {
            ui.horizontal(|ui| {
                ui.add_space(ARROW_WIDTH);
                let marks = (is_prefab(scene, id), Shown::of(scene, id), Seen::of(scene, &state.hidden, id));
                draggable_row(ui, id, &name, marks, state);
            });
        } else {
            let state_id = ui.make_persistent_id(("hierarchy", id.as_u128()));
            let mut collapsing = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
            if new_child_of(scene, state, Some(id)) {
                collapsing.set_open(true);
            }
            let icon = ui.spacing().icon_width;
            let marks = (is_prefab(scene, id), Shown::of(scene, id), Seen::of(scene, &state.hidden, id));
            let header = collapsing.show_header(ui, |ui| draggable_row(ui, id, &name, marks, state));
            // The children's lines start under this row's arrow, which ends where the row begins.
            let below = state.rows.get(first_row).zip(state.starts.get(first_row)).map(|((_, row), start)| Guide { x: start - icon / 2.0, top: row.bottom() });
            header.body(|ui| tree(ui, scene, Some(id), state, below));
        }
        // The lines join each row where it begins, at its name.
        if let (Some((_, row)), Some(start)) = (state.rows.get(first_row), state.starts.get(first_row)) {
            let end = if leaf { start - 4.0 } else { start - ARROW_WIDTH + 1.0 };
            joins.push((*row, end));
        }
    }
    if let Some(guide) = guide
        && crate::personalization::current(ui.ctx()).tree_lines
    {
        paint_guides(ui, guide, &joins);
    }
}

/// Lines from a parent's arrow down its children, with a short one across to each: the last child's
/// turns the corner.
fn paint_guides(ui: &egui::Ui, guide: Guide, joins: &[(egui::Rect, f32)]) {
    let Some((last, _)) = joins.last() else { return };
    let painter = ui.painter();
    let stroke = egui::Stroke::new(1.0, theme::tokens(ui).guide);
    let x = painter.round_to_pixel_center(guide.x);
    painter.vline(x, guide.top..=painter.round_to_pixel_center(last.center().y), stroke);
    for (row, end) in joins {
        if *end > x {
            painter.hline(x..=*end, painter.round_to_pixel_center(row.center().y), stroke);
        }
    }
}

/// While a script is dragged from the Project panel: outlines the object row under the pointer,
/// and on release returns that object and the script to add to it.
fn script_drop(ui: &egui::Ui, t: &Tokens, rows: &[(StableId, egui::Rect)]) -> Option<(StableId, String)> {
    let module = crate::project::dragged_script(ui.ctx())?;
    let pointer = ui.ctx().pointer_interact_pos()?;
    let full_width = |rect: egui::Rect| egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range());
    let (id, rect) = rows.iter().find(|(_, rect)| full_width(*rect).contains(pointer))?;
    ui.painter().rect_stroke(full_width(*rect), theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    egui::DragAndDrop::clear_payload(ui.ctx());
    Some((*id, module))
}

/// While an object is dragged: shows where it would land, and on release returns the objects that
/// move (the dragged one, or the whole `selection` when it is in it) and where.
fn handle_drop(
    ui: &mut egui::Ui,
    t: &Tokens,
    scene: &Scene,
    rows: &[(StableId, egui::Rect)],
    (root_zone, scene_row): (egui::Rect, Option<egui::Rect>),
    selection: &[StableId],
) -> Option<(Vec<StableId>, Drop)> {
    let dragged = egui::DragAndDrop::payload::<Dragged>(ui.ctx())?.0;
    let objects = if selection.contains(&dragged) { selection.to_vec() } else { vec![dragged] };
    let pointer = ui.ctx().pointer_interact_pos()?;
    let full_width = |rect: egui::Rect| egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range());
    let target = rows
        .iter()
        .find(|(_, rect)| full_width(*rect).contains(pointer))
        .map(|(id, rect)| {
            let fraction = (pointer.y - rect.top()) / rect.height().max(1.0);
            let drop = if fraction < EDGE_ZONE {
                Drop::Before(*id)
            } else if fraction > 1.0 - EDGE_ZONE {
                Drop::After(*id)
            } else {
                Drop::Into(*id)
            };
            (drop, *rect)
        })
        .or_else(|| scene_row.filter(|row| full_width(*row).contains(pointer)).map(|row| (Drop::Root, row)))
        .or_else(|| root_zone.contains(pointer).then_some((Drop::Root, root_zone)));
    let (drop, rect) = target?;
    // Refused when it would put an object inside itself, or move nothing.
    let fits = objects.iter().all(|o| !drop_target(scene, drop).is_some_and(|p| p == *o || is_descendant(scene, p, *o)))
        && objects.iter().any(|o| drop_params(scene, *o, drop).is_some());

    // Text colour: it contrasts with both plain rows and the accent-filled selected row.
    let stroke = egui::Stroke::new(2.0, if fits { t.text } else { t.error });
    let painter = ui.painter();
    match drop {
        Drop::Before(_) => {
            painter.hline(rect.x_range(), rect.top(), stroke);
        }
        Drop::After(_) => {
            painter.hline(rect.x_range(), rect.bottom(), stroke);
        }
        Drop::Into(_) => {
            painter.rect_stroke(rect, theme::RADIUS, stroke, egui::StrokeKind::Inside);
        }
        Drop::Root => {
            painter.hline(rect.x_range(), rect.top() + 2.0, stroke);
        }
    }
    if !fits {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
    }

    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        return fits.then_some((objects, drop));
    }
    None
}

/// The parent an object dropped at `drop` would get (`None` at the top).
fn drop_target(scene: &Scene, drop: Drop) -> Option<StableId> {
    match drop {
        Drop::Root => None,
        Drop::Into(target) => Some(target),
        Drop::Before(target) | Drop::After(target) => scene.parent(target),
    }
}

/// `scene.object.reparent` params for dropping `dragged` at `drop`, or `None` when the drop would
/// change nothing or would put an object inside itself.
fn drop_params(scene: &Scene, dragged: StableId, drop: Drop) -> Option<Value> {
    let (parent, index) = match drop {
        Drop::Root => (None, None),
        Drop::Into(target) => (Some(target), None),
        Drop::Before(target) | Drop::After(target) => {
            let parent = scene.parent(target);
            let siblings = scene.children(parent);
            let mut index = siblings.iter().position(|s| *s == target)?;
            if matches!(drop, Drop::After(_)) {
                index += 1;
            }
            // The index is taken after `dragged` leaves its old place.
            if let Some(old) = siblings.iter().position(|s| *s == dragged)
                && old < index
            {
                index -= 1;
            }
            (parent, Some(index))
        }
    };
    if let Some(parent) = parent
        && (parent == dragged || is_descendant(scene, parent, dragged))
    {
        return None;
    }
    let same_place = scene.parent(dragged) == parent
        && match index {
            Some(index) => scene.children(parent).get(index) == Some(&dragged),
            None => scene.children(parent).last() == Some(&dragged),
        };
    if same_place {
        return None;
    }
    Some(json!({ "id": dragged, "parent": parent, "index": index }))
}

/// True when `candidate` is somewhere below `ancestor`.
fn is_descendant(scene: &Scene, candidate: StableId, ancestor: StableId) -> bool {
    let mut current = scene.parent(candidate);
    while let Some(parent) = current {
        if parent == ancestor {
            return true;
        }
        current = scene.parent(parent);
    }
    false
}

/// Ready-made objects: `scene.object.create` params with their components.
fn presets() -> Vec<(&'static str, Value)> {
    // A basic shape: the project's file of it, which meshes name as their model.
    let mesh = |name: &str, shape: Shape, position: [f32; 3], scale: [f32; 3]| {
        json!({
            "name": name,
            "components": {
                "mesh": {"model": shape.model(), "color": [0.8, 0.8, 0.8, 1.0], "metallic": 0.0, "roughness": 0.5},
                "transform": {"position": position, "rotation": [0.0, 0.0, 0.0], "scale": scale},
            },
        })
    };
    vec![
        ("Cube", mesh("Cube", Shape::Cube, [0.0, 0.5, 0.0], [1.0; 3])),
        ("Sphere", mesh("Sphere", Shape::Sphere, [0.0, 0.5, 0.0], [1.0; 3])),
        ("Plane", mesh("Plane", Shape::Plane, [0.0, 0.0, 0.0], [10.0, 1.0, 10.0])),
        (
            "Sprite",
            json!({"name": "Sprite", "components": {"sprite": null, "transform": {"position": [0.0, 0.5, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}}}),
        ),
        (
            "Camera",
            json!({"name": "Camera", "components": {"camera": null, "transform": {"position": [0.0, 2.0, 6.0], "rotation": [-15.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}}}),
        ),
        (
            "Directional Light",
            json!({"name": "Directional Light", "components": {"directionalLight": null, "transform": {"position": [0.0, 5.0, 0.0], "rotation": [-50.0, 30.0, 0.0], "scale": [1.0, 1.0, 1.0]}}}),
        ),
        (
            "Point Light",
            json!({"name": "Point Light", "components": {"pointLight": null, "transform": {"position": [0.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}}}),
        ),
        (
            "Spot Light",
            json!({"name": "Spot Light", "components": {"spotLight": null, "transform": {"position": [0.0, 4.0, 0.0], "rotation": [-90.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}}}),
        ),
    ]
}

/// Switches `ids` on or off as one undo step, and says what it did in the status bar, read out:
/// what is under them changes away from the switch that has the focus.
pub(crate) fn set_active(editor: &mut Editor, ids: &[StableId], on: bool) {
    if editor.dispatch("scene.object.setActive", &json!({ "ids": ids, "active": on }), None).is_none() {
        return;
    }
    let name = match ids {
        [one] => editor.session.scene().name(*one).unwrap_or("Object").to_owned(),
        _ => String::new(),
    };
    let said = match (ids.len(), on) {
        (1, true) => crate::i18n::tf("{name} switched on, with what is under it", &[("name", &name)]),
        (1, false) => crate::i18n::tf("{name} switched off, with what is under it", &[("name", &name)]),
        (n, true) => crate::i18n::tn(n as u64, "1 object switched on", "{n} objects switched on"),
        (n, false) => crate::i18n::tn(n as u64, "1 object switched off", "{n} objects switched off"),
    };
    editor.status = said.clone();
    editor.said = Some(said);
}

/// Hides `id` in the Scene view, with what is under it, or shows it again, and says so in the status
/// bar, read out: the rows under it change away from the eye that has the focus.
fn hide_in_scene_view(editor: &mut Editor, id: StableId, hidden: bool) {
    if editor.dispatch("scene.view.hide", &json!({ "ids": [id], "hidden": hidden }), None).is_none() {
        return;
    }
    let name = editor.session.scene().name(id).unwrap_or("Object").to_owned();
    let said = if hidden {
        crate::i18n::tf("{name} hidden in the Scene view, with what is under it", &[("name", &name)])
    } else {
        crate::i18n::tf("{name} shown in the Scene view", &[("name", &name)])
    };
    editor.status = said.clone();
    editor.said = Some(said);
}

/// While the Scene view hides objects: how many, and Show All, which brings them back.
fn hidden_line(editor: &mut Editor, ui: &mut egui::Ui) {
    let count = editor.session.hidden_in_scene_view().iter().filter(|id| editor.session.scene().contains(**id)).count();
    if count == 0 {
        return;
    }
    let t = theme::tokens(ui);
    let mut show_all = false;
    ui.horizontal(|ui| {
        let said = crate::i18n::tn(count as u64, "1 object hidden in the Scene view", "{n} objects hidden in the Scene view");
        ui.label(egui::RichText::new(said).small().color(t.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let button = ui.add(egui::Button::new(egui::RichText::new(tl("Show All")).small()));
            let label = tl("Show All in Scene View");
            ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(label));
            show_all = button.on_hover_text(tl("Show every object hidden in the Scene view again")).clicked();
        });
    });
    if show_all && editor.dispatch("scene.view.showAll", &Value::Null, None).is_some() {
        let said = tl("Every object shown in the Scene view again").to_owned();
        editor.status = said.clone();
        editor.said = Some(said);
    }
}

/// The Columns menu: which columns of row controls the Hierarchy shows at its left edge. The choice
/// is the person's own, kept with the editor's settings.
fn columns_menu(editor: &mut Editor, ui: &mut egui::Ui) {
    let columns = &mut editor.personalization.hierarchy_columns;
    let button = egui::Button::new("…").min_size(egui::vec2(ROW_HEIGHT, ROW_HEIGHT));
    let (menu, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        ui.label(egui::RichText::new(tl("Columns")).small().color(theme::tokens(ui).text_muted));
        ui.checkbox(&mut columns.hidden_in_scene_view, tl("Hidden in Scene View"))
            .on_hover_text(tl("The eye on each row that hides the object in the Scene view while editing"));
        ui.checkbox(&mut columns.active, tl("Active")).on_hover_text(tl("The switch on each row that turns the object on or off"));
    });
    let label = tl("Hierarchy Columns");
    ui.ctx().accesskit_node_builder(menu.id, |node| node.set_label(label));
    menu.on_hover_text(tl("Choose which columns of row controls the Hierarchy shows"));
}

/// A small Add button (empty object and ready-made objects), the search field and the Columns menu.
fn toolbar(editor: &mut Editor, ui: &mut egui::Ui) {
    let mut action: Option<Value> = None;
    ui.horizontal(|ui| {
        let add_size = egui::vec2(ROW_HEIGHT, ROW_HEIGHT);
        let (add, _) = egui::containers::menu::MenuButton::from_button(egui::Button::new(egui::RichText::new("+").strong()).min_size(add_size)).ui(ui, |ui| {
            action = add_entries(ui, false);
        });
        ui.ctx().accesskit_node_builder(add.id, |node| node.set_label("Add Object"));
        add.on_hover_text(tl("Add an object"));
        let search = ui.add_sized(
            [(ui.available_width() - ROW_HEIGHT - ui.spacing().item_spacing.x).max(ROW_HEIGHT), ROW_HEIGHT],
            egui::TextEdit::singleline(&mut editor.hierarchy_filter).hint_text(tl("Search")).align(egui::Align2::LEFT_CENTER),
        );
        // The hint is not an accessible name; give the field one.
        ui.ctx().accesskit_node_builder(search.id, |node| node.set_label("Search objects"));
        columns_menu(editor, ui);
    });
    if let Some(params) = action {
        editor.dispatch("scene.object.create", &params, None);
    }
}

#[cfg(test)]
mod tests {
    use super::{Drop, drop_params};
    use bayleaf_engine::scene::Scene;

    #[test]
    fn drops_are_planned_like_the_tree_shows_them() {
        let mut scene = Scene::new();
        let a = scene.create_object(None, "A").unwrap();
        let b = scene.create_object(None, "B").unwrap();
        let c = scene.create_object(None, "C").unwrap();
        // Into: b becomes a child of a.
        assert_eq!(drop_params(&scene, b, Drop::Into(a)).unwrap()["parent"], a.to_hex());
        // After c, moving a forward: a leaves index 0, so it lands at the end (index 2).
        assert_eq!(drop_params(&scene, a, Drop::After(c)).unwrap()["index"], 2);
        // Before a, moving c backward: index 0.
        assert_eq!(drop_params(&scene, c, Drop::Before(a)).unwrap()["index"], 0);
        // Dropping where it already is changes nothing.
        assert!(drop_params(&scene, b, Drop::After(a)).is_none());
    }

    #[test]
    fn an_object_cannot_be_dropped_into_itself_or_its_descendants() {
        let mut scene = Scene::new();
        let a = scene.create_object(None, "A").unwrap();
        let child = scene.create_object(Some(a), "Child").unwrap();
        assert!(drop_params(&scene, a, Drop::Into(a)).is_none());
        assert!(drop_params(&scene, a, Drop::Into(child)).is_none());
        assert!(drop_params(&scene, child, Drop::Root).is_some());
    }
}

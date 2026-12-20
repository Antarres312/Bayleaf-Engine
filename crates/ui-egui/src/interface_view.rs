//! The Interface panel: edits a game interface layout (`.bui`) visually. On the left the element
//! tree, with buttons to add, remove and move elements; in the middle the layout as a game shows
//! it at a chosen screen size, where a click picks an element; on the right the picked element's
//! fields and its own style. Every change goes through the `ui.element.*` commands and is written
//! at once; Undo puts back the layout as it was before the last change.

use std::path::PathBuf;

use bayleaf_interface::{Element, Kind, Layout, Shown};
use serde_json::{Value, json};

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};

/// Most changes Undo goes back through.
const HISTORY: usize = 100;

/// The most of the tab's width the element tree and the element's fields may take; the preview
/// keeps the rest.
const TREE_SHARE: f32 = 0.3;
const FIELDS_SHARE: f32 = 0.4;

/// The panel's own state: the layout open, the element picked, and the fields being edited.
#[derive(Default)]
pub(crate) struct InterfaceView {
    /// The layout open, as a full path.
    pub(crate) path: Option<PathBuf>,
    pub(crate) selected: Vec<usize>,
    screen: usize,
    /// The picked element's fields as being edited (without its children), and where it is.
    draft: Option<(Vec<usize>, Element)>,
    /// The layout before each change, newest last.
    history: Vec<Layout>,
    /// What the file held after the panel's last change: when another program changes it, Undo
    /// would put back an old copy over its work, so the history goes.
    written: Option<bayleaf_core::files::OnDisk>,
}

impl InterfaceView {
    /// The panel with `path` open and its root picked.
    pub(crate) fn open(path: &std::path::Path) -> Self {
        Self { path: Some(path.to_path_buf()), ..Self::default() }
    }
}

/// A kind's name as the panel shows it.
fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Panel => "Panel",
        Kind::Row => "Row",
        Kind::Column => "Column",
        Kind::Text => "Text",
        Kind::Image => "Image",
        Kind::Button => "Button",
        Kind::Toggle => "Toggle",
        Kind::Slider => "Slider",
        Kind::TextField => "Text Field",
        Kind::List => "List",
        Kind::Progress => "Progress Bar",
        Kind::Part => "Part",
        Kind::Stick => "Virtual Stick",
        Kind::ScreenButton => "On-Screen Button",
    }
}

/// When an on-screen control shows, as the panel says it.
fn shown_label(shown: Shown) -> &'static str {
    match shown {
        Shown::Touch => "On Touch Devices",
        Shown::Always => "Always",
    }
}

/// How a box lays its children: in one line, wrapping onto more lines, or in a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrangement {
    OneLine,
    Wrapping,
    Grid,
}

impl Arrangement {
    const ALL: [Arrangement; 3] = [Arrangement::OneLine, Arrangement::Wrapping, Arrangement::Grid];

    fn label(self) -> &'static str {
        match self {
            Arrangement::OneLine => "In One Line",
            Arrangement::Wrapping => "Wrapping",
            Arrangement::Grid => "In a Grid",
        }
    }

    /// What an element's own style says.
    fn of(style: &std::collections::BTreeMap<String, String>) -> Self {
        if style.get("columns").is_some_and(|c| c.trim().parse::<u16>().is_ok_and(|n| n > 0)) {
            Arrangement::Grid
        } else if style.get("wrap").is_some_and(|w| w.trim() == "true") {
            Arrangement::Wrapping
        } else {
            Arrangement::OneLine
        }
    }

    /// Writes it into an element's own style.
    fn set(self, style: &mut std::collections::BTreeMap<String, String>) {
        style.remove("wrap");
        style.remove("columns");
        match self {
            Arrangement::OneLine => {}
            Arrangement::Wrapping => {
                style.insert("wrap".to_owned(), "true".to_owned());
            }
            Arrangement::Grid => {
                style.insert("columns".to_owned(), "4".to_owned());
            }
        }
    }
}

/// Where an overlay sits in its parent: its `anchor` value and how the panel says it.
const ANCHORS: [(&str, &str); 9] = [
    ("topLeft", "Top Left"),
    ("top", "Top"),
    ("topRight", "Top Right"),
    ("left", "Left"),
    ("center", "Middle"),
    ("right", "Right"),
    ("bottomLeft", "Bottom Left"),
    ("bottom", "Bottom"),
    ("bottomRight", "Bottom Right"),
];

/// The Arrangement section: how a box lays its children (one line, wrapping, a grid of so many
/// columns), and whether an element lies in its parent's flow or over it, and where. Each writes
/// the style properties it stands for; true once a change is finished.
fn arrangement_fields(ui: &mut egui::Ui, t: &theme::Tokens, draft: &mut Element, is_root: bool) -> bool {
    let mut done = false;
    if draft.kind.holds_children() {
        let now = Arrangement::of(&draft.style);
        crate::value_editor::row(ui, t, "Children", |ui, label, width| {
            let mut pick = now;
            craft_ui::ComboBox::from_id_salt("interface arrangement")
                .width(width)
                .selected_text(tl(pick.label()))
                .show_ui(ui, |ui| {
                    for a in Arrangement::ALL {
                        ui.selectable_value(&mut pick, a, tl(a.label()));
                    }
                })
                .response
                .on_hover_text(tl("How it lays out what it holds: in one line, going on to the next line when one is full, or in a grid of columns"))
                .labelled_by(label);
            if pick != now {
                pick.set(&mut draft.style);
                done = true;
            }
        });
        if now == Arrangement::Grid {
            crate::value_editor::row(ui, t, "Columns", |ui, label, _| {
                let mut columns: u16 = draft.style.get("columns").and_then(|c| c.trim().parse().ok()).unwrap_or(1);
                let r = ui.add(egui::DragValue::new(&mut columns).range(1..=bayleaf_interface::MAX_COLUMNS)).wrap_drag().labelled_by(label);
                if r.changed() {
                    draft.style.insert("columns".to_owned(), columns.to_string());
                }
                done |= r.lost_focus() || r.drag_stopped() || (r.changed() && !r.dragged() && !r.has_focus());
            });
        }
    }
    if !is_root {
        let over = draft.style.get("position").is_some_and(|p| p.trim() == "overlay");
        crate::value_editor::row(ui, t, "Position", |ui, label, width| {
            let mut pick = over;
            let say = |over: bool| tl(if over { "Over the Parent" } else { "In the Flow" });
            craft_ui::ComboBox::from_id_salt("interface position")
                .width(width)
                .selected_text(say(pick))
                .show_ui(ui, |ui| {
                    for choice in [false, true] {
                        ui.selectable_value(&mut pick, choice, say(choice));
                    }
                })
                .response
                .on_hover_text(tl("In its parent's line with the others, or lying over the parent where its anchor puts it, drawn over the others"))
                .labelled_by(label);
            if pick != over {
                if pick {
                    draft.style.insert("position".to_owned(), "overlay".to_owned());
                    draft.style.entry("anchor".to_owned()).or_insert_with(|| "center".to_owned());
                } else {
                    for property in ["position", "anchor", "offset"] {
                        draft.style.remove(property);
                    }
                }
                done = true;
            }
        });
        if over {
            crate::value_editor::row(ui, t, "Anchor", |ui, label, width| {
                let now = draft.style.get("anchor").map_or("topLeft", |a| a.trim()).to_owned();
                let mut pick = now.clone();
                let say = |value: &str| tl(ANCHORS.iter().find(|(v, _)| *v == value).map_or("Top Left", |(_, l)| *l));
                craft_ui::ComboBox::from_id_salt("interface anchor")
                    .width(width)
                    .selected_text(say(&pick))
                    .show_ui(ui, |ui| {
                        for (value, words) in ANCHORS {
                            ui.selectable_value(&mut pick, value.to_owned(), tl(words));
                        }
                    })
                    .response
                    .labelled_by(label);
                if pick != now {
                    draft.style.insert("anchor".to_owned(), pick);
                    done = true;
                }
            });
        }
    }
    done
}

/// How a row of the tree reads: the kind, then the name or the text.
fn row_label(element: &Element) -> String {
    let kind = tl(kind_label(element.kind));
    let named = match (element.kind, element.name.is_empty()) {
        (_, false) => element.name.as_str(),
        (Kind::Part, true) => element.layout.as_str(),
        (_, true) => element.text.lines().next().unwrap_or_default(),
    };
    if named.is_empty() { kind.to_owned() } else { format!("{kind}: {named}") }
}

/// The element's fields without its children, as the commands take them.
fn fields(element: &Element) -> serde_json::Map<String, Value> {
    let mut without = element.clone();
    without.children.clear();
    let mut map = match serde_json::to_value(&without) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    map.remove("children");
    // Fields left at their default are not written; give them back, so clearing one clears it.
    for (key, empty) in [
        ("name", json!("")),
        ("classes", json!([])),
        ("text", json!("")),
        ("image", json!("")),
        ("layout", json!("")),
        ("onClick", json!("")),
        ("bind", json!("")),
        ("style", json!({})),
        ("texts", json!({})),
        ("shown", json!("touch")),
    ] {
        map.entry(key).or_insert(empty);
    }
    map.entry("value").or_insert(json!(0.0));
    map.entry("min").or_insert(json!(0.0));
    map.entry("max").or_insert(json!(1.0));
    map
}

/// What the panel asks for after drawing.
enum Change {
    Add(Kind),
    /// A column bound to the game's language menu.
    AddLanguageMenu,
    Remove,
    /// Up (-1) or down (+1) among its siblings.
    Shift(isize),
    /// Out of its parent, after it.
    Out,
    /// Into the sibling before it, last.
    In,
    /// Dragged in the tree: the element at the first path into the second, at an index counted
    /// without it.
    Place(Vec<usize>, Vec<usize>, usize),
    /// Into a layout file of its own, used here as a part.
    SaveAsPart,
    /// The picked part's layout, opened in the panel.
    OpenPart(String),
    Set(Vec<usize>, serde_json::Map<String, Value>),
    Undo,
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let Some(path) = editor.interface_view.path.clone() else {
        crate::inspector::empty_state(ui, "No interface open", "Double-click an interface (.bui) in the Project panel to edit it here.");
        return;
    };
    let base = editor.session.script_dir();
    let relative = path.strip_prefix(&base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    let loaded = crate::game_interface::loaded(&mut editor.game_interfaces, &base, &relative);
    let mut change = None;
    let mut view = std::mem::take(&mut editor.interface_view);
    if !view.history.is_empty() && view.written.as_mut().is_some_and(|w| matches!(w.check(&path), bayleaf_core::files::Since::Changed(_))) {
        view.history.clear();
        view.written = None;
        editor.status = tf("{file} changed on disk: Undo starts again from it", &[("file", &relative)]);
    }

    // The file, Undo, and the screen size the preview stands for.
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(&relative).strong());
        if ui
            .add_enabled(!view.history.is_empty(), egui::Button::new(tl("Undo")))
            .on_hover_text(tl("Put the layout back as it was before the last change"))
            .clicked()
        {
            change = Some(Change::Undo);
        }
        let screens = crate::game_interface::PREVIEW_SCREENS;
        let chosen = view.screen.min(screens.len() - 1);
        let label = ui.label(tl("Screen"));
        craft_ui::ComboBox::from_id_salt("interface panel screen")
            .selected_text(tl(screens[chosen].0))
            .show_ui(ui, |ui| {
                for (i, (name, _)) in screens.iter().enumerate() {
                    if ui.selectable_label(i == chosen, tl(name)).clicked() {
                        view.screen = i;
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    ui.separator();
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(problem) => {
            ui.add(egui::Label::new(egui::RichText::new(tf("This interface does not read: {problem}", &[("problem", &problem)])).color(t.text)).wrap());
            editor.interface_view = view;
            return;
        }
    };
    let layout = &loaded.layout;
    if layout.element_at(&view.selected).is_none() {
        view.selected.clear();
    }
    // The draft follows the picked element, and the file when nothing is being typed.
    let picked = layout.element_at(&view.selected).cloned().map(|mut e| {
        e.children.clear();
        e
    });
    let typing = ui.ctx().memory(|m| m.focused().is_some()) && view.draft.as_ref().is_some_and(|(at, _)| *at == view.selected);
    if !typing || view.draft.is_none() {
        view.draft = picked.map(|e| (view.selected.clone(), e));
    }

    // The tree and the element's fields share the tab with the preview: each keeps to its part of
    // the tab, however wide it was dragged or its content pushed it, so the preview never goes.
    let room = ui.available_width();
    let (tree_max, fields_max) = (room * TREE_SHARE, room * FIELDS_SHARE);
    egui::Panel::left("interface tree").resizable(true).default_size(180.0).min_size(140.0).max_size(tree_max).frame(egui::Frame::new()).show(ui, |ui| {
        tree_tools(ui, layout, &view, &mut change);
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::dense(ui);
            tree(ui, &layout.root, &mut Vec::new(), &mut view.selected, &mut change);
        });
    });
    egui::Panel::right("interface element")
        .resizable(true)
        .default_size(250.0)
        .min_size(200.0)
        .max_size(fields_max)
        .frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if let Some((at, draft)) = view.draft.as_mut() {
                    // A part's named elements that show text, with the part's own text.
                    let inside: Vec<(String, String)> = if draft.kind == Kind::Part {
                        bayleaf_interface::Layout::load(&editor.session.script_dir().join(&draft.layout))
                            .map(|part| {
                                part.root
                                    .walk()
                                    .into_iter()
                                    .filter(|e| !e.name.is_empty() && matches!(e.kind, Kind::Text | Kind::Button | Kind::Toggle | Kind::TextField))
                                    .map(|e| (e.name.clone(), e.text.clone()))
                                    .collect()
                            })
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    // Events the project's scripts declare, which On Click can trigger.
                    let mut events: Vec<String> = Vec::new();
                    let base = editor.session.script_dir();
                    for module in editor.project.script_files() {
                        events.extend(editor.script_info.events(&base.join(module)).into_iter().map(|e| e.name));
                    }
                    events.sort();
                    events.dedup();
                    // The project's images and layouts an Image or a Part may name: an interface
                    // shows PNG and JPEG images and Camera Pictures only, and a layout is not
                    // offered inside itself.
                    let images: Vec<String> = editor
                        .project
                        .shown_image_files()
                        .into_iter()
                        .filter(|f| {
                            let f = f.to_ascii_lowercase();
                            [".png", ".jpg", ".jpeg", ".bpicture"].iter().any(|e| f.ends_with(e))
                        })
                        .collect();
                    let layouts: Vec<String> = editor.project.interface_files().into_iter().filter(|f| f.replace('\\', "/") != relative).collect();
                    let files = ElementFiles { images: &images, layouts: &layouts };
                    if let Some(set) = element_fields(ui, t, draft, at.is_empty(), &inside, &events, &files) {
                        change = Some(Change::Set(at.clone(), set));
                    }
                } else {
                    crate::inspector::empty_state(ui, "Nothing picked", "Pick an element in the tree or the preview.");
                }
            });
        });
    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin::same(8))).show(ui, |ui| {
        let screen = crate::game_interface::PREVIEW_SCREENS[view.screen.min(crate::game_interface::PREVIEW_SCREENS.len() - 1)].1;
        let room = ui.available_size();
        match crate::game_interface::preview(ui, room, screen, &base, &relative, &mut editor.game_interfaces) {
            Ok(shown) => {
                // A click picks the smallest element under the pointer.
                let response = ui.interact(shown.area, ui.scope_id().with("interface preview pick"), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tl("Interface preview")));
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                    && let Some((_, at)) = shown.elements.iter().filter(|(r, _)| r.contains(pos)).min_by(|a, b| (a.0.area()).total_cmp(&b.0.area()))
                {
                    view.selected = at.clone();
                }
                if let Some((rect, _)) = shown.elements.iter().find(|(_, at)| *at == view.selected) {
                    ui.painter().rect_stroke(rect.expand(1.0), 2.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
                }
            }
            Err(problem) => {
                ui.label(problem);
            }
        }
    });

    if let Some(change) = change {
        apply(editor, &mut view, layout, &relative, change);
    }
    editor.interface_view = view;
}

/// Add (a menu of kinds), Remove and the moves, for the picked element.
fn tree_tools(ui: &mut egui::Ui, layout: &Layout, view: &InterfaceView, change: &mut Option<Change>) {
    let at = &view.selected;
    let Some((index, parent_at)) = at.split_last() else {
        ui.horizontal_wrapped(|ui| add_menu(ui, change));
        return;
    };
    let siblings = layout.element_at(parent_at).map_or(0, |p| p.children.len());
    let before_holds = index.checked_sub(1).and_then(|i| layout.element_at(parent_at)?.children.get(i)).is_some_and(|e| e.kind.holds_children());
    ui.horizontal_wrapped(|ui| {
        add_menu(ui, change);
        if ui.button(tl("Remove")).on_hover_text(tl("Remove the picked element and what it holds")).clicked() {
            *change = Some(Change::Remove);
        }
        if ui.add_enabled(*index > 0, egui::Button::new(tl("Up"))).on_hover_text(tl("Move it before the element above")).clicked() {
            *change = Some(Change::Shift(-1));
        }
        if ui.add_enabled(index + 1 < siblings, egui::Button::new(tl("Down"))).on_hover_text(tl("Move it after the element below")).clicked() {
            *change = Some(Change::Shift(1));
        }
        if ui.add_enabled(!parent_at.is_empty(), egui::Button::new(tl("Out"))).on_hover_text(tl("Move it out of the element holding it")).clicked() {
            *change = Some(Change::Out);
        }
        if ui.add_enabled(before_holds, egui::Button::new(tl("In"))).on_hover_text(tl("Move it into the element above it, last")).clicked() {
            *change = Some(Change::In);
        }
        match layout.element_at(at) {
            Some(part) if part.kind == Kind::Part => {
                if ui.button(tl("Open Part")).on_hover_text(tl("Edit the part's own layout; every interface using it changes")).clicked() {
                    *change = Some(Change::OpenPart(part.layout.clone()));
                }
            }
            Some(_)
                if ui
                    .button(tl("Save as Part"))
                    .on_hover_text(tl("Keep it and what it holds as a layout of its own, used here as a part and ready for other interfaces"))
                    .clicked() =>
            {
                *change = Some(Change::SaveAsPart);
            }
            _ => {}
        }
    });
}

fn add_menu(ui: &mut egui::Ui, change: &mut Option<Change>) {
    ui.menu_button(tl("Add"), |ui| {
        for kind in Kind::ALL {
            if ui.button(tl(kind_label(kind))).clicked() {
                *change = Some(Change::Add(kind));
                ui.close();
            }
        }
        ui.separator();
        let menu = ui
            .button(tl("Language Menu"))
            .on_hover_text(tl("A column that holds a button for each of the game's languages while it plays; pressing one plays in it"));
        if menu.clicked() {
            *change = Some(Change::AddLanguageMenu);
            ui.close();
        }
    })
    .response
    .on_hover_text(tl("Add an element into the picked one, or after it"));
}

/// An element being dragged in the tree, by its path.
#[derive(Clone, Debug)]
struct Dragged(Vec<usize>);

/// Where a dragged element goes when let go over a row: before it, into it (last), or after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drop {
    Before,
    Into,
    After,
}

/// Where `from` lands when dropped `how` on the row at `on`: the element to go into and the index
/// there, counted without `from` (as `ui.element.move` takes it); `None` onto itself or inside it.
fn drop_target(from: &[usize], on: &[usize], how: Drop, holds: usize) -> Option<(Vec<usize>, usize)> {
    if on.starts_with(from) {
        return None;
    }
    let (into, index) = match (how, on.split_last()) {
        (Drop::Into, _) => (on.to_vec(), holds),
        (Drop::Before, Some((i, parent))) => (parent.to_vec(), *i),
        (Drop::After, Some((i, parent))) => (parent.to_vec(), i + 1),
        // Before or after the root: into it.
        (_, None) => (Vec::new(), holds),
    };
    // Taken out first, it no longer counts among its old siblings before the place.
    let index = match from.split_last() {
        Some((i, parent)) if parent == into.as_slice() && *i < index => index - 1,
        _ => index,
    };
    Some((into, index))
}

/// The tree's rows, indented by depth. Delete on a focused row removes it; a row dragged onto
/// another goes before it, into it (its middle, when it holds others) or after it.
fn tree(ui: &mut egui::Ui, element: &Element, at: &mut Vec<usize>, selected: &mut Vec<usize>, change: &mut Option<Change>) {
    let depth = at.len() as f32;
    ui.horizontal(|ui| {
        ui.add_space(depth * 14.0);
        let row = ui.add(
            egui::Button::selectable(*at == *selected, (row_label(element), egui::Atom::grow()))
                .truncate()
                .sense(if at.is_empty() { egui::Sense::click() } else { egui::Sense::click_and_drag() })
                .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT)),
        );
        if row.clicked() {
            selected.clone_from(at);
            row.request_focus();
        }
        if row.has_focus() && !at.is_empty() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            selected.clone_from(at);
            *change = Some(Change::Remove);
        }
        if !at.is_empty() {
            row.dnd_set_drag_payload(Dragged(at.clone()));
        }
        if let (Some(dragged), Some(pointer)) = (row.dnd_hover_payload::<Dragged>(), ui.input(|i| i.pointer.interact_pos())) {
            let third = (pointer.y - row.rect.top()) / row.rect.height().max(1.0);
            let how = match third {
                t if element.kind.holds_children() && (0.3..0.7).contains(&t) => Drop::Into,
                t if t < 0.5 => Drop::Before,
                _ => Drop::After,
            };
            if let Some((into, index)) = drop_target(&dragged.0, at, how, element.children.len()) {
                let t = theme::tokens(ui);
                let stroke = egui::Stroke::new(2.0, t.focus);
                match how {
                    Drop::Into => {
                        ui.painter().rect_stroke(row.rect, theme::RADIUS, stroke, egui::StrokeKind::Inside);
                    }
                    Drop::Before => {
                        ui.painter().hline(row.rect.x_range(), row.rect.top(), stroke);
                    }
                    Drop::After => {
                        ui.painter().hline(row.rect.x_range(), row.rect.bottom(), stroke);
                    }
                }
                if ui.input(|i| i.pointer.any_released()) {
                    egui::DragAndDrop::clear_payload(ui.ctx());
                    *change = Some(Change::Place(dragged.0.clone(), into, index));
                }
            }
        }
    });
    for (i, child) in element.children.iter().enumerate() {
        at.push(i);
        tree(ui, child, at, selected, change);
        at.pop();
    }
}

/// The picked element's fields and its own style. Returns the fields to write once an edit is
/// finished (a field left, a drag let go, a choice made).
/// The project's files an element may name: images for an Image, layouts for a Part.
struct ElementFiles<'a> {
    images: &'a [String],
    layouts: &'a [String],
}

fn element_fields(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    draft: &mut Element,
    is_root: bool,
    inside: &[(String, String)],
    events: &[String],
    files: &ElementFiles<'_>,
) -> Option<serde_json::Map<String, Value>> {
    let mut done = false;
    let finished = |r: &egui::Response| r.lost_focus() || r.drag_stopped() || (r.changed() && !r.dragged() && !r.has_focus());
    theme::headed(t, "Element").show(ui, |ui| {
        crate::value_editor::row(ui, t, "Kind", |ui, label, width| {
            let mut kind = draft.kind;
            craft_ui::ComboBox::from_id_salt("interface element kind")
                .width(width)
                .selected_text(tl(kind_label(kind)))
                .show_ui(ui, |ui| {
                    for k in Kind::ALL {
                        ui.selectable_value(&mut kind, k, tl(kind_label(k)));
                    }
                })
                .response
                .labelled_by(label);
            if kind != draft.kind {
                draft.kind = kind;
                // Only on-screen controls say when they show.
                if !kind.is_on_screen() {
                    draft.shown = Shown::Touch;
                }
                done = true;
            }
        });
        let name_hint = if draft.kind.is_on_screen() { "How scripts and screen: bindings find it" } else { "How scripts find it" };
        done |= text_row(ui, t, "Name", &mut draft.name, name_hint);
        if matches!(draft.kind, Kind::Text | Kind::Button | Kind::Toggle | Kind::TextField | Kind::ScreenButton) {
            done |= text_row(ui, t, "Text", &mut draft.text, "What it shows");
        }
        if draft.kind.is_on_screen() {
            crate::value_editor::row(ui, t, "Shown", |ui, label, width| {
                let mut shown = draft.shown;
                craft_ui::ComboBox::from_id_salt("interface element shown")
                    .width(width)
                    .selected_text(tl(shown_label(shown)))
                    .show_ui(ui, |ui| {
                        for s in [Shown::Touch, Shown::Always] {
                            ui.selectable_value(&mut shown, s, tl(shown_label(s)));
                        }
                    })
                    .response
                    .labelled_by(label);
                if shown != draft.shown {
                    draft.shown = shown;
                    done = true;
                }
            });
        }
        if draft.kind == Kind::Image {
            done |= file_row(ui, t, "Image", &mut draft.image, files.images, Some("None"), "No images in the project.");
        }
        if draft.kind == Kind::Part {
            // A part always names its layout, so there is no empty choice.
            done |= file_row(ui, t, "Layout", &mut draft.layout, files.layouts, None, "No other interfaces in the project.");
            // The texts inside the part, changed here only: empty keeps the part's own.
            if !inside.is_empty() {
                ui.label(egui::RichText::new(tl("Texts inside the part, here only")).small().color(t.text_muted));
            }
            for (name, own) in inside {
                let mut text = draft.texts.get(name).cloned().unwrap_or_default();
                let row_name = tf("{name} Text", &[("name", name)]);
                crate::value_editor::row(ui, t, &row_name, |ui, label, width| {
                    let r = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut text).hint_text(own.as_str())).labelled_by(label);
                    if r.lost_focus() {
                        done = true;
                    }
                });
                if text.is_empty() {
                    draft.texts.remove(name);
                } else {
                    draft.texts.insert(name.clone(), text);
                }
            }
        }
        if matches!(draft.kind, Kind::Toggle | Kind::Slider | Kind::Progress) {
            for (name, value) in [("Value", &mut draft.value), ("Min", &mut draft.min), ("Max", &mut draft.max)] {
                if draft.kind != Kind::Slider && name != "Value" {
                    continue;
                }
                crate::value_editor::row(ui, t, name, |ui, label, _| {
                    let r = ui.add(egui::DragValue::new(value).speed(0.01)).wrap_drag().labelled_by(label);
                    done |= finished(&r);
                });
            }
        }
        if !draft.kind.holds_children() {
            done |= text_row(ui, t, "Bind", &mut draft.bind, "game:score, player:health, text:menu.start or text:coins#coins");
        }
        if draft.kind != Kind::TextField {
            // Typed, or one of the events the project's scripts declare.
            crate::value_editor::row(ui, t, "On Click", |ui, label, width| {
                ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pick = ui.add_enabled_ui(!events.is_empty(), |ui| {
                        egui::containers::menu::MenuButton::new("…")
                            .ui(ui, |ui| {
                                for event in events {
                                    if ui.button(event).clicked() {
                                        draft.on_click = event.clone();
                                        done = true;
                                        ui.close();
                                    }
                                }
                            })
                            .0
                    });
                    let pick = pick.inner;
                    pick.ctx.accesskit_node_builder(pick.id, |node| node.set_label(tl("Events for On Click")));
                    pick.on_hover_text(tl("An event the project's scripts declare")).on_disabled_hover_text(tl("No script of the project declares an event"));
                    let field = egui::TextEdit::singleline(&mut draft.on_click).hint_text(tl("A message or event for the scripts, such as openMenu"));
                    done |= ui.add_sized([ui.available_width(), ROW_HEIGHT], field).labelled_by(label).lost_focus();
                });
            });
        }
        let mut classes = draft.classes.join(" ");
        crate::value_editor::row(ui, t, "Classes", |ui, label, width| {
            let r =
                ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut classes).hint_text(tl("Names style rules pick it by"))).labelled_by(label);
            if r.changed() {
                draft.classes = classes.split_whitespace().map(str::to_owned).collect();
            }
            done |= r.lost_focus();
        });
        if is_root {
            crate::hint::info(ui, tl("Root element"), tl("The root element fills what its size says; give it a width and height of 100% to fill the screen."));
        }
    });
    if draft.kind.holds_children() || !is_root {
        ui.add_space(theme::SECTION_GAP);
        theme::headed(t, "Arrangement").show(ui, |ui| {
            done |= arrangement_fields(ui, t, draft, is_root);
        });
    }
    ui.add_space(theme::SECTION_GAP);
    theme::headed(t, "Style").show(ui, |ui| {
        let mut remove = None;
        for (property, value) in &mut draft.style {
            crate::value_editor::row(ui, t, property, |ui, label, _| {
                let (edited, removed) = crate::value_editor::removable_text(ui, value, label, &tf("Remove {property}", &[("property", property)]));
                done |= edited;
                if removed {
                    remove = Some(property.clone());
                }
            });
        }
        if let Some(property) = remove {
            draft.style.remove(&property);
            done = true;
        }
        let unset: Vec<(&str, &str)> = bayleaf_interface::PROPERTIES.iter().copied().filter(|(p, _)| !draft.style.contains_key(*p)).collect();
        if !unset.is_empty() {
            ui.menu_button(tl("Add Property"), |ui| {
                for (property, start) in unset {
                    if ui.button(property).clicked() {
                        draft.style.insert(property.to_owned(), start.to_owned());
                        done = true;
                        ui.close();
                    }
                }
            });
        }
        crate::hint::info(
            ui,
            tl("Style values"),
            tl("Lengths carry their unit: 12px, 50% or auto. Colours are #rrggbb or #rrggbbaa. Offsets may be below 0 (-8px 4px); an aspect ratio is width over height, like 1 or 16/9, or image for an image's own."),
        );
    });
    done.then(|| fields(draft))
}

/// A labelled text field; true once it is left (the edit is finished).
fn text_row(ui: &mut egui::Ui, t: &theme::Tokens, name: &str, value: &mut String, hint: &str) -> bool {
    crate::value_editor::row(ui, t, name, |ui, label, width| {
        ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(value).hint_text(tl(hint))).labelled_by(label).lost_focus()
    })
}

/// A row that names one of `files`, the project's files of a kind, searched in a popup; one of
/// them dragged from the Project panel chooses it too; `none` labels the empty choice, when the
/// field has one. Gives whether the choice changed.
fn file_row(ui: &mut egui::Ui, t: &theme::Tokens, name: &str, value: &mut String, files: &[String], none: Option<&str>, no_files: &str) -> bool {
    crate::value_editor::row(ui, t, name, |ui, label, width| {
        let choice = crate::asset_picker::Choice { current: value, files, none, no_files };
        let (response, picked) = crate::asset_picker::pick(ui, ("element file", name), &choice, |path| files.iter().any(|f| f == path), width);
        response.labelled_by(label);
        let changed = picked.is_some();
        if let Some(path) = picked {
            *value = path;
        }
        changed
    })
}

/// Runs a change through the `ui.element.*` commands, keeping the layout before it for Undo.
fn apply(editor: &mut Editor, view: &mut InterfaceView, layout: &Layout, path: &str, change: Change) {
    let at = view.selected.clone();
    let before = layout.clone();
    let result = match change {
        Change::Undo => {
            let Some(previous) = view.history.pop() else { return };
            editor.dispatch("ui.layout.set", &json!({ "path": path, "layout": previous }), None);
            view.written = bayleaf_core::files::OnDisk::read(editor.session.script_dir().join(path)).ok().map(|(_, written)| written);
            view.draft = None;
            return;
        }
        Change::Add(_) | Change::AddLanguageMenu => {
            let (kind, bind) = match change {
                Change::Add(kind) => (kind, ""),
                _ => (Kind::Column, bayleaf_interface::LANGUAGE_MENU),
            };
            // Into the picked element when it holds others, else after it.
            let holds = layout.element_at(&at).is_some_and(|e| e.kind.holds_children());
            let params = match at.split_last() {
                Some((index, parent)) if !holds => json!({ "path": path, "into": parent, "kind": kind, "index": index + 1, "bind": bind }),
                _ => json!({ "path": path, "into": at, "kind": kind, "bind": bind }),
            };
            editor.dispatch("ui.element.add", &params, None)
        }
        Change::Remove => {
            editor.dispatch("ui.element.remove", &json!({ "path": path, "at": at }), None).map(|_| json!({ "at": at[..at.len().saturating_sub(1)] }))
        }
        Change::Shift(by) => {
            let Some((index, parent)) = at.split_last() else { return };
            let to = index.saturating_add_signed(by);
            editor.dispatch("ui.element.move", &json!({ "path": path, "at": at, "into": parent, "index": to }), None)
        }
        Change::Out => {
            let Some((_, parent)) = at.split_last() else { return };
            let Some((parent_index, grand)) = parent.split_last() else { return };
            editor.dispatch("ui.element.move", &json!({ "path": path, "at": at, "into": grand, "index": parent_index + 1 }), None)
        }
        Change::In => {
            let Some((index, parent)) = at.split_last() else { return };
            let mut into = parent.to_vec();
            into.push(index.saturating_sub(1));
            let end = layout.element_at(&into).map_or(0, |e| e.children.len());
            editor.dispatch("ui.element.move", &json!({ "path": path, "at": at, "into": into, "index": end }), None)
        }
        Change::Place(from, into, index) => editor.dispatch("ui.element.move", &json!({ "path": path, "at": from, "into": into, "index": index }), None),
        Change::Set(at, set) => editor.dispatch("ui.element.set", &json!({ "path": path, "at": at, "element": set }), None).map(|_| json!({ "at": at })),
        Change::SaveAsPart => {
            let Some(element) = layout.element_at(&at) else { return };
            let folder = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let stem = if element.name.is_empty() { kind_label(element.kind).to_owned() } else { element.name.clone() };
            let base = editor.session.script_dir();
            let file = (1..1000)
                .map(|n| if n == 1 { format!("{stem}.bui") } else { format!("{stem} {n}.bui") })
                .map(|name| if folder.is_empty() { name } else { format!("{folder}/{name}") })
                .find(|candidate| !base.join(candidate).exists())
                .unwrap_or_else(|| format!("{stem}.bui"));
            editor.dispatch("ui.element.saveAsPart", &json!({ "path": path, "at": at, "to": file }), None).map(|_| json!({ "at": at }))
        }
        Change::OpenPart(part) => {
            let full = editor.session.script_dir().join(part);
            editor.open_interface(&full);
            *view = std::mem::take(&mut editor.interface_view);
            return;
        }
    };
    // A refused change leaves the layout as it was; the status bar says why.
    if let Some(done) = result {
        view.written = bayleaf_core::files::OnDisk::read(editor.session.script_dir().join(path)).ok().map(|(_, written)| written);
        view.history.push(before);
        if view.history.len() > HISTORY {
            view.history.remove(0);
        }
        if let Some(at) = done.get("at").and_then(|a| serde_json::from_value::<Vec<usize>>(a.clone()).ok()) {
            view.selected = at;
        }
        view.draft = None;
    }
}

//! The Inspector's editors for data shapes (`.bshape`: where the Create menu offers a data file of
//! it, and fields, each with a name, a type, a default and how it shows) and data files (`.bdata`:
//! the shape chosen, then a row per field of it), and enums (`.benum`: a list of names). The
//! Inspector writes what they return through `data.shape.set`, `data.set`, `data.field.set` and
//! `enum.set`.

use bayleaf_engine::scene::components::{PropertyShape, PropertyType, PropertyValue};
use bayleaf_engine::scene::data::{DataField, DataFile, DataShape, type_code};
use bayleaf_engine::scene::enums::{self as enums, EnumList};
use bayleaf_engine::scene::inspector::{InspectorItem, PropertyLayout};

use std::path::Path;

use crate::enum_choices::EnumChoices;
use crate::i18n::tl;
use crate::theme::{self, ROW_HEIGHT, Tokens};
use crate::value_editor::{self, PropertyRow};

/// Longest Create menu path typed: four parts of 64 characters and the slashes between them.
const MENU_LIMIT: usize = 4 * 64 + 3;

/// What a field holds, as the shape editor offers it.
const HOLDS: [(PropertyShape, &str); 4] = [
    (PropertyShape::Single, "One Value"),
    (PropertyShape::List, "List"),
    (PropertyShape::Map(PropertyType::Text), "Map by Text"),
    (PropertyShape::Map(PropertyType::WholeNumber), "Map by Whole Number"),
];

/// A change asked of a field's place in the shape.
enum Move {
    Up,
    Down,
    Remove,
}

/// The project's enums a field may take its choices from, and their names as read.
pub(crate) struct Enums<'a> {
    /// Every enum file in the project, relative to `base`.
    pub files: &'a [String],
    pub base: &'a Path,
    pub names: &'a mut EnumChoices,
}

/// Edits `shape` in place. Returns it when an edit has finished and the shape reads, to be written;
/// while it does not read (two fields of one name, say) it says why and nothing is written.
pub(crate) fn shape_editor(ui: &mut egui::Ui, shape: &mut DataShape, files: &[String], enums: &mut Enums) -> Option<DataShape> {
    let t = theme::tokens(ui);
    let mut ended = false;
    let mut moved: Option<(usize, Move)> = None;
    // Where the Project panel's Create menu offers a new data file of this shape.
    ended |= value_editor::row(ui, t, "Create menu", |ui, label, width| {
        let field = egui::TextEdit::singleline(&mut shape.menu).hint_text(tl("Enemies/Enemy Type")).char_limit(MENU_LIMIT);
        ui.add_sized([width, ROW_HEIGHT], field)
            .labelled_by(label)
            .on_hover_text(tl(
                "Where the Create menu of the Project panel offers a new data file of this shape: submenus, then the entry, separated by /. Empty for nowhere.",
            ))
            .lost_focus()
    });
    // What a data file of the shape is, under its entry in the Create menu.
    ended |= value_editor::row(ui, t, "Description", |ui, label, width| {
        let field =
            egui::TextEdit::singleline(&mut shape.description).hint_text(tl("A data file of the shape")).char_limit(bayleaf_engine::scene::data::MAX_HINT);
        ui.add_sized([width, ROW_HEIGHT], field)
            .labelled_by(label)
            .on_hover_text(tl("What a data file of this shape is: the line under its entry in the Create menu. Empty for the shape's file name."))
            .lost_focus()
    });
    ui.add_space(theme::GAP);
    ui.label(egui::RichText::new(tl("Fields")).small().color(t.text_muted));
    let count = shape.fields.len();
    for (i, field) in shape.fields.iter_mut().enumerate() {
        ui.push_id(("data field", i), |ui| {
            theme::section(t).inner_margin(egui::Margin::symmetric(6, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ended |= field_rows(ui, t, field, files, enums);
                ui.horizontal(|ui| {
                    let shown = field.name.clone();
                    if ui.add_enabled(i > 0, egui::Button::new(tl("Up"))).on_hover_text(crate::i18n::tf("Moves {field} up", &[("field", &shown)])).clicked() {
                        moved = Some((i, Move::Up));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new(tl("Down")))
                        .on_hover_text(crate::i18n::tf("Moves {field} down", &[("field", &shown)]))
                        .clicked()
                    {
                        moved = Some((i, Move::Down));
                    }
                    if ui.button(tl("Remove")).on_hover_text(crate::i18n::tf("Removes the field {field}", &[("field", &shown)])).clicked() {
                        moved = Some((i, Move::Remove));
                    }
                });
            });
        });
        ui.add_space(theme::GAP);
    }
    if ui.button(tl("Add Field")).on_hover_text(tl("Adds a number field at the end")).clicked() {
        let taken = |name: &str| shape.fields.iter().any(|f| f.name == name);
        let name = (1..=bayleaf_engine::scene::data::MAX_FIELDS + 1)
            .map(|n| if n == 1 { "field".to_owned() } else { format!("field{n}") })
            .find(|n| !taken(n))
            .unwrap_or_default();
        shape.fields.push(DataField::new(&name, PropertyType::Number, PropertyShape::Single));
        ended = true;
    }
    match moved {
        Some((i, Move::Up)) if i > 0 => shape.fields.swap(i - 1, i),
        Some((i, Move::Down)) if i + 1 < shape.fields.len() => shape.fields.swap(i, i + 1),
        Some((i, Move::Remove)) => {
            shape.fields.remove(i);
        }
        _ => {}
    }
    ended |= moved.is_some();
    match shape.validate() {
        Ok(()) => ended.then(|| shape.clone()),
        Err(problem) => {
            theme::section(t).fill(t.warning).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf("Not saved: {problem}", &[("problem", &problem)])).color(t.on_warning)).wrap());
            });
            None
        }
    }
}

/// Edits an enum's names, and whether they are flags, in place. Returns the list when an edit has
/// finished and it reads, to be written; while it does not (two names alike, say) it says why and
/// nothing is written.
pub(crate) fn enum_editor(ui: &mut egui::Ui, list: &mut EnumList) -> Option<EnumList> {
    let t = theme::tokens(ui);
    let mut ended = false;
    let mut moved: Option<(usize, Move)> = None;
    ended |= ui
        .checkbox(&mut list.flags, tl("Flags"))
        .on_hover_text(tl(
            "A value holds any of the names at once: a whole number adds up their numbers (1, 2, 4 and on), a text keeps their names with commas between",
        ))
        .changed();
    ui.label(egui::RichText::new(tl("Names")).small().color(t.text_muted));
    let (count, flags) = (list.values.len(), list.flags);
    for (i, name) in list.values.iter_mut().enumerate() {
        ui.push_id(("enum name", i), |ui| {
            ui.horizontal(|ui| {
                let place = (i + 1).to_string();
                let label = crate::i18n::tf("Name {place}", &[("place", &place)]);
                let buttons = 3.0 * (ROW_HEIGHT * 2.2 + ui.spacing().item_spacing.x);
                let width = (ui.available_width() - buttons).max(ROW_HEIGHT * 3.0);
                let kept = match (flags, enums::flag_bit(i)) {
                    (true, Some(bit)) => crate::i18n::tf("Name {place}: a whole number holding it adds {bit}", &[("place", &place), ("bit", &bit.to_string())]),
                    (true, None) => crate::i18n::tf("Name {place}: past the flags a whole number has room for", &[("place", &place)]),
                    (false, _) => crate::i18n::tf("Name {place}: a whole number choosing it keeps {index}", &[("place", &place), ("index", &i.to_string())]),
                };
                let response = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(name).char_limit(enums::MAX_NAME)).on_hover_text(kept);
                ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
                ended |= response.lost_focus();
                let shown = name.clone();
                if ui.add_enabled(i > 0, egui::Button::new(tl("Up"))).on_hover_text(crate::i18n::tf("Moves {name} up", &[("name", &shown)])).clicked() {
                    moved = Some((i, Move::Up));
                }
                if ui
                    .add_enabled(i + 1 < count, egui::Button::new(tl("Down")))
                    .on_hover_text(crate::i18n::tf("Moves {name} down", &[("name", &shown)]))
                    .clicked()
                {
                    moved = Some((i, Move::Down));
                }
                if ui.button(tl("Remove")).on_hover_text(crate::i18n::tf("Removes the name {name}", &[("name", &shown)])).clicked() {
                    moved = Some((i, Move::Remove));
                }
            });
        });
    }
    let most = if flags { enums::MAX_FLAGS } else { enums::MAX_VALUES };
    if ui
        .add_enabled(count < most, egui::Button::new(tl("Add Name")))
        .on_hover_text(tl("Adds a name at the end. Values keep a name, or for a whole number its place, so add new names at the end"))
        .on_disabled_hover_text(tl("The enum has as many names as it can hold"))
        .clicked()
    {
        let name = (count + 1..).map(|n| format!("Choice {n}")).find(|n| !list.values.contains(n)).unwrap_or_default();
        list.values.push(name);
        ended = true;
    }
    match moved {
        Some((i, Move::Up)) if i > 0 => list.values.swap(i - 1, i),
        Some((i, Move::Down)) if i + 1 < list.values.len() => list.values.swap(i, i + 1),
        Some((i, Move::Remove)) => {
            list.values.remove(i);
        }
        _ => {}
    }
    ended |= moved.is_some();
    match list.validate() {
        Ok(()) => ended.then(|| list.clone()),
        Err(problem) => {
            theme::section(t).fill(t.warning).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tf("Not saved: {problem}", &[("problem", &problem)])).color(t.on_warning)).wrap());
            });
            None
        }
    }
}

/// A field's rows: name, type, what it holds, the enum its choices come from (for one text or whole
/// number), default, label, hint, group and (for numbers) range. Returns whether an edit finished.
fn field_rows(ui: &mut egui::Ui, t: &Tokens, field: &mut DataField, files: &[String], enums: &mut Enums) -> bool {
    let mut ended = false;
    value_editor::row(ui, t, "Name", |ui, label, width| {
        let response =
            ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut field.name).char_limit(bayleaf_engine::scene::data::MAX_NAME)).labelled_by(label);
        ended |= response.lost_focus();
    });
    let (ty, shape) = field.kind().unwrap_or((PropertyType::Number, PropertyShape::Single));
    let mut chosen = (ty, shape);
    value_editor::row(ui, t, "Type", |ui, label, width| {
        let combo = craft_ui::ComboBox::from_id_salt("field type").width(width).selected_text(tl(ty.label())).show_ui(ui, |ui| {
            for option in PropertyType::ALL {
                if ui.selectable_label(option == ty, tl(option.label())).clicked() {
                    chosen.0 = option;
                }
            }
        });
        combo.response.labelled_by(label);
    });
    value_editor::row(ui, t, "Holds", |ui, label, width| {
        let shown = HOLDS.iter().find(|(s, _)| *s == shape).map_or("One Value", |(_, l)| l);
        let combo = craft_ui::ComboBox::from_id_salt("field holds").width(width).selected_text(tl(shown)).show_ui(ui, |ui| {
            for (option, text) in HOLDS {
                if ui.selectable_label(option == shape, tl(text)).clicked() {
                    chosen.1 = option;
                }
            }
        });
        combo.response.labelled_by(label);
    });
    if chosen != (ty, shape) {
        // A new type starts from its zero; a range only fits one number.
        field.code = type_code(chosen.0, chosen.1);
        field.default = chosen.0.zero_of(chosen.1);
        if !(matches!(chosen.0, PropertyType::Number | PropertyType::WholeNumber) && chosen.1 == PropertyShape::Single) {
            field.range = None;
            field.slider = false;
            field.overridable = false;
        }
        if !takes_choices(chosen.0, chosen.1) {
            field.choices_from = None;
        }
        return true;
    }
    if takes_choices(ty, shape) && choices_from_row(ui, t, &mut field.choices_from, enums.files, "field choices from") {
        // A text default that is none of the new enum's names becomes its first; of flags, it keeps
        // the names the enum has.
        if let (Some(path), PropertyValue::Text(text)) = (&field.choices_from, &mut field.default)
            && let Ok(list) = enums.names.list(enums.base, path)
        {
            if list.flags {
                *text = enums::flags_text(&list.values, &enums::flags_in_text(&list.values, text));
            } else if !list.values.contains(text)
                && let Some(first) = list.values.first()
            {
                *text = first.clone();
            }
        }
        return true;
    }
    // The default is one of the enum's names (or some of them, for flags), when the field takes its
    // choices from one.
    let list = field.choices_from.as_deref().map(|path| enums.names.list(enums.base, path).unwrap_or_default()).unwrap_or_default();
    let layout = PropertyLayout { name: "default".to_owned(), choices: list.values, flags: list.flags, ..PropertyLayout::default() };
    let row = PropertyRow {
        name: "default",
        ty,
        shape,
        changed: field.default != ty.zero_of(shape),
        objects: &[],
        files,
        layout: Some(&layout),
        text_limit: bayleaf_engine::scene::data::MAX_TEXT,
    };
    let (outcome, reset) = if shape == PropertyShape::Single {
        value_editor::named_property(ui, &row, &mut field.default, "field default")
    } else {
        value_editor::shaped_property(ui, &row, &mut field.default, "field default")
    };
    if reset {
        field.default = ty.zero_of(shape);
    }
    ended |= reset || (outcome.changed && outcome.ended);
    ended |= optional_text(ui, t, "Label", &mut field.label, bayleaf_engine::scene::data::MAX_NAME);
    let mut hint = Some(field.hint.clone()).filter(|h| !h.is_empty());
    if optional_text(ui, t, "Hint", &mut hint, bayleaf_engine::scene::data::MAX_HINT) {
        field.hint = hint.unwrap_or_default();
        ended = true;
    }
    ended |= optional_text(ui, t, "Group", &mut field.group, bayleaf_engine::scene::data::MAX_NAME);
    if matches!(ty, PropertyType::Number | PropertyType::WholeNumber) && shape == PropertyShape::Single {
        ended |= range_rows(ui, t, field);
    }
    ended
}

/// Whether a field or property of this kind may take its choices from an enum: one text or whole number.
pub(crate) fn takes_choices(ty: PropertyType, shape: PropertyShape) -> bool {
    matches!(ty, PropertyType::Text | PropertyType::WholeNumber) && shape == PropertyShape::Single
}

/// The "Choices from" row: none, or one of the project's enums (`enums`). Returns whether the
/// choice changed. An enum named that is not in the project still shows, so it can be changed.
pub(crate) fn choices_from_row(ui: &mut egui::Ui, t: &Tokens, choices_from: &mut Option<String>, enums: &[String], salt: &str) -> bool {
    let mut changed = false;
    value_editor::row(ui, t, "Choices from", |ui, label, width| {
        // The project's enums, searched in a popup; one dragged from the Project panel chooses it too.
        let current = choices_from.clone().unwrap_or_default();
        let choice = crate::asset_picker::Choice {
            current: &current,
            files: enums,
            none: Some("None"),
            no_files: "No enums in the project: make one with Create > Data > Enum.",
        };
        let is_enum = |p: &str| p.to_ascii_lowercase().ends_with(&format!(".{}", bayleaf_engine::scene::enums::EXTENSION));
        let (response, picked) = crate::asset_picker::pick(ui, salt, &choice, is_enum, width);
        response.labelled_by(label).on_hover_text(tl(
            "An enum whose names are the choices: a text keeps the name chosen, a whole number its place (0 first); of flags, a text keeps the names chosen and a whole number adds up their numbers. Make one with Create > Data > Enum.",
        ));
        if let Some(path) = picked {
            *choices_from = (!path.is_empty()).then_some(path);
            changed = true;
        }
    });
    changed
}

/// A text row for an optional text (empty for none); returns whether its edit finished.
fn optional_text(ui: &mut egui::Ui, t: &Tokens, title: &str, value: &mut Option<String>, max: usize) -> bool {
    let mut text = value.clone().unwrap_or_default();
    let finished = value_editor::row(ui, t, title, |ui, label, width| {
        ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut text).char_limit(max)).labelled_by(label).lost_focus()
    });
    let new = Some(text).filter(|t| !t.is_empty());
    if new != *value {
        *value = new;
    }
    finished
}

/// Whether a number field has a range, the range, whether it shows as a slider, and whether a
/// typed value may go past it (overridable).
fn range_rows(ui: &mut egui::Ui, t: &Tokens, field: &mut DataField) -> bool {
    let mut ended = false;
    value_editor::row(ui, t, "Range", |ui, label, _| {
        let mut on = field.range.is_some();
        if ui.checkbox(&mut on, "").labelled_by(label).changed() {
            field.range = on.then_some([0.0, 1.0]);
            field.slider &= on;
            field.overridable &= on;
            ended = true;
        }
        if let Some([low, high]) = field.range.as_mut() {
            let from = ui.add(egui::DragValue::new(low).speed(0.05).prefix(format!("{} ", tl("From"))));
            let to = ui.add(egui::DragValue::new(high).speed(0.05).prefix(format!("{} ", tl("To"))));
            ended |= from.drag_stopped() || from.lost_focus() || to.drag_stopped() || to.lost_focus();
        }
    });
    if field.range.is_some() {
        value_editor::row(ui, t, "Slider", |ui, label, _| {
            ended |= ui.checkbox(&mut field.slider, "").labelled_by(label).changed();
        });
        value_editor::row(ui, t, "Overridable", |ui, label, _| {
            ended |= ui
                .checkbox(&mut field.overridable, "")
                .labelled_by(label)
                .on_hover_text(tl("Dragging and the slider keep to the range, but a value typed in may go past it"))
                .changed();
        });
    }
    ended
}

/// A change to a data file the Inspector writes.
pub(crate) enum DataEdit {
    /// Another shape (its path; empty for none), keeping the values set.
    Shape(String),
    /// One field's value; `None` returns it to the shape's default.
    Field(String, Option<PropertyValue>),
}

/// A data file's shape and, when it reads, a row per field. `shapes` are the project's shapes, and
/// `files` the files file fields may name.
pub(crate) fn data_editor(
    ui: &mut egui::Ui,
    data: &DataFile,
    shape: Option<&Result<DataShape, String>>,
    shapes: &[String],
    files: &[String],
    enums: &mut Enums,
) -> Option<DataEdit> {
    let t = theme::tokens(ui);
    let mut edit = None;
    value_editor::row(ui, t, "Shape", |ui, label, width| {
        // The project's shapes, searched in a popup; one dragged from the Project panel chooses it too.
        let choice = crate::asset_picker::Choice {
            current: &data.shape,
            files: shapes,
            none: Some("None"),
            no_files: "No data shapes in the project: make one with Create > Data > Data Shape.",
        };
        let is_shape = |p: &str| p.to_ascii_lowercase().ends_with(&format!(".{}", bayleaf_engine::scene::data::SHAPE_EXTENSION));
        let (response, picked) = crate::asset_picker::pick(ui, "data shape", &choice, is_shape, width);
        response.labelled_by(label);
        if let Some(path) = picked {
            edit = Some(DataEdit::Shape(path));
        }
    });
    ui.add_space(theme::GAP);
    match shape {
        None => {
            ui.add(egui::Label::new(egui::RichText::new(tl("Choose the shape that says which fields this data file has.")).color(t.text_muted)).wrap());
        }
        Some(Err(problem)) => {
            ui.add(egui::Label::new(crate::i18n::tf("Its shape does not read: {problem}", &[("problem", problem)])).wrap());
        }
        Some(Ok(shape)) => {
            let mut layout = shape.layout();
            enums.names.fill(enums.base, &mut layout);
            for item in layout {
                if let Some(change) = layout_item(ui, data, shape, &item, files) {
                    edit = Some(change);
                }
            }
        }
    }
    edit
}

/// One item of a shape's layout: a field's row, or a group of them under its title.
fn layout_item(ui: &mut egui::Ui, data: &DataFile, shape: &DataShape, item: &InspectorItem, files: &[String]) -> Option<DataEdit> {
    match item {
        InspectorItem::Property(layout) => field_row(ui, data, shape, layout, files),
        InspectorItem::Group { title, items, .. } => {
            let mut edit = None;
            egui::CollapsingHeader::new(title).id_salt(("data group", title)).default_open(true).show(ui, |ui| {
                for item in items {
                    if let Some(change) = layout_item(ui, data, shape, item, files) {
                        edit = Some(change);
                    }
                }
            });
            edit
        }
        InspectorItem::Button { .. } | InspectorItem::Note { .. } => None,
    }
}

/// A field's row: its value in the file when it fits, else the shape's default (and a reset).
fn field_row(ui: &mut egui::Ui, data: &DataFile, shape: &DataShape, layout: &PropertyLayout, files: &[String]) -> Option<DataEdit> {
    let field = shape.field(&layout.name)?;
    let declared = field.declared()?;
    let set = data.values.get(&declared.name).filter(|v| field.misfit(v).is_none());
    let mut value = set.unwrap_or(&declared.default).clone();
    let row = PropertyRow {
        name: &declared.name,
        ty: declared.ty,
        shape: declared.shape,
        changed: set.is_some_and(|v| *v != declared.default),
        objects: &[],
        files,
        layout: Some(layout),
        text_limit: bayleaf_engine::scene::data::MAX_TEXT,
    };
    let salt = ("data value", declared.name.as_str());
    let (outcome, reset) = if declared.shape == PropertyShape::Single {
        value_editor::named_property(ui, &row, &mut value, salt)
    } else {
        value_editor::shaped_property(ui, &row, &mut value, salt)
    };
    if reset {
        return Some(DataEdit::Field(declared.name, None));
    }
    outcome.changed.then(|| DataEdit::Field(declared.name.clone(), Some(value)))
}

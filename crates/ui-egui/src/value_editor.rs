//! Editor for a component's JSON value. Every control takes the width it is given, so editing a
//! value never changes the width of the panel around it.

use crate::i18n::tl;
use bayleaf_engine::plugin_api::manifest::{FieldDesc, FieldType};
use bayleaf_engine::scene::components::{MAX_PROPERTY_ITEMS, MAX_PROPERTY_TEXT, PropertyType, PropertyValue};
use serde_json::{Number, Value};

use crate::drag_wrap::WrapDrag;
use crate::theme::{self, GAP, LABEL_WIDTH, ROW_HEIGHT, Tokens};

/// What happened to a value this frame.
#[derive(Default, Clone, Copy)]
pub(crate) struct Outcome {
    /// The value changed and should be written back.
    pub changed: bool,
    /// A drag or text edit finished, so the next change starts a new undo step.
    pub ended: bool,
}

impl Outcome {
    fn merge(&mut self, other: Outcome) {
        self.changed |= other.changed;
        self.ended |= other.ended;
    }

    fn from_response(response: &egui::Response) -> Self {
        Self { changed: response.changed(), ended: response.drag_stopped() || response.lost_focus() }
    }
}

const AXES: [&str; 4] = ["X", "Y", "Z", "W"];
const AXIS_LABEL_WIDTH: f32 = 14.0;

/// What the rows of [`edit_fields`] carry besides their values.
#[derive(Default)]
pub(crate) struct RowExtras<'a, 'b> {
    /// While a keyframe animation records: each field it can key gets a button that adds its
    /// track, and the field whose button was pressed is put here.
    pub keyed: Option<&'a mut Option<String>>,
    /// A Transform's: the `scale` field gets a toggle that keeps its proportions.
    pub link_scale: Option<&'a mut bool>,
    /// In a variant: the fields that differ from the base, marked in their own rows.
    pub marks: Option<&'a mut FieldMarks<'b>>,
    /// A plugin's component: its fields as its manifest describes them, so a list of records gets
    /// Add Record and Remove, a long list of numbers shows how many it holds, and a file is picked
    /// from the project's files of its kinds.
    pub described: &'b [FieldDesc],
    /// The project's files, for a plugin component's file fields.
    pub files: &'b [String],
    /// A plugin's file field of graphs (materials, visual scripts, animation states, behaviour
    /// trees): Edit opens the chosen one in the graph editor, and its path is put here.
    pub opened: Option<&'a mut Option<String>>,
}

/// The kinds of file the graph editor opens (`graph.open`).
const GRAPH_KINDS: [&str; 4] = ["bmaterial", "bscript", "banim", "bbehaviour"];

/// The fields of a component that differ from a variant's base. Each one's row is marked (a bar
/// and a bold label, and "changed from the base" in its name), with Revert and Apply to Base
/// under it.
pub(crate) struct FieldMarks<'b> {
    /// The changed fields, by key.
    pub fields: &'b [String],
    /// The card's title: the buttons are named with it, as two cards may both have a changed Color.
    pub component: &'b str,
    /// The marked fields that had a row of their own.
    pub shown: Vec<String>,
    /// A field's button pressed: the field, and whether it was Apply to Base (else Revert).
    pub asked: Option<(String, bool)>,
}

impl<'b> FieldMarks<'b> {
    pub(crate) fn new(fields: &'b [String], component: &'b str) -> Self {
        Self { fields, component, shown: Vec::new(), asked: None }
    }

    fn marked(&self, key: &str) -> bool {
        self.fields.iter().any(|f| f == key)
    }
}

/// Revert and Apply to Base for one changed field of a variant's component, each named with the
/// field and the card. Returns the field's button pressed: whether it was Apply to Base.
pub(crate) fn variant_field_buttons(ui: &mut egui::Ui, field: &str, component: &str) -> Option<bool> {
    let mut asked = None;
    let label = tl(&title_case(field)).to_owned();
    ui.horizontal_wrapped(|ui| {
        let revert = crate::i18n::tf("Revert {field}", &[("field", &label)]);
        let response = ui.button(&revert).on_hover_text(tl("Give it the base's value again"));
        let name = crate::i18n::tf("{action} of {component}", &[("action", &revert), ("component", component)]);
        response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
        if response.clicked() {
            asked = Some(false);
        }
        let apply = crate::i18n::tf("Apply {field} to Base", &[("field", &label)]);
        let response = ui.button(&apply).on_hover_text(tl("Write this value to the base's file, so its other variants and copies get it"));
        let name = crate::i18n::tf("{action} of {component}", &[("action", &apply), ("component", component)]);
        response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
        if response.clicked() {
            asked = Some(true);
        }
    });
    asked
}

/// Edits the fields of a component: one row per field, label column on the left.
/// Text fields with a fixed set of allowed values (`options`) get a choice list. `extras` adds
/// key buttons, Scale's proportions toggle and a variant's marks (see [`RowExtras`]).
pub(crate) fn edit_fields<'n>(
    ui: &mut egui::Ui,
    value: &mut Value,
    salt: &str,
    options: &dyn Fn(&str) -> &'static [&'static str],
    named: &dyn Fn(&str) -> Option<&'n [String]>,
    extras: RowExtras<'_, '_>,
) -> Outcome {
    let RowExtras { mut keyed, mut link_scale, mut marks, described, files, mut opened } = extras;
    let t = theme::tokens(ui);
    let mut outcome = Outcome::default();
    ui.push_id(salt, |ui| match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                let title = title_case(key);
                let marked = marks.as_deref().is_some_and(|m| m.marked(key));
                let mark = marked.then(|| crate::i18n::tf("{field}, changed from the base", &[("field", tl(&title))]));
                outcome.merge(marked_row(ui, t, &title, mark.as_deref(), |ui, label, width| {
                    let mut width = width;
                    let start = ui.cursor().min;
                    if let Some(keyed) = keyed.as_deref_mut().filter(|_| crate::timeline_view::keyable(field)) {
                        if key_button(ui, &title) {
                            *keyed = Some(key.clone());
                        }
                        width = (width - 20.0).max(16.0);
                    }
                    let choices = options(key);
                    if key == "scale"
                        && let Some(link) = link_scale.as_deref_mut()
                    {
                        let before = field.clone();
                        // In the label column's room after "Scale", before any key button, so the
                        // axes line up with the rows above; after the label when it has a line of
                        // its own.
                        let size = egui::vec2(LINK_WIDTH, ROW_HEIGHT - 4.0);
                        let place = if start.x - ui.max_rect().min.x >= LABEL_WIDTH {
                            Some(egui::Rect::from_min_size(egui::pos2(start.x - GAP / 2.0 - LINK_WIDTH, start.y + 2.0), size))
                        } else {
                            ui.ctx()
                                .read_response(label)
                                .map(|l| egui::Rect::from_min_size(egui::pos2(l.rect.right() + GAP / 2.0, l.rect.center().y - size.y / 2.0), size))
                        };
                        link_button(ui, link, place);
                        let outcome = edit(ui, field, key.as_str(), label, width);
                        if outcome.changed && *link {
                            keep_proportions(&before, field);
                        }
                        return outcome;
                    }
                    match described.iter().find(|d| d.name == *key) {
                        Some(desc) if desc.kind == FieldType::Numbers => return entries(ui, field, desc, label, width),
                        Some(desc) if desc.kind == FieldType::List => return edit_records(ui, field, desc, files, label, width),
                        Some(desc) if desc.kind == FieldType::File => return pick_file(ui, field, desc, (files, opened.as_deref_mut()), label, width),
                        _ => {}
                    }
                    match field {
                        Value::String(current) if !choices.is_empty() => choose(ui, current, choices, key, label, width),
                        Value::String(current) if let Some(names) = named(key) => choose_named(ui, current, names, key, label, width),
                        _ if is_color(key, field) => edit_color(ui, field, label, width),
                        Value::Object(map) if key == "properties" => edit_named_numbers(ui, map, width),
                        _ => edit(ui, field, key.as_str(), label, width),
                    }
                }));
                if let Some(marks) = marks.as_deref_mut().filter(|_| marked) {
                    marks.shown.push(key.clone());
                    // Under the value, where the row's own controls start.
                    let indent = if ui.available_width() < LABEL_WIDTH + GAP + MIN_BESIDE { 0.0 } else { LABEL_WIDTH + GAP };
                    let asked = ui.horizontal(|ui| {
                        ui.add_space(indent);
                        ui.vertical(|ui| variant_field_buttons(ui, key, marks.component)).inner
                    });
                    if let Some(apply) = asked.inner {
                        marks.asked = Some((key.clone(), apply));
                    }
                }
            }
        }
        other => {
            outcome.merge(row(ui, t, "Value", |ui, label, width| edit(ui, other, "value", label, width)));
        }
    });
    outcome
}

/// A plugin's long list of numbers (`numbers`): how many entries it holds, which tools and commands
/// change, not typed one by one.
pub(crate) fn entries(ui: &mut egui::Ui, value: &Value, desc: &FieldDesc, label: egui::Id, width: f32) -> Outcome {
    let count = value.as_array().map_or(0, Vec::len) as u64;
    let text = crate::i18n::tn(count, "1 entry", "{n} entries");
    let response = ui.add_sized([width, ROW_HEIGHT], egui::Label::new(text).truncate()).labelled_by(label);
    if !desc.hint.is_empty() {
        response.on_hover_text(&desc.hint);
    }
    Outcome::default()
}

/// A plugin's list of records (`list`): each record's fields as their descriptions say, with
/// Remove (while there are more than the fewest) and Add Record (until the most).
pub(crate) fn edit_records(ui: &mut egui::Ui, value: &mut Value, desc: &FieldDesc, files: &[String], _label: egui::Id, width: f32) -> Outcome {
    let mut outcome = Outcome::default();
    if !value.is_array() {
        *value = Value::Array(Vec::new());
    }
    let Value::Array(records) = value else { return outcome };
    let t = theme::tokens(ui);
    let fewest = desc.fewest.unwrap_or(0) as usize;
    let most = desc.most_entries();
    let mut remove = None;
    ui.vertical(|ui| {
        ui.set_width(width);
        let count = records.len();
        for (index, record) in records.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                let number = (index + 1).to_string();
                egui::Frame::new().stroke(egui::Stroke::new(1.0, t.divider)).corner_radius(theme::RADIUS).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(crate::i18n::tf("Record {number}", &[("number", &number)])).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let remove_one = ui
                                .add_enabled(count > fewest, egui::Button::new(tl("Remove")).small())
                                .on_hover_text(crate::i18n::tf("Remove record {number}", &[("number", &number)]));
                            if remove_one.clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                    let choices = |field: &str| desc.fields.iter().find(|f| f.name == field).filter(|f| !f.choices.is_empty()).map(|f| f.choices.as_slice());
                    outcome.merge(edit_fields(ui, record, "record", &|_| &[], &choices, RowExtras { described: &desc.fields, files, ..RowExtras::default() }));
                });
            });
        }
        if records.is_empty() {
            ui.weak(tl("No records"));
        }
        let add = ui.add_enabled(records.len() < most, egui::Button::new(tl("Add Record")).min_size(egui::vec2(width, ROW_HEIGHT)));
        if add.clicked() {
            records.push(desc.record_default());
            outcome = Outcome { changed: true, ended: true };
        }
    });
    if let Some(index) = remove {
        records.remove(index);
        outcome = Outcome { changed: true, ended: true };
    }
    outcome
}

/// A plugin's file field: one of the project's files of the field's kinds (any without them),
/// searched in a popup, or none. A field of graphs only has Edit at the end of its row while a
/// file is chosen, which puts the file in `opened`.
pub(crate) fn pick_file(
    ui: &mut egui::Ui,
    value: &mut Value,
    desc: &FieldDesc,
    (files, opened): (&[String], Option<&mut Option<String>>),
    label: egui::Id,
    width: f32,
) -> Outcome {
    let current = value.as_str().unwrap_or_default().to_owned();
    let mut picked = None;
    // Edit sits at the right edge and the list takes what is left, as the scene's own file rows.
    ui.allocate_ui_with_layout(egui::vec2(width, theme::ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if let Some(opened) = opened
            && graph_edit(ui, &desc.files, &desc.name, &current)
        {
            *opened = Some(current.clone());
        }
        let width = (ui.available_width() - 1.0).max(16.0);
        let (response, chosen) = file_combo(ui, ("plugin file", label), &current, files, |path| desc.takes_file(path), width);
        let response = response.labelled_by(label);
        if !desc.hint.is_empty() {
            response.on_hover_text(&desc.hint);
        }
        picked = chosen;
    });
    match picked.filter(|p| *p != current) {
        Some(path) => {
            *value = Value::String(path);
            Outcome { changed: true, ended: true }
        }
        None => Outcome::default(),
    }
}

/// Edit at the end of a plugin's file row whose kinds are all graphs, while a file is chosen;
/// whether it was pressed. Laid out right to left, before the row's list.
pub(crate) fn graph_edit(ui: &mut egui::Ui, kinds: &[String], name: &str, current: &str) -> bool {
    if kinds.is_empty() || !kinds.iter().all(|kind| GRAPH_KINDS.contains(&kind.as_str())) || current.is_empty() {
        return false;
    }
    let edit = ui.add(egui::Button::new(tl("Edit")).min_size(egui::vec2(0.0, theme::ROW_HEIGHT)));
    let field = title_case(name).to_lowercase();
    ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(crate::i18n::tf("Edit {field}", &[("field", &field)])));
    edit.on_hover_text(tl("Open it in the graph editor")).clicked()
}

/// Width of the toggle that keeps Scale's proportions.
const LINK_WIDTH: f32 = 18.0;

/// The toggle beside Transform's Scale that keeps its proportions, at `place` or next in the row: two chain links, joined while on.
/// Drawn, so it needs no glyph of the font; read as a toggle button with its state.
fn link_button(ui: &mut egui::Ui, on: &mut bool, place: Option<egui::Rect>) {
    let t = theme::tokens(ui);
    let (rect, response) = match place {
        Some(rect) => (rect, ui.interact(rect, ui.scope_id().with("keep proportions"), egui::Sense::click())),
        None => ui.allocate_exact_size(egui::vec2(LINK_WIDTH, ROW_HEIGHT - 4.0), egui::Sense::click()),
    };
    let label = crate::i18n::tl("Keep Proportions");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, label));
    if response.clicked() {
        *on = !*on;
    }
    let hovered = response.hovered() || response.has_focus();
    let color = if *on {
        t.on_accent
    } else if hovered {
        t.text
    } else {
        t.text_muted
    };
    // A square behind the icon: the accent while on, the control's own colour while hovered.
    let square = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), rect.width()));
    if *on || hovered {
        let fill = if *on { t.accent } else { t.control_hover };
        ui.painter().rect_filled(square, theme::RADIUS, fill);
    }
    // A chain of two links on the diagonal: hooked into each other while on, pulled apart while off.
    let c = square.center();
    let along = egui::vec2(1.0, -1.0).normalized();
    // Hooked: each reaches past the other's middle. Apart: shorter, with a gap between them.
    let (apart, reach) = if *on { (2.8, 2.0) } else { (4.6, 1.3) };
    let stroke = egui::Stroke::new(1.5, color);
    for side in [-1.0, 1.0] {
        let points = chain_link(c + along * apart * side, along, reach, 1.9);
        ui.painter().add(egui::Shape::closed_line(points, stroke));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    let hint = if *on {
        "Scale keeps its proportions: changing one axis changes the others by as much"
    } else {
        "Each axis of Scale is its own; turn on to keep the proportions"
    };
    response.on_hover_text(crate::i18n::tl(hint));
}

/// The outline of one chain link centred at `centre`, lying along `along` (unit length): two half
/// circles of `radius` whose centres are `reach` from the middle, joined by straight sides.
fn chain_link(centre: egui::Pos2, along: egui::Vec2, reach: f32, radius: f32) -> Vec<egui::Pos2> {
    let angle = along.y.atan2(along.x);
    let mut points = Vec::with_capacity(20);
    for (end, start) in [(1.0, -std::f32::consts::FRAC_PI_2), (-1.0, std::f32::consts::FRAC_PI_2)] {
        let middle = centre + along * reach * end;
        for step in 0..=9 {
            let a = angle + start + std::f32::consts::PI * step as f32 / 9.0;
            points.push(middle + egui::vec2(a.cos(), a.sin()) * radius);
        }
    }
    points
}

/// `after` (a list of numbers that was `before`, with one changed) with the others changed by the
/// same factor. From zero, the others take the changed one's value.
fn keep_proportions(before: &Value, after: &mut Value) {
    let (Some(old), Some(new)) = (before.as_array(), after.as_array_mut()) else { return };
    let numbers = |v: &[Value]| v.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>();
    let (Some(old), Some(now)) = (numbers(old), numbers(new)) else { return };
    let Some(changed) = (0..now.len().min(old.len())).find(|i| (now[*i] - old[*i]).abs() > f64::EPSILON) else { return };
    let factor = if old[changed].abs() > f64::EPSILON { now[changed] / old[changed] } else { f64::NAN };
    for (i, item) in new.iter_mut().enumerate().filter(|(i, _)| *i != changed) {
        let value = if factor.is_finite() { old[i] * factor } else { now[changed] };
        if let Some(n) = serde_json::Number::from_f64(value) {
            *item = Value::Number(n);
        }
    }
}

/// A small diamond button: add this field's track to the keyframe animation being recorded and
/// key its value at the playhead. Drawn, so it needs no glyph of the font.
fn key_button(ui: &mut egui::Ui, field: &str) -> bool {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, ROW_HEIGHT - 4.0), egui::Sense::click());
    let label = crate::i18n::tf("Add Track for {field}", &[("field", crate::i18n::tl(field))]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let c = rect.center();
    let color = if response.hovered() || response.has_focus() { t.accent } else { t.text_muted };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![egui::pos2(c.x, c.y - 5.0), egui::pos2(c.x + 5.0, c.y), egui::pos2(c.x, c.y + 5.0), egui::pos2(c.x - 5.0, c.y)],
        color,
        egui::Stroke::NONE,
    ));
    if response.has_focus() {
        ui.painter().rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    response.on_hover_text(label).clicked()
}

/// The least width a value gets beside its label; in a narrower panel it goes under the label.
const MIN_BESIDE: f32 = 150.0;

/// One labelled row. The closure gets the label's id and the width left for the value. In a
/// narrow panel the label takes a line of its own and the value the full width under it, so
/// nothing runs past the panel's edge.
pub(crate) fn row<R>(ui: &mut egui::Ui, t: &Tokens, label: &str, body: impl FnOnce(&mut egui::Ui, egui::Id, f32) -> R) -> R {
    marked_row(ui, t, label, None, body)
}

/// Width of the bar that marks a row.
const MARK_WIDTH: f32 = 3.0;

/// [`row`], marked when `mark` says how (a variant's field that differs from the base): a bar
/// before its label, the label bold in the text colour, and the value's control named by `mark`
/// (which starts with the label) in place of the label alone.
fn marked_row<R>(ui: &mut egui::Ui, t: &Tokens, label: &str, mark: Option<&str>, body: impl FnOnce(&mut egui::Ui, egui::Id, f32) -> R) -> R {
    labelled_row(ui, t, crate::i18n::tl(label), mark, body)
}

/// [`row`] with `label` shown as it is given, not translated: a plugin's own words.
pub(crate) fn given_row<R>(ui: &mut egui::Ui, t: &Tokens, label: &str, body: impl FnOnce(&mut egui::Ui, egui::Id, f32) -> R) -> R {
    labelled_row(ui, t, label, None, body)
}

/// [`marked_row`] with its label as it is to be shown.
fn labelled_row<R>(ui: &mut egui::Ui, t: &Tokens, label: &str, mark: Option<&str>, body: impl FnOnce(&mut egui::Ui, egui::Id, f32) -> R) -> R {
    let text = match mark {
        Some(_) => egui::RichText::new(label).strong().color(t.text),
        None => egui::RichText::new(label).color(t.text_muted),
    };
    // The bar takes its room from the label column, so the values still line up.
    let bar = |ui: &mut egui::Ui| {
        if mark.is_some() {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(MARK_WIDTH, ROW_HEIGHT), egui::Sense::hover());
            let rect = egui::Rect::from_center_size(rect.center(), egui::vec2(MARK_WIDTH, ROW_HEIGHT - 8.0));
            ui.painter().rect_filled(rect, theme::RADIUS, t.accent);
        }
    };
    // What names the value's control: the mark, laid over the label, or the label itself.
    let name = |ui: &egui::Ui, label: &egui::Response| match mark {
        Some(mark) => {
            let named = ui.interact(label.rect, label.id.with("mark"), egui::Sense::hover());
            named.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, mark));
            named.id
        }
        None => label.id,
    };
    if ui.available_width() < LABEL_WIDTH + GAP + MIN_BESIDE {
        return ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let label = ui.horizontal(|ui| {
                    bar(ui);
                    ui.add(egui::Label::new(text).truncate())
                });
                let named = name(ui, &label.inner);
                ui.horizontal(|ui| {
                    ui.set_min_height(ROW_HEIGHT);
                    let width = (ui.available_width() - 1.0).max(16.0);
                    body(ui, named, width)
                })
                .inner
            })
            .inner;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        bar(ui);
        let room = if mark.is_some() { LABEL_WIDTH - MARK_WIDTH - ui.spacing().item_spacing.x } else { LABEL_WIDTH };
        let label = ui.add_sized([room, ROW_HEIGHT], egui::Label::new(text).truncate());
        let named = name(ui, &label);
        let width = (ui.available_width() - 1.0).max(16.0);
        body(ui, named, width)
    })
    .inner
}

/// A text field with a × button after it that removes what it edits, in the row's room: the button
/// first, from the right, and the field in what is left, so the row is never wider than its room (a
/// wider row would widen a resizable panel a little more every frame). Returns whether the edit was
/// finished (the field left) and whether × was pressed.
pub(crate) fn removable_text(ui: &mut egui::Ui, value: &mut String, label: egui::Id, remove_hint: &str) -> (bool, bool) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let removed = ui.small_button("×").on_hover_text(remove_hint).clicked();
        let field = ui.add_sized([ui.available_width().max(16.0), ROW_HEIGHT], egui::TextEdit::singleline(value)).labelled_by(label);
        (field.lost_focus(), removed)
    })
    .inner
}

/// Lets a field take a file dragged from the Project panel. While a file that `accepts` takes is
/// over the field, the field is ringed; a file it does not take shows a no-drop pointer and is
/// left for whatever else may take it. Returns the dropped file's path (relative to the project).
pub(crate) fn file_drop(ui: &egui::Ui, response: &egui::Response, accepts: impl Fn(&str) -> bool) -> Option<String> {
    let asset = response.dnd_hover_payload::<crate::project::DraggedAsset>()?;
    // A field names one file: several dragged together are refused, with the reason.
    if crate::project::refuse_many(ui.ctx(), &asset) {
        return None;
    }
    if !accepts(&asset.relative) {
        crate::project::drop_feedback(ui.ctx(), egui::CursorIcon::NoDrop, None);
        return None;
    }
    let t = theme::tokens(ui);
    ui.painter().rect_stroke(response.rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    // The field takes the file's path: a link to it, not a copy.
    crate::project::drop_feedback(ui.ctx(), egui::CursorIcon::Alias, None);
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    egui::DragAndDrop::clear_payload(ui.ctx());
    Some(asset.relative.clone())
}

/// Edits `value` in place within `width`. `label` names the value for assistive technology.
pub(crate) fn edit(ui: &mut egui::Ui, value: &mut Value, salt: impl std::hash::Hash + std::fmt::Debug, label: egui::Id, width: f32) -> Outcome {
    let field = format!("{salt:?}");
    ui.push_id(salt, |ui| match value {
        Value::Bool(b) => {
            let response = ui.checkbox(b, "").labelled_by(label);
            Outcome { changed: response.changed(), ended: response.changed() }
        }
        Value::Number(n) => edit_number(ui, n, label, width),
        Value::String(s) => {
            let response = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(s).align(egui::Align2::LEFT_CENTER)).labelled_by(label);
            // Text fields also take a file dragged from the Project panel: its path.
            if let Some(path) = file_drop(ui, &response, |_| true) {
                *s = path;
                return Outcome { changed: true, ended: true };
            }
            Outcome::from_response(&response)
        }
        Value::Array(items) if (1..=AXES.len()).contains(&items.len()) && items.iter().all(Value::is_number) => edit_vector(ui, items, width),
        Value::Array(items) => edit_list(ui, items, label, width, &field),
        Value::Object(fields) => {
            let t = theme::tokens(ui);
            let mut outcome = Outcome::default();
            ui.vertical(|ui| {
                ui.set_width(width);
                for (key, field) in fields.iter_mut() {
                    outcome.merge(row(ui, t, &title_case(key), |ui, label, width| edit(ui, field, key.as_str(), label, width)));
                }
            });
            outcome
        }
        Value::Null => {
            ui.weak("none");
            Outcome::default()
        }
    })
    .inner
}

fn edit_number(ui: &mut egui::Ui, n: &mut Number, label: egui::Id, width: f32) -> Outcome {
    let was_integer = n.is_i64() || n.is_u64();
    let mut x = n.as_f64().unwrap_or(0.0);
    let drag = if was_integer { egui::DragValue::new(&mut x).speed(1.0) } else { egui::DragValue::new(&mut x).speed(0.02).max_decimals(3) };
    // Number fields use the field shade, like text fields, not the button shade.
    let t = theme::tokens(ui);
    let response = ui
        .scope(|ui| {
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.weak_bg_fill = t.field;
            w.hovered.weak_bg_fill = t.field_hover;
            w.active.weak_bg_fill = t.field;
            // Exactly `width` wide: egui's least control width and the button padding would
            // otherwise widen a narrow field past its row.
            ui.spacing_mut().interact_size.x = 0.0;
            ui.spacing_mut().button_padding.x = 3.0;
            ui.add_sized([width, ROW_HEIGHT], drag).wrap_drag()
        })
        .inner
        .labelled_by(label);
    let outcome = Outcome::from_response(&response);
    if outcome.changed {
        let replacement = if was_integer && x.fract() == 0.0 && x.abs() < 9.0e15 { Some(Number::from(x as i64)) } else { Number::from_f64(x) };
        if let Some(replacement) = replacement {
            *n = replacement;
        }
    }
    outcome
}

/// Short number lists (positions, rotations, scales) on one row with coloured axis letters.
pub(crate) fn edit_vector(ui: &mut egui::Ui, items: &mut [Value], width: f32) -> Outcome {
    let t = theme::tokens(ui);
    let colors = [t.axis_x, t.axis_y, t.axis_z, t.text_muted];
    let count = items.len() as f32;
    // Row: [label s field] s [label s field] ... — exactly `width` wide, never wider.
    ui.spacing_mut().item_spacing.x = GAP / 2.0;
    let spacing = GAP / 2.0;
    let field_width = ((width - count * AXIS_LABEL_WIDTH - (2.0 * count - 1.0) * spacing - 1.0) / count).max(16.0);
    let mut outcome = Outcome::default();
    for ((item, axis), color) in items.iter_mut().zip(AXES).zip(colors) {
        let axis_label = ui.add_sized([AXIS_LABEL_WIDTH, ROW_HEIGHT], egui::Label::new(egui::RichText::new(axis).color(color).strong()));
        if let Value::Number(n) = item {
            outcome.merge(ui.push_id(axis, |ui| edit_number(ui, n, axis_label.id, field_width)).inner);
        }
    }
    outcome
}

/// Lists: every item editable. Lists of text can grow and shrink.
/// A new point for a curve field (a list of points, empty so far), by the field's name.
fn first_point(field: &str) -> Option<Value> {
    if field.contains("sizeKeys") {
        Some(serde_json::json!({ "at": 0.5, "size": 1.0 }))
    } else if field.contains("colorKeys") {
        Some(serde_json::json!({ "at": 0.5, "color": [1.0, 1.0, 1.0, 1.0] }))
    } else if field == "events" {
        // A Model Animation's marked moment.
        Some(serde_json::json!({ "clip": "", "time": 0.0, "event": "footstep" }))
    } else if field == "points" {
        // A polygon collider's corner.
        Some(serde_json::json!([0.0, 0.0]))
    } else {
        None
    }
}

fn edit_list(ui: &mut egui::Ui, items: &mut Vec<Value>, label: egui::Id, width: f32, field: &str) -> Outcome {
    let mut outcome = Outcome::default();
    // Texts, and points of a curve, are added and removed one by one.
    let point_list =
        first_point(field).is_some_and(|first| items.iter().all(|item| item.is_object() == first.is_object() && item.is_array() == first.is_array()));
    let text_list = !point_list && items.iter().all(Value::is_string);
    let can_remove = text_list || point_list;
    let mut remove = None;
    ui.vertical(|ui| {
        ui.set_width(width);
        for (index, item) in items.iter_mut().enumerate() {
            // Remove sits at the right edge and the field takes what is left. The row keeps its own height.
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if can_remove
                        && ui
                            .add(egui::Button::new(tl("Remove")).min_size(egui::vec2(0.0, ROW_HEIGHT)))
                            .on_hover_text(crate::i18n::tf("Remove item {number}", &[("number", &(index + 1).to_string())]))
                            .clicked()
                    {
                        remove = Some(index);
                    }
                    let field_width = (ui.available_width() - 1.0).max(40.0);
                    outcome.merge(edit(ui, item, index, label, field_width));
                });
            });
        }
        if items.is_empty() {
            ui.weak("No items");
        }
        if (text_list || point_list) && ui.add_sized([width, ROW_HEIGHT], egui::Button::new(tl("Add Item"))).clicked() {
            // A point copies the last one (or starts halfway), so it can be moved from there.
            let new = if point_list { items.last().cloned().or_else(|| first_point(field)).unwrap_or(Value::Null) } else { Value::String(String::new()) };
            items.push(new);
            outcome = Outcome { changed: true, ended: true };
        }
    });
    if let Some(index) = remove {
        items.remove(index);
        outcome = Outcome { changed: true, ended: true };
    }
    outcome
}

pub(crate) fn choose(ui: &mut egui::Ui, current: &mut String, choices: &[&str], salt: &str, label: egui::Id, width: f32) -> Outcome {
    let mut changed = false;
    let response = craft_ui::ComboBox::from_id_salt(("choice", salt)).width(width).truncate().selected_text(choice_label(current)).show_ui(ui, |ui| {
        for choice in choices {
            if ui.selectable_label(current == choice, choice_label(choice)).clicked() && current != choice {
                *current = (*choice).to_owned();
                changed = true;
            }
        }
    });
    response.response.labelled_by(label);
    Outcome { changed, ended: changed }
}

/// A choice among names the project gives (its sound groups, say), shown as they are written;
/// one that is none of them shows as such, and empty as the first.
fn choose_named(ui: &mut egui::Ui, current: &mut String, names: &[String], salt: &str, label: egui::Id, width: f32) -> Outcome {
    let shown = match names.iter().find(|n| *n == current) {
        Some(name) => name.clone(),
        None if current.is_empty() => names.first().cloned().unwrap_or_default(),
        None => crate::i18n::tf("{value} (not a choice)", &[("value", current)]),
    };
    let mut changed = false;
    let response = craft_ui::ComboBox::from_id_salt(("named", salt)).width(width).truncate().selected_text(shown).show_ui(ui, |ui| {
        for name in names {
            if ui.selectable_label(current == name, name).clicked() && current != name {
                name.clone_into(current);
                changed = true;
            }
        }
    });
    response.response.labelled_by(label);
    Outcome { changed, ended: changed }
}

/// A choice as shown: a pair of axes in capitals (`xz` is XZ), other words title-cased.
fn choice_label(choice: &str) -> String {
    if (2..=3).contains(&choice.len()) && choice.chars().all(|c| matches!(c, 'x' | 'y' | 'z')) { choice.to_uppercase() } else { title_case(choice) }
}

/// A field named `color` or `…Color` with 3 or 4 numbers between 0 and 1 (linear RGB or RGBA).
fn is_color(key: &str, value: &Value) -> bool {
    (key == "color" || key.ends_with("Color"))
        && matches!(value, Value::Array(items) if (3..=4).contains(&items.len()) && items.iter().all(|v| v.as_f64().is_some_and(|x| (0.0..=1.0).contains(&x))))
}

pub(crate) fn edit_color(ui: &mut egui::Ui, value: &mut Value, label: egui::Id, width: f32) -> Outcome {
    let Value::Array(items) = value else { return Outcome::default() };
    let channels: Vec<f32> = items.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
    let has_alpha = channels.len() == 4;
    let get = |i: usize| channels.get(i).copied().unwrap_or(1.0);
    let mut rgba = egui::Rgba::from_rgba_unmultiplied(get(0), get(1), get(2), if has_alpha { get(3) } else { 1.0 });
    let saved = ui.spacing().interact_size;
    ui.spacing_mut().interact_size = egui::vec2(width, ROW_HEIGHT);
    let alpha = if has_alpha { egui::color_picker::Alpha::OnlyBlend } else { egui::color_picker::Alpha::Opaque };
    let response = egui::color_picker::color_edit_button_rgba(ui, &mut rgba, alpha).labelled_by(label);
    ui.spacing_mut().interact_size = saved;
    let response = response.on_hover_text(format!(
        "R {:.2}  G {:.2}  B {:.2}{}",
        rgba.r(),
        rgba.g(),
        rgba.b(),
        if has_alpha { format!("  A {:.2}", rgba.a()) } else { String::new() }
    ));
    // egui round-trips the colour through HSV every frame, so compare nothing: only a real edit counts.
    if !response.changed() {
        return Outcome { changed: false, ended: response.clicked_elsewhere() };
    }
    let alpha_value = rgba.a();
    let unmultiplied = if alpha_value > 0.0 { [rgba.r() / alpha_value, rgba.g() / alpha_value, rgba.b() / alpha_value] } else { [0.0; 3] };
    let mut out: Vec<Value> = unmultiplied.iter().map(|c| number(*c)).collect();
    if has_alpha {
        out.push(number(alpha_value));
    }
    *items = out;
    Outcome { changed: true, ended: false }
}

fn number(x: f32) -> Value {
    let rounded = (f64::from(x.clamp(0.0, 1.0)) * 1000.0).round() / 1000.0;
    Number::from_f64(rounded).map_or(Value::Null, Value::Number)
}

pub(crate) fn title_case(key: &str) -> String {
    // camelCase keys become words: "directionalLight" -> "Directional Light", "onGpu" -> "On GPU".
    let words = title_words(key);
    words.split(' ').map(|word| if word == "Gpu" { "GPU" } else { word }).collect::<Vec<_>>().join(" ")
}

fn title_words(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for (i, c) in key.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else if c.is_uppercase() {
            out.push(' ');
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}

/// A map of named numbers (script properties): edit, remove, and add by name.
fn edit_named_numbers(ui: &mut egui::Ui, map: &mut serde_json::Map<String, Value>, width: f32) -> Outcome {
    let t = theme::tokens(ui);
    let mut outcome = Outcome::default();
    let mut remove = None;
    ui.vertical(|ui| {
        ui.set_width(width);
        for (name, value) in map.iter_mut() {
            ui.horizontal(|ui| {
                let label = ui.add_sized([width * 0.4, ROW_HEIGHT], egui::Label::new(egui::RichText::new(name.as_str()).color(t.text_muted)).truncate());
                let field_width = (ui.available_width() - 70.0).max(40.0);
                if let Value::Number(n) = value {
                    outcome.merge(ui.push_id(name.as_str(), |ui| edit_number(ui, n, label.id, field_width)).inner);
                }
                if ui
                    .add_sized([62.0, ROW_HEIGHT], egui::Button::new(tl("Remove")))
                    .on_hover_text(crate::i18n::tf("Remove {name}", &[("name", &name.to_string())]))
                    .clicked()
                {
                    remove = Some(name.clone());
                }
            });
        }
        // The name being typed for a new property lives in egui's memory until it is added.
        let draft_id = ui.scope_id().with("new property");
        let mut draft = ui.data_mut(|d| d.get_temp::<String>(draft_id)).unwrap_or_default();
        ui.horizontal(|ui| {
            let field = ui.add_sized(
                [(ui.available_width() - 70.0).max(40.0), ROW_HEIGHT],
                egui::TextEdit::singleline(&mut draft).hint_text(tl("New property")).align(egui::Align2::LEFT_CENTER),
            );
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label("New property name"));
            let name = draft.trim().to_owned();
            let can_add = !name.is_empty() && !map.contains_key(&name);
            let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled_ui(can_add, |ui| ui.add_sized([62.0, ROW_HEIGHT], egui::Button::new(tl("Add")))).inner.clicked() || submitted) && can_add {
                map.insert(name, Value::from(0.0));
                draft.clear();
                outcome = Outcome { changed: true, ended: true };
            }
        });
        ui.data_mut(|d| d.insert_temp(draft_id, draft));
    });
    if let Some(name) = remove {
        map.remove(&name);
        outcome = Outcome { changed: true, ended: true };
    }
    outcome
}

/// A labelled row for a script property of type `ty`, with a reset button that is always there and
/// works only when the value is not its default. `objects` are the scene's object names, for an
/// object property (which also takes an object dragged from the hierarchy). Returns the edit outcome
/// and whether reset was clicked.
/// One script property's row: what it is, and how the script's layout shows it (if it says).
pub(crate) struct PropertyRow<'a> {
    pub(crate) name: &'a str,
    pub(crate) ty: PropertyType,
    /// One value, a list, or a map and its keys' type.
    pub(crate) shape: bayleaf_engine::scene::components::PropertyShape,
    /// The value differs from the script's default (a reset button shows).
    pub(crate) changed: bool,
    pub(crate) objects: &'a [(bayleaf_core::StableId, String)],
    /// The project's files a file property may name (prefabs, sounds, materials, data files), as
    /// paths from the project folder; each field lists those of its kind.
    pub(crate) files: &'a [String],
    pub(crate) layout: Option<&'a bayleaf_engine::scene::inspector::PropertyLayout>,
    /// The longest text a text field takes, in bytes: a script property's, or a data file's (longer).
    pub(crate) text_limit: usize,
}

pub(crate) fn named_property(
    ui: &mut egui::Ui,
    property: &PropertyRow<'_>,
    value: &mut PropertyValue,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> (Outcome, bool) {
    let t = theme::tokens(ui);
    let mut reset = false;
    let layout = property.layout;
    let title = layout.and_then(|l| l.label.clone()).unwrap_or_else(|| title_case(property.name));
    let read_only = layout.is_some_and(|l| l.read_only);
    let hint = layout.map_or("", |l| l.hint.as_str());
    let shown = ui.push_id(salt, |ui| {
        row(ui, t, &title, |ui, label, _| {
            if !hint.is_empty() {
                ui.ctx().accesskit_node_builder(label, |node| node.set_description(hint.to_owned()));
            }
            // The reset button sits at the right edge and the field takes what is left, so the
            // row never grows past the panel. It is always laid out, so the field keeps its place
            // (and a drag on it keeps going) when the value first leaves its default.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if reset_button(ui, property.changed && !read_only, &title).clicked() {
                    reset = true;
                }
                let field_width = (ui.available_width() - 1.0).max(40.0);
                // A read-only value shows, greyed, and takes no edits.
                ui.add_enabled_ui(!read_only, |ui| {
                    property_field(ui, property.ty, value, (property.objects, property.files, property.text_limit), label, field_width, layout)
                })
                .inner
            })
            .inner
        })
    });
    let outcome = shown.inner;
    if !hint.is_empty() {
        shown.response.on_hover_text(hint);
    }
    (outcome, reset)
}

/// A list or map script property: its title with a button that adds an item (or key) and the reset
/// button on one row, then a row per item (a list's by its place, a map's with its key in a field)
/// with the field of its type and a × that takes it out. Returns the edit outcome and whether reset
/// was clicked.
pub(crate) fn shaped_property(
    ui: &mut egui::Ui,
    property: &PropertyRow<'_>,
    value: &mut PropertyValue,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> (Outcome, bool) {
    let t = theme::tokens(ui);
    let mut reset = false;
    let mut outcome = Outcome::default();
    let layout = property.layout;
    let title = layout.and_then(|l| l.label.clone()).unwrap_or_else(|| title_case(property.name));
    let read_only = layout.is_some_and(|l| l.read_only);
    let ty = property.ty;
    // A map's keys are typed as text and kept only when they are keys of its keys' type.
    let key_type = match property.shape {
        bayleaf_engine::scene::components::PropertyShape::Map(key) => key,
        _ => PropertyType::Text,
    };
    ui.push_id(salt, |ui| {
        let count = match &*value {
            PropertyValue::List { list } => list.len(),
            PropertyValue::Map { map } => map.len(),
            _ => 0,
        };
        let is_map = matches!(value, PropertyValue::Map { .. });
        row(ui, t, &title, |ui, _, _| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if reset_button(ui, property.changed && !read_only, &title).clicked() {
                    reset = true;
                }
                let (word, hint) = if is_map { ("Add Key", "Add a key to {name}") } else { ("Add Item", "Add an item to {name}") };
                let add = ui.add_enabled(!read_only && count < MAX_PROPERTY_ITEMS, egui::Button::new(tl(word)).small());
                ui.ctx().accesskit_node_builder(add.id, |node| node.set_label(crate::i18n::tf(hint, &[("name", &title)])));
                if add.clicked() {
                    match value {
                        PropertyValue::List { list } => list.push(ty.zero()),
                        PropertyValue::Map { map } => {
                            let fresh = key_type.fresh_key(|k| map.contains_key(k));
                            if let Some(fresh) = fresh {
                                map.insert(fresh, ty.zero());
                            }
                        }
                        _ => {}
                    }
                    outcome = Outcome { changed: true, ended: true };
                }
            });
        });
        ui.add_enabled_ui(!read_only, |ui| {
            ui.indent("items", |ui| match value {
                PropertyValue::List { list } => {
                    let mut gone = None;
                    for (i, item) in list.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            row(ui, t, &i.to_string(), |ui, label, _| {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                                    let name = crate::i18n::tf("Remove item {index} of {name}", &[("index", &i.to_string()), ("name", &title)]);
                                    ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(name));
                                    if remove.clicked() {
                                        gone = Some(i);
                                    }
                                    let width = (ui.available_width() - 1.0).max(40.0);
                                    outcome.merge(property_field(ui, ty, item, (property.objects, property.files, property.text_limit), label, width, None));
                                });
                            });
                        });
                    }
                    if let Some(i) = gone {
                        list.remove(i);
                        outcome = Outcome { changed: true, ended: true };
                    }
                }
                PropertyValue::Map { map } => {
                    let (mut gone, mut renamed) = (None, None);
                    for (i, (key, item)) in map.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_min_height(ROW_HEIGHT);
                                // The key as typed stays until the field is left, then the entry moves to it.
                                let id = ui.make_persistent_id("key");
                                let mut typed = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| key.clone());
                                let field = ui.add_sized([LABEL_WIDTH, ROW_HEIGHT], egui::TextEdit::singleline(&mut typed).char_limit(MAX_PROPERTY_TEXT));
                                let name = crate::i18n::tf("Key {index} of {name}", &[("index", &i.to_string()), ("name", &title)]);
                                ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(name));
                                if field.lost_focus() {
                                    if typed != *key {
                                        renamed = Some((key.clone(), typed));
                                    }
                                    ui.data_mut(|d| d.remove::<String>(id));
                                } else if field.has_focus() {
                                    ui.data_mut(|d| d.insert_temp(id, typed));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                                    let name = crate::i18n::tf("Remove {key} from {name}", &[("key", key), ("name", &title)]);
                                    ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(name));
                                    if remove.clicked() {
                                        gone = Some(key.clone());
                                    }
                                    let width = (ui.available_width() - 1.0).max(40.0);
                                    outcome.merge(property_field(ui, ty, item, (property.objects, property.files, property.text_limit), field.id, width, None));
                                });
                            });
                        });
                    }
                    if let Some(key) = gone {
                        map.remove(&key);
                        outcome = Outcome { changed: true, ended: true };
                    }
                    // A key renamed to one the map has already, or to no key of its type, stays as it was.
                    if let Some((old, new)) = renamed.filter(|(_, new)| key_type.fits_key(new) && !map.contains_key(new))
                        && let Some(item) = map.remove(&old)
                    {
                        map.insert(new, item);
                        outcome = Outcome { changed: true, ended: true };
                    }
                }
                _ => {}
            });
        });
    });
    (outcome, reset)
}

/// A list of choices: a whole number by its place in `choices`, or a text from them.
fn choice_field(ui: &mut egui::Ui, value: &mut PropertyValue, choices: &[String], label: egui::Id, width: f32) -> Outcome {
    // A value that is none of the choices (one an enum no longer has, say) shows as such.
    let shown = match &*value {
        PropertyValue::Number(n) => {
            choices.get(*n as usize).cloned().unwrap_or_else(|| crate::i18n::tf("{value} (not a choice)", &[("value", &format!("{n}"))]))
        }
        PropertyValue::Text(text) if !choices.contains(text) => crate::i18n::tf("{value} (not a choice)", &[("value", text)]),
        PropertyValue::Text(text) => text.clone(),
        _ => String::new(),
    };
    let mut picked = None;
    let combo = craft_ui::ComboBox::from_id_salt("choices").selected_text(shown).width(width).truncate().show_ui(ui, |ui| {
        for (i, choice) in choices.iter().enumerate() {
            let current = match &*value {
                PropertyValue::Number(n) => *n as usize == i,
                PropertyValue::Text(text) => text == choice,
                _ => false,
            };
            if ui.selectable_label(current, choice).clicked() && !current {
                picked = Some(i);
            }
        }
    });
    combo.response.labelled_by(label);
    let Some(i) = picked else { return Outcome::default() };
    match value {
        PropertyValue::Number(n) => *n = i as f64,
        PropertyValue::Text(text) => *text = choices[i].clone(),
        _ => return Outcome::default(),
    }
    Outcome { changed: true, ended: true }
}

/// Choices that are flags, any of them at once: a whole number holding the sum of their bits, or a
/// text holding their names joined by commas. A checkbox each, in a list that stays open while they
/// are ticked.
fn flags_field(ui: &mut egui::Ui, value: &mut PropertyValue, choices: &[String], label: egui::Id, width: f32) -> Outcome {
    use bayleaf_engine::scene::enums::{flag_bit, flags_in_text, flags_text, unknown_flags};
    let bits = |n: f64| -> Vec<usize> { (0..choices.len()).filter(|&i| flag_bit(i).is_some_and(|bit| (n as i64) & bit != 0)).collect() };
    let (held, unknown) = match &*value {
        PropertyValue::Number(n) => {
            // Bits no name of the enum has (one it no longer has, say).
            let known: i64 = (0..choices.len()).filter_map(flag_bit).sum();
            let rest = (*n as i64) & !known;
            (bits(*n), if rest == 0 { String::new() } else { rest.to_string() })
        }
        PropertyValue::Text(text) => (flags_in_text(choices, text), unknown_flags(choices, text).join(", ")),
        _ => return Outcome::default(),
    };
    let mut shown = if held.is_empty() { tl("None").to_owned() } else { flags_text(choices, &held) };
    if !unknown.is_empty() {
        shown = crate::i18n::tf("{flags}; {value} (not a choice)", &[("flags", &shown), ("value", &unknown)]);
    }
    let mut toggled = None;
    let combo = craft_ui::ComboBox::from_id_salt("flags")
        .selected_text(shown)
        .width(width)
        .truncate()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            for (i, choice) in choices.iter().enumerate() {
                let mut on = held.contains(&i);
                if ui.checkbox(&mut on, choice).changed() {
                    toggled = Some((i, on));
                }
            }
        });
    combo.response.labelled_by(label);
    let Some((i, on)) = toggled else { return Outcome::default() };
    match value {
        PropertyValue::Number(n) => {
            let Some(bit) = flag_bit(i) else { return Outcome::default() };
            let whole = *n as i64;
            *n = (if on { whole | bit } else { whole & !bit }) as f64;
        }
        PropertyValue::Text(text) => {
            let mut places = flags_in_text(choices, text);
            places.retain(|&p| p != i);
            if on {
                places.push(i);
            }
            // Names the enum lacks stay, after the ones it has.
            let kept = unknown_flags(choices, text);
            let mut written = flags_text(choices, &places);
            for name in kept {
                if !written.is_empty() {
                    written.push_str(bayleaf_engine::scene::enums::FLAG_SEPARATOR);
                }
                written.push_str(name);
            }
            *text = written;
        }
        _ => return Outcome::default(),
    }
    Outcome { changed: true, ended: true }
}

/// The field for one script property value of type `ty`.
fn property_field(
    ui: &mut egui::Ui,
    ty: PropertyType,
    value: &mut PropertyValue,
    (objects, files, text_limit): (&[(bayleaf_core::StableId, String)], &[String], usize),
    label: egui::Id,
    width: f32,
    layout: Option<&bayleaf_engine::scene::inspector::PropertyLayout>,
) -> Outcome {
    let range = layout.and_then(|l| l.range);
    let overridable = layout.is_some_and(|l| l.overridable);
    let choices = layout.map_or(&[][..], |l| l.choices.as_slice());
    if !choices.is_empty() && matches!((ty, &*value), (PropertyType::WholeNumber, PropertyValue::Number(_)) | (PropertyType::Text, PropertyValue::Text(_))) {
        if layout.is_some_and(|l| l.flags) {
            return flags_field(ui, value, choices, label, width);
        }
        return choice_field(ui, value, choices, label, width);
    }
    match (ty, &mut *value) {
        (PropertyType::Number, PropertyValue::Number(n)) => {
            let response = match range {
                Some((low, high)) if layout.is_some_and(|l| l.slider) => {
                    ui.spacing_mut().slider_width = (width - 64.0).max(40.0);
                    ui.add(egui::Slider::new(n, low..=high).max_decimals(3).clamping(slider_clamping(overridable)))
                }
                Some(range) => ranged_field(ui, width, n, range, overridable, false),
                None => ui.add_sized([width, ROW_HEIGHT], egui::DragValue::new(n).speed(0.02).max_decimals(3)).wrap_drag(),
            }
            .labelled_by(label);
            Outcome::from_response(&response)
        }
        (PropertyType::WholeNumber, PropertyValue::Number(n)) => {
            let response = match range {
                Some((low, high)) if layout.is_some_and(|l| l.slider) => {
                    let mut whole = *n as i32;
                    ui.spacing_mut().slider_width = (width - 64.0).max(40.0);
                    let response = ui.add(egui::Slider::new(&mut whole, low.ceil() as i32..=high.floor() as i32).clamping(slider_clamping(overridable)));
                    *n = f64::from(whole);
                    response
                }
                Some(range) => ranged_field(ui, width, n, range, overridable, true),
                None => {
                    let mut whole = *n as i32;
                    let response = ui.add_sized([width, ROW_HEIGHT], crate::number::whole(&mut whole, |d| d.speed(0.1))).wrap_drag();
                    *n = f64::from(whole);
                    response
                }
            }
            .labelled_by(label);
            Outcome::from_response(&response)
        }
        (PropertyType::TrueFalse, PropertyValue::Flag(b)) => {
            let response = ui.checkbox(b, "").labelled_by(label);
            Outcome { changed: response.changed(), ended: response.changed() }
        }
        (PropertyType::Vector, PropertyValue::Triple(v)) => {
            let mut items: Vec<Value> = v.iter().map(|x| Value::from(f64::from(*x))).collect();
            let outcome = edit_vector(ui, &mut items, width);
            for (slot, item) in v.iter_mut().zip(&items) {
                *slot = item.as_f64().unwrap_or(0.0) as f32;
            }
            outcome
        }
        (PropertyType::Color, PropertyValue::Triple(v)) => {
            let response = ui.color_edit_button_rgb(v).labelled_by(label);
            Outcome { changed: response.changed(), ended: response.changed() }
        }
        (PropertyType::Text, PropertyValue::Text(text)) => {
            let response = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(text).char_limit(text_limit)).labelled_by(label);
            Outcome::from_response(&response)
        }
        (PropertyType::Object, PropertyValue::Text(chosen)) => {
            let shown = if chosen.is_empty() { tl("None").to_owned() } else { chosen.clone() };
            let mut picked = None;
            let combo = egui::ComboBox::from_id_salt("object").selected_text(shown).width(width).show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_empty(), tl("None")).clicked() {
                    picked = Some(String::new());
                }
                for (_, name) in objects {
                    if ui.selectable_label(chosen == name, name).clicked() {
                        picked = Some(name.clone());
                    }
                }
            });
            let response = combo.response.labelled_by(label);
            // An object dragged from the hierarchy and dropped on the field chooses it.
            if let Some(id) = crate::hierarchy::dragged_object(ui.ctx())
                && response.contains_pointer()
                && ui.input(|i| i.pointer.any_released())
                && let Some((_, name)) = objects.iter().find(|(o, _)| *o == id)
            {
                picked = Some(name.clone());
            }
            match picked {
                Some(name) if name != *chosen => {
                    *chosen = name;
                    Outcome { changed: true, ended: true }
                }
                _ => Outcome::default(),
            }
        }
        (file, PropertyValue::Text(chosen)) if file.is_file() => file_choice(ui, file, chosen, files, label, width),
        // A saved value of another shape than the script declares: start from the type's zero.
        _ => {
            if ui.add_sized([width, ROW_HEIGHT], egui::Button::new(tl("Not this type: reset"))).labelled_by(label).clicked() {
                *value = ty.zero();
                return Outcome { changed: true, ended: true };
            }
            Outcome::default()
        }
    }
}

/// How a ranged slider keeps to its range: always, or (overridable) only while dragged, so a value
/// typed into its number may go past it.
fn slider_clamping(overridable: bool) -> egui::SliderClamping {
    if overridable { egui::SliderClamping::Never } else { egui::SliderClamping::Always }
}

/// Where `value` sits in `low..=high`, from 0 to 1: a value past the range fills the bar or
/// empties it, and says so (see [`ranged_field`]).
pub(crate) fn range_share(value: f64, (low, high): (f64, f64)) -> f32 {
    let share = (value - low) / (high - low);
    if share.is_finite() { share.clamp(0.0, 1.0) as f32 } else { 0.0 }
}

/// A number field across `low..=high` (`whole` for a whole number) with a bar in its background
/// filled to where the value sits in the range. Dragging keeps to the range; a typed value does
/// too unless the range is `overridable`. A value past its range fills the bar (or leaves it
/// empty) and says it is past its range on hover and to screen readers.
pub(crate) fn ranged_field(ui: &mut egui::Ui, width: f32, n: &mut f64, (low, high): (f64, f64), overridable: bool, whole: bool) -> egui::Response {
    // The bar goes under the field: its place is kept before the field is drawn.
    let slot = ui.painter().add(egui::Shape::Noop);
    let response = ui
        .scope(|ui| {
            // The field's own fill gives way to the one painted with the bar.
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
                state.weak_bg_fill = egui::Color32::TRANSPARENT;
                state.bg_fill = egui::Color32::TRANSPARENT;
            }
            if whole {
                let mut value = *n as i32;
                let (lo, hi) = (low.ceil() as i32, high.floor() as i32);
                let field = crate::number::whole(&mut value, move |d| if overridable { d.speed(0.1) } else { d.speed(0.1).range(lo..=hi) });
                let response = ui.add_sized([width, ROW_HEIGHT], field).wrap_drag();
                *n = f64::from(value);
                response
            } else {
                let field = egui::DragValue::new(n).speed(0.02).max_decimals(3);
                let field = if overridable { field } else { field.range(low..=high) };
                ui.add_sized([width, ROW_HEIGHT], field).wrap_drag()
            }
        })
        .inner;
    // Dragging keeps to the range even where typing may go past it.
    if overridable && response.dragged() {
        // A whole number keeps to the whole numbers inside the range, where there are any.
        let (lo, hi) = if whole && low.ceil() <= high.floor() { (low.ceil(), high.floor()) } else { (low, high) };
        *n = n.clamp(lo, hi);
    }
    let visuals = ui.style().interact(&response);
    let rect = response.rect;
    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * range_share(*n, (low, high)), rect.height()));
    let radius = visuals.corner_radius;
    let bar_radius = egui::CornerRadius {
        nw: radius.nw,
        sw: radius.sw,
        ne: if bar.width() >= rect.width() { radius.ne } else { 0 },
        se: if bar.width() >= rect.width() { radius.se } else { 0 },
    };
    let fill = egui::Shape::rect_filled(rect, radius, visuals.weak_bg_fill);
    let filled = egui::Shape::rect_filled(bar, bar_radius, theme::range_bar(theme::tokens(ui)));
    ui.painter().set(slot, egui::Shape::Vec(vec![fill, filled]));
    let (low_text, high_text) = (format_number(low), format_number(high));
    let past = *n < low || *n > high;
    let about = if past {
        crate::i18n::tf("Past its range of {low} to {high}", &[("low", &low_text), ("high", &high_text)])
    } else {
        crate::i18n::tf("Range {low} to {high}", &[("low", &low_text), ("high", &high_text)])
    };
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_description(about.clone()));
    response.on_hover_text(about)
}

/// A number as the range's hover text writes it: whole numbers without a fraction.
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 { format!("{value:.0}") } else { format!("{value}") }
}

/// A square button with a circular-arrow icon that puts `name` back to its default; greyed out and
/// inert while it already is.
fn reset_button(ui: &mut egui::Ui, enabled: bool, name: &str) -> egui::Response {
    let button = ui
        .add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(ROW_HEIGHT, ROW_HEIGHT)))
        .on_hover_text(tl("Back to the script's default"))
        .on_disabled_hover_text(tl("This is the script's default"));
    ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(crate::i18n::tf("Reset {name}", &[("name", name)])));
    let t = theme::tokens(ui);
    let color = if enabled { t.text } else { t.text_muted.gamma_multiply(0.6) };
    // An arc of most of a circle, open at the top right, with an arrowhead at its end.
    let center = button.rect.center();
    let radius = ROW_HEIGHT * 0.22;
    let (start, sweep) = (-0.25 * std::f32::consts::PI, 1.6 * std::f32::consts::PI);
    let at = |a: f32| center + radius * egui::vec2(a.cos(), a.sin());
    let points: Vec<egui::Pos2> = (0..=24).map(|i| at(start + sweep * i as f32 / 24.0)).collect();
    let stroke = egui::Stroke::new(1.5, color);
    ui.painter().add(egui::Shape::line(points, stroke));
    let tip = at(start);
    let along = egui::vec2(start.sin(), -start.cos()) * -1.0;
    let out = egui::vec2(start.cos(), start.sin());
    let size = ROW_HEIGHT * 0.14;
    ui.painter().add(egui::Shape::convex_polygon(vec![tip + along * size, tip - out * size, tip + out * size], color, egui::Stroke::NONE));
    button
}

/// A file property's field: None or one of the project's files of its kind; a file of that kind
/// dragged from the Project panel and dropped on it chooses it too.
fn file_choice(ui: &mut egui::Ui, ty: PropertyType, chosen: &mut String, files: &[String], label: egui::Id, width: f32) -> Outcome {
    let fits = |path: &str| PropertyValue::Text(path.to_owned()).fits(ty);
    let (response, picked) = file_combo(ui, ("file", ty.code()), chosen, files, fits, width);
    response.labelled_by(label);
    match picked {
        Some(path) => {
            *chosen = path;
            Outcome { changed: true, ended: true }
        }
        None => Outcome::default(),
    }
}

/// A field that chooses None or one of the files of `files` that `fits` takes, searched in a popup
/// (`crate::asset_picker`); it also takes such a file dragged from the Project panel. Gives its
/// response and the file picked, when it is another.
pub(crate) fn file_combo(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    chosen: &str,
    files: &[String],
    fits: impl Fn(&str) -> bool,
    width: f32,
) -> (egui::Response, Option<String>) {
    let files: Vec<String> = files.iter().filter(|p| fits(p)).cloned().collect();
    let choice = crate::asset_picker::Choice { current: chosen, files: &files, none: Some("None"), no_files: "No files of this kind in the project." };
    crate::asset_picker::pick(ui, salt, &choice, fits, width)
}

#[cfg(test)]
mod tests {
    use super::{is_color, title_case};
    use serde_json::json;

    #[test]
    fn camel_case_keys_become_words() {
        assert_eq!(title_case("directionalLight"), "Directional Light");
        assert_eq!(title_case("onGpu"), "On GPU");
        assert_eq!(title_case("fov"), "Fov");
    }

    #[test]
    fn only_unit_range_color_fields_get_a_picker() {
        assert!(is_color("color", &json!([0.1, 0.2, 0.3, 1.0])));
        assert!(!is_color("color", &json!([0.1, 2.0, 0.3])));
        assert!(!is_color("position", &json!([0.1, 0.2, 0.3])));
    }
}

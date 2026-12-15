//! Choosing one of the project's files for a field (a material, an image, a scene, a sound…). The
//! field shows the file chosen and ends in a search button; a click on either, or Enter while the
//! field has focus, opens a popup under it: a search box at the top and, below it, a scrolling list
//! of every file of the kind anywhere in the project that holds all the words typed. Down moves from
//! the search box into the list and Up and Down through it, Enter in the search box takes the first
//! match, and Esc or a click outside closes it. A file of the kind dragged from the Project panel and
//! dropped on the field chooses it too. The field is one control, a combo box named by its row's
//! label, whose value is the file chosen.

use crate::i18n::{tf, tl, tn};
use crate::theme::{self, LIST_ROW, ROW_HEIGHT};

/// What a field chooses from.
pub(crate) struct Choice<'a> {
    /// The file chosen ("" for none).
    pub(crate) current: &'a str,
    /// The project's files the field takes, as paths relative to the project folder.
    pub(crate) files: &'a [String],
    /// English label of the empty choice ("None", "The engine's"), or `None` when the field has no
    /// empty choice.
    pub(crate) none: Option<&'a str>,
    /// English text for a project with no files of the kind.
    pub(crate) no_files: &'a str,
}

/// The popup's state while it is open.
#[derive(Clone, Default)]
struct Open {
    search: String,
    /// Focus goes to the search box on the frame the popup opens.
    focus_search: bool,
    /// Opened this frame: the click that opened it is not a click outside it.
    fresh: bool,
    /// The pass it was last drawn in. A field not drawn in the pass before (another tab, another
    /// object, another graph) lets its popup go, so it never comes back open by itself.
    pass: u64,
}

/// The popup's width at least; it is as wide as the field when that is wider.
const POPUP_WIDTH: f32 = 320.0;
/// The list's height, so the popup does not jump while the search narrows it.
const LIST_HEIGHT: f32 = 260.0;
/// The most files listed at once; the search finds the others.
const MOST_LISTED: usize = 400;

/// One entry of the list: the empty choice or a file.
enum Entry<'a> {
    None(&'a str),
    File(&'a str),
}

/// Whether `path` holds every word of `needle` (already lowercase), wherever in the path.
fn matches(path: &str, needle: &str) -> bool {
    let path = path.to_lowercase();
    needle.split_whitespace().all(|word| path.contains(word))
}

/// The file name of `path`, after its last folder.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The field, `width` wide, and the popup while it is open. Gives the field's response (label it
/// with the row's label) and the file picked when it is another than the one chosen ("" for the
/// empty choice). `accepts` says which dragged files the field takes.
pub(crate) fn pick(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    choice: &Choice<'_>,
    accepts: impl Fn(&str) -> bool,
    width: f32,
) -> (egui::Response, Option<String>) {
    pick_sized(ui, salt, choice, accepts, egui::vec2(width, ROW_HEIGHT))
}

/// [`pick`], `size` big: a graph node's field is lower than a panel's row.
pub(crate) fn pick_sized(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    choice: &Choice<'_>,
    accepts: impl Fn(&str) -> bool,
    size: egui::Vec2,
) -> (egui::Response, Option<String>) {
    let t = theme::tokens(ui);
    let id = ui.make_persistent_id(salt);
    let state_id = id.with("open");
    let now = ui.ctx().cumulative_pass_nr();
    let mut open: Option<Open> = ui.ctx().data(|d| d.get_temp::<Open>(state_id)).filter(|o| o.pass + 1 >= now);
    let shown = if choice.current.is_empty() { tl(choice.none.unwrap_or("Choose a file")).to_owned() } else { choice.current.to_owned() };

    let (_, rect) = ui.allocate_space(egui::vec2(size.x.max(size.y * 2.0), size.y));
    let response = ui.interact(rect, id, egui::Sense::click());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::new(egui::accesskit::Role::ComboBox);
        info.current_text_value = Some(shown.clone());
        info
    });
    // The search button's part, at the field's right end.
    let button = egui::Rect::from_min_max(egui::pos2(rect.right() - rect.height(), rect.top()), rect.max);
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, open.is_some());
        let painter = ui.painter();
        let fill = if response.hovered() { t.field_hover } else { t.field };
        painter.rect(rect, theme::RADIUS, fill, visuals.bg_stroke, egui::StrokeKind::Inside);
        if response.hovered() || open.is_some() {
            painter.rect_filled(button.shrink(1.0), theme::RADIUS, t.surface_hover);
        }
        painter.line_segment([button.left_top() + egui::vec2(0.0, 4.0), button.left_bottom() - egui::vec2(0.0, 4.0)], egui::Stroke::new(1.0, t.divider));
        magnifier(painter, button.center(), rect.height(), if open.is_some() { t.accent } else { t.text });
        let text_rect = egui::Rect::from_min_max(rect.min + egui::vec2(6.0, 0.0), egui::pos2(button.left() - 4.0, rect.bottom()));
        let color = if choice.current.is_empty() { t.text_muted } else { t.text };
        let galley = egui::WidgetText::from(egui::RichText::new(&shown).color(color)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            text_rect.width().max(0.0),
            egui::TextStyle::Button,
        );
        let at = egui::pos2(text_rect.left(), text_rect.center().y - galley.size().y / 2.0);
        ui.painter_at(text_rect).galley(at, galley, color);
        if response.has_focus() {
            painter.rect_stroke(rect.expand(1.0), theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
        }
    }
    let response = if choice.current.is_empty() { response } else { response.on_hover_text(choice.current) };

    let mut picked: Option<String> = None;
    if response.clicked() {
        open = match open {
            Some(_) => None,
            None => Some(Open { search: String::new(), focus_search: true, fresh: true, pass: now }),
        };
    }
    if let Some(state) = open.as_mut() {
        let closed = popup(ui, id, rect, choice, state);
        if let Some(path) = closed.picked {
            picked = Some(path);
        }
        if closed.escaped || closed.clicked_out || picked.is_some() {
            open = None;
            // Back to the field after Esc or a pick, so the keyboard carries on from where it was;
            // a click elsewhere leaves focus with what was clicked.
            if closed.escaped || picked.is_some() {
                response.request_focus();
            }
        }
    }
    let expanded = open.is_some();
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
    ui.ctx().data_mut(|d| match &mut open {
        Some(state) => {
            state.pass = now;
            d.insert_temp(state_id, state.clone());
        }
        None => d.remove::<Open>(state_id),
    });
    if let Some(dropped) = crate::value_editor::file_drop(ui, &response, accepts) {
        picked = Some(dropped);
    }
    (response, picked.filter(|path| path != choice.current))
}

/// A magnifying glass, centred on `center`.
fn magnifier(painter: &egui::Painter, center: egui::Pos2, height: f32, color: egui::Color32) {
    let radius = height * 0.2;
    let lens = center - egui::vec2(radius * 0.35, radius * 0.35);
    let stroke = egui::Stroke::new(1.5, color);
    painter.circle_stroke(lens, radius, stroke);
    let along = egui::vec2(1.0, 1.0).normalized();
    painter.line_segment([lens + along * radius, lens + along * radius * 2.1], egui::Stroke::new(2.0, color));
}

/// How the popup's pass ended.
struct Closed {
    /// Esc closed it.
    escaped: bool,
    /// A click outside it closed it.
    clicked_out: bool,
    /// The file picked ("" for the empty choice).
    picked: Option<String>,
}

/// The popup under `field`: the search box and the list.
fn popup(ui: &egui::Ui, id: egui::Id, field: egui::Rect, choice: &Choice<'_>, state: &mut Open) -> Closed {
    let ctx = ui.ctx().clone();
    let t = *theme::tokens(ui);
    // Where the field is on screen, also inside a zoomed or moved layer (a graph's nodes).
    let to_screen = ctx.layer_transform_to_global(ui.layer_id()).unwrap_or_default();
    let field = to_screen * field;
    let needle = state.search.trim().to_lowercase();
    // The key that opened the popup (Enter or Space on the field) is not also one for its list.
    let opened_now = std::mem::take(&mut state.fresh);
    let mut entries: Vec<Entry<'_>> = Vec::new();
    if let Some(none) = choice.none
        && (needle.is_empty() || matches(tl(none), &needle))
    {
        entries.push(Entry::None(none));
    }
    // Files whose own name holds the words come before those found by their folder.
    let mut found: Vec<&str> = choice.files.iter().map(String::as_str).filter(|p| needle.is_empty() || matches(p, &needle)).collect();
    let total_found = found.len();
    found.sort_by_key(|p| !(needle.is_empty() || matches(file_name(p), &needle)));
    entries.extend(found.into_iter().take(MOST_LISTED).map(Entry::File));

    let mut picked = None;
    let area = egui::Area::new(id.with("popup")).order(egui::Order::Foreground).fixed_pos(field.left_bottom() + egui::vec2(0.0, 2.0)).constrain(true).show(
        &ctx,
        |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(field.width().max(POPUP_WIDTH));
                let search = ui.add(egui::TextEdit::singleline(&mut state.search).hint_text(tl("Search the project")).desired_width(f32::INFINITY));
                ui.ctx().accesskit_node_builder(search.id, |node| node.set_label(tl("Search the project")));
                if std::mem::take(&mut state.focus_search) {
                    search.request_focus();
                }
                // A one-line field gives up focus on Enter in the same frame.
                if !opened_now
                    && (search.has_focus() || search.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && let Some(first) = entries.iter().find_map(|e| match e {
                        Entry::File(path) => Some(*path),
                        Entry::None(_) => None,
                    })
                {
                    picked = Some(first.to_owned());
                }
                ui.add_space(4.0);
                let mut rows: Vec<egui::Response> = Vec::with_capacity(entries.len());
                egui::ScrollArea::vertical().max_height(LIST_HEIGHT).min_scrolled_height(LIST_HEIGHT).auto_shrink([false, false]).show(ui, |ui| {
                    for entry in &entries {
                        let (label, path, current) = match entry {
                            Entry::None(none) => (row_text(&t, tl(none), true, choice.current.is_empty()), String::new(), choice.current.is_empty()),
                            Entry::File(path) => (row_text(&t, path, false, choice.current == *path), (*path).to_owned(), choice.current == *path),
                        };
                        let row = ui.add(egui::Button::selectable(current, label).min_size(egui::vec2(ui.available_width(), LIST_ROW)));
                        if row.clicked() {
                            picked = Some(path);
                        }
                        rows.push(row);
                    }
                    if entries.is_empty() {
                        let empty = if choice.files.is_empty() { tl(choice.no_files) } else { tl("No files match the search.") };
                        ui.add(egui::Label::new(egui::RichText::new(empty).color(t.text_muted)).wrap());
                    }
                });
                // Down from the search box goes into the list; Up and Down move through it.
                let down = !opened_now && ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                let up = !opened_now && ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                if down && search.has_focus() {
                    if let Some(first) = rows.first() {
                        first.request_focus();
                        first.scroll_to_me(None);
                    }
                } else if let Some(at) = rows.iter().position(egui::Response::has_focus) {
                    let next = if down {
                        Some(at + 1)
                    } else if up {
                        at.checked_sub(1)
                    } else {
                        Some(at)
                    };
                    match next {
                        Some(next) if next != at => {
                            if let Some(row) = rows.get(next) {
                                row.request_focus();
                                row.scroll_to_me(None);
                            }
                        }
                        Some(_) => {}
                        None => search.request_focus(),
                    }
                }
                // The list has moved the focus for Up and Down itself (and keeps it on the last row);
                // egui would otherwise move it one widget further, past a row or out of the popup.
                if (down || up) && (search.has_focus() || rows.iter().any(egui::Response::has_focus)) {
                    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                }
                let count = if needle.is_empty() {
                    tn(choice.files.len() as u64, "1 file in the project", "{n} files in the project")
                } else {
                    craft_i18n::fmt(&tn(choice.files.len() as u64, "{found} of 1 file", "{found} of {n} files"), &[("found", &total_found.to_string())])
                };
                let count = if total_found > MOST_LISTED { tf("{count}; search to see the others", &[("count", &count)]) } else { count };
                // Said as the search narrows the list, while the focus stays in the search box.
                let said = ui.add(egui::Label::new(egui::RichText::new(count).small().color(t.text_muted)).wrap());
                ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            });
        },
    );
    let escaped = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let clicked_out = area.response.clicked_elsewhere() && !opened_now;
    Closed { escaped, clicked_out, picked }
}

/// How a row shows a path: its folders muted and its file name in the text colour, so files of the
/// same name stand apart. The empty choice is muted. The chosen row, whose fill is the selection's
/// accent, is all in the colour for text on the accent, which keeps its contrast there.
fn row_text(t: &theme::Tokens, text: &str, none: bool, chosen: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let base = if chosen { t.on_accent } else { t.text };
    let font = egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: base, ..Default::default() };
    let muted = if chosen { t.on_accent } else { t.text_muted };
    if none {
        job.append(text, 0.0, egui::TextFormat { color: muted, ..font });
        return job;
    }
    let name = file_name(text);
    let folders = &text[..text.len() - name.len()];
    if !folders.is_empty() {
        job.append(folders, 0.0, egui::TextFormat { color: muted, ..font.clone() });
    }
    job.append(name, 0.0, font);
    job
}

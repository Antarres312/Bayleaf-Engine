//! A small "i" beside a heading or field that holds an explanation, instead of a sentence always
//! on screen: hovering shows it, and a click (or Enter or Space on it) opens it to read and copy.
//! Screen readers get its topic as its name ("About Snap") and the explanation as its description.

use crate::i18n::{tf, tl};
use crate::theme;

/// Side of the icon's round button.
const SIZE: f32 = 18.0;

/// Draws the "i" for `text` (already translated), about `topic` (already translated).
pub(crate) fn info(ui: &mut egui::Ui, topic: &str, text: &str) -> egui::Response {
    let t = theme::tokens(ui);
    // Its target reaches 24 points with the space around it.
    let (rect, response) = ui.allocate_exact_size(egui::vec2(SIZE + 6.0, SIZE + 6.0), egui::Sense::click());
    let name = tf("About {topic}", &[("topic", topic)]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let id = response.id;
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_label(name.clone());
        node.set_description(text.to_owned());
    });
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let color = if hot { t.text } else { t.text_muted };
        let circle = egui::Rect::from_center_size(rect.center(), egui::vec2(SIZE, SIZE));
        let painter = ui.painter();
        if response.has_focus() {
            painter.circle_stroke(circle.center(), SIZE / 2.0 + 2.0, egui::Stroke::new(2.0, t.focus));
        }
        painter.circle_stroke(circle.center(), SIZE / 2.0 - 0.5, egui::Stroke::new(1.2, color));
        painter.text(circle.center(), egui::Align2::CENTER_CENTER, "i", egui::FontId::proportional(SIZE * 0.7), color);
    }
    let response = response.on_hover_ui(|ui| {
        ui.set_max_width(320.0);
        ui.label(text);
    });
    egui::Popup::from_toggle_button_response(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_max_width(320.0);
        ui.add(egui::Label::new(text).selectable(true));
    });
    response
}

/// A heading (already translated) with an "i" after it holding `text`.
pub(crate) fn heading_with_info(ui: &mut egui::Ui, heading: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(heading).strong());
        info(ui, heading, text);
    });
}

/// Where the Editor Guide is, for a short line that sends the reader there.
pub(crate) fn see_guide() -> &'static str {
    tl("More in Help > Editor Guide (F1).")
}

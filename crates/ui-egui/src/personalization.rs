//! Personalization: how the editor looks to the person using it, whatever project is open, such as
//! the lines in nested lists and striped rows. It is kept with the editor's own settings (layout,
//! language), not in the project. Window > Personalization changes it; more switches of this kind
//! belong here.

use serde::{Deserialize, Serialize};

use crate::Editor;
use crate::i18n::tl;
use crate::theme;

/// The look's switches; each on until turned off.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Personalization {
    /// Lines from an object to its children in the Hierarchy.
    pub tree_lines: bool,
    /// Every other row of long lists shaded (zebra stripes).
    pub stripes: bool,
}

impl Default for Personalization {
    fn default() -> Self {
        Self { tree_lines: true, stripes: true }
    }
}

impl Personalization {
    /// As kept with the editor's settings.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Read back from [`Self::to_text`]; a switch it does not name keeps its default.
    pub fn from_text(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

fn id() -> egui::Id {
    egui::Id::unique("bayleaf personalization")
}

/// The personalization the editor draws with this frame.
pub(crate) fn current(ctx: &egui::Context) -> Personalization {
    ctx.data(|d| d.get_temp(id())).unwrap_or_default()
}

/// Makes `personalization` the one [`current`] gives.
pub(crate) fn apply(ctx: &egui::Context, personalization: Personalization) {
    ctx.data_mut(|d| d.insert_temp(id(), personalization));
}

/// The Personalization window, while it is open.
pub(crate) fn show(editor: &mut Editor, ctx: &egui::Context) {
    if !editor.personalization_open {
        return;
    }
    let mut open = true;
    let before = editor.personalization;
    egui::Window::new(tl("Personalization")).id(id().with("window")).open(&mut open).collapsible(false).resizable(false).default_width(360.0).show(ctx, |ui| {
        let t = theme::tokens(ui);
        let mine = &mut editor.personalization;
        let note = |ui: &mut egui::Ui, text: &str| {
            ui.indent(text, |ui| ui.add(egui::Label::new(egui::RichText::new(tl(text)).small().color(t.text_muted)).wrap()));
        };
        ui.add(egui::Label::new(egui::RichText::new(tl("How the editor looks to you, in every project.")).color(t.text_muted)).wrap());
        ui.add_space(theme::GAP);
        theme::headed(t, "Lists").show(ui, |ui| {
            ui.checkbox(&mut mine.tree_lines, tl("Lines to nested objects"));
            note(ui, "In the Hierarchy, a line joins each object inside another to it.");
            ui.checkbox(&mut mine.stripes, tl("Striped rows"));
            note(ui, "Every other row of a long list is shaded, so a row is easy to follow across.");
        });
    });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        editor.personalization_open = false;
    }
    if editor.personalization != before {
        apply(ctx, editor.personalization);
        ctx.request_repaint();
    }
}

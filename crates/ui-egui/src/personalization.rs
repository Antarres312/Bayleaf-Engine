//! Personalization: how the editor looks to the person using it, whatever project is open, such as
//! the lines in nested lists and striped rows. It is kept with the editor's own settings (layout,
//! language), not in the project. Project Settings > Preferences changes it; more switches of this
//! kind belong here.

use serde::{Deserialize, Serialize};

use crate::i18n::tl;
use crate::theme;

/// Light or dark colours: as the system is set, or one of them always.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeChoice {
    /// Follows the system's light or dark setting.
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeChoice {
    fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeChoice::Auto => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// What holding the right button does in the Scene view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RightDrag {
    /// The view turns where the eye stands, and W, A, S, D, Q and E move it.
    #[default]
    FirstPerson,
    /// The view circles the point it looks at; with Shift it pans.
    Turntable,
}

/// The edge of the Scene view its tool palette sits on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    /// Top and bottom lay the palette out in a row.
    pub fn is_horizontal(self) -> bool {
        matches!(self, Edge::Top | Edge::Bottom)
    }

    pub fn label(self) -> &'static str {
        match self {
            Edge::Left => "Left edge",
            Edge::Right => "Right edge",
            Edge::Top => "Top edge",
            Edge::Bottom => "Bottom edge",
        }
    }
}

/// Where the Scene view's tool palette sits: an edge, and how far along it, from 0 at its start
/// (the top or the left) to 1 at its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PalettePlace {
    pub edge: Edge,
    pub along: f32,
}

/// The look's switches.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Personalization {
    /// Light or dark colours; as the system is set unless chosen.
    pub theme: ThemeChoice,
    /// Lines from an object to its children in the Hierarchy.
    pub tree_lines: bool,
    /// Every other row of long lists shaded (zebra stripes).
    pub stripes: bool,
    /// The Project panel's icon view with files closer together; off until turned on.
    pub compact: bool,
    /// Where the Scene view's tool palette sits, as last dragged there.
    pub palette: PalettePlace,
    /// Transform's Scale keeps its proportions in the Inspector: one axis changed changes the others
    /// by the same factor. The Bounds tool sizes objects the same way while it is on.
    pub link_scale: bool,
    /// The steps the Scene view's tools go in with Shift held.
    pub snap: SnapSteps,
    /// What a drag with the right button does in the Scene view.
    pub right_drag: RightDrag,
    /// The game's folder opens in the system's file manager when an export succeeds.
    pub open_export_folder: bool,
}

impl Default for Personalization {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Auto,
            tree_lines: true,
            stripes: true,
            compact: false,
            palette: PalettePlace::default(),
            link_scale: false,
            snap: SnapSteps::default(),
            right_drag: RightDrag::default(),
            open_export_folder: true,
        }
    }
}

/// The steps a drag in the Scene view goes in with Shift held; with Ctrl and Shift, a tenth of them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SnapSteps {
    /// Scene units a move or a Bounds edge goes by.
    pub distance: f32,
    /// Degrees a turn goes by.
    pub angle: f32,
    /// What a size (Scale) goes by.
    pub size: f32,
}

impl Default for SnapSteps {
    fn default() -> Self {
        Self { distance: 1.0, angle: 15.0, size: 0.1 }
    }
}

/// Smallest and largest steps the settings take.
pub const SNAP_RANGE: std::ops::RangeInclusive<f32> = 0.001..=1000.0;

impl SnapSteps {
    /// The steps a drag goes in with the keys held now: these with Shift, a tenth of them with Ctrl
    /// and Shift, none without Shift. Steps out of range (a hand-edited settings file) are put back
    /// in it.
    pub fn held(self, modifiers: egui::Modifiers) -> Option<Self> {
        if !modifiers.shift {
            return None;
        }
        let fine = if modifiers.command { 0.1 } else { 1.0 };
        let step = |v: f32, default: f32| if v.is_finite() { v.clamp(*SNAP_RANGE.start(), *SNAP_RANGE.end()) * fine } else { default * fine };
        let defaults = Self::default();
        Some(Self { distance: step(self.distance, defaults.distance), angle: step(self.angle, defaults.angle), size: step(self.size, defaults.size) })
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

/// Makes `personalization` the one [`current`] gives, in its colours.
pub(crate) fn apply(ctx: &egui::Context, personalization: Personalization) {
    ctx.data_mut(|d| d.insert_temp(id(), personalization));
    let wanted = personalization.theme.preference();
    if ctx.options(|o| o.theme_preference) != wanted {
        ctx.set_theme(wanted);
    }
}

/// The personalization's switches, at the top of Project Settings > Preferences. They are the
/// person's own, so they work with no project open.
pub(crate) fn section(ui: &mut egui::Ui, t: &theme::Tokens, mine: &mut Personalization) {
    // Each switch with an "i" after it that says what it does.
    let explained = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui) -> egui::Response, topic: &str, text: &str| {
        ui.horizontal(|ui| {
            add(ui);
            crate::hint::info(ui, tl(topic), tl(text));
        });
    };
    theme::headed(t, "Theme").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut mine.theme, ThemeChoice::Auto, tl("Auto")).on_hover_text(tl("Light or dark as the system is set"));
            ui.radio_value(&mut mine.theme, ThemeChoice::Light, tl("Light"));
            ui.radio_value(&mut mine.theme, ThemeChoice::Dark, tl("Dark"));
            crate::hint::info(
                ui,
                tl("Theme"),
                &format!(
                    "{} {}",
                    tl("How the editor looks to you, in every project."),
                    tl("Auto follows the system's light or dark setting and changes with it.")
                ),
            );
        });
    });
    theme::headed(t, "Lists").show(ui, |ui| {
        explained(
            ui,
            &mut |ui| ui.checkbox(&mut mine.tree_lines, tl("Lines to nested objects")),
            "Lines to nested objects",
            "In the Hierarchy, a line joins each object inside another to it.",
        );
        explained(
            ui,
            &mut |ui| ui.checkbox(&mut mine.stripes, tl("Striped rows")),
            "Striped rows",
            "Every other row of a long list is shaded, so a row is easy to follow across.",
        );
        explained(
            ui,
            &mut |ui| ui.checkbox(&mut mine.compact, tl("Compact view")),
            "Compact view",
            "In the Project panel's icon view, files sit closer together, so more fit in a row.",
        );
    });
    theme::headed(t, "Scene View").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(tl("Right-drag"));
            crate::hint::info(
                ui,
                tl("Right-drag"),
                &format!(
                    "{} {}",
                    tl("A left drag selects the objects inside a rectangle; Alt and a left drag orbits, the middle button pans."),
                    crate::hint::see_guide()
                ),
            );
        });
        explained(
            ui,
            &mut |ui| ui.radio_value(&mut mine.right_drag, RightDrag::FirstPerson, tl("First person")),
            "First person",
            "The view turns where it stands; W, A, S and D move it, Q and E down and up.",
        );
        explained(
            ui,
            &mut |ui| ui.radio_value(&mut mine.right_drag, RightDrag::Turntable, tl("Turntable")),
            "Turntable",
            "The view circles the point it looks at; with Shift it pans.",
        );
    });
}

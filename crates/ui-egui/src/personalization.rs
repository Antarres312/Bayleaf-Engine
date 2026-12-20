//! Personalization: how the editor looks to the person using it, whatever project is open, such as
//! the lines in nested lists and striped rows. It is kept with the editor's own settings (layout,
//! language), not in the project. Project Settings > Preferences changes it; more switches of this
//! kind belong here.

use serde::{Deserialize, Serialize};

use crate::i18n::tl;
use crate::theme;

pub use crate::theme::{AccentHue, ThemeId};

/// The editor's colours: as the system is set (the dark or the light theme of
/// [`Personalization::auto`]), or one theme always.
///
/// Kept as `"auto"` or the theme's key; the standard themes' keys are the `"light"` and `"dark"`
/// kept before there were more themes, so older settings read back as they were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ThemeChoice {
    /// Follows the system's light or dark setting.
    #[default]
    Auto,
    /// This theme, whatever the system's setting.
    Always(ThemeId),
}

impl From<String> for ThemeChoice {
    /// A theme this editor does not know (from a newer one) reads as Auto.
    fn from(key: String) -> Self {
        ThemeId::from_key(&key).map_or(ThemeChoice::Auto, ThemeChoice::Always)
    }
}

impl From<ThemeChoice> for String {
    fn from(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::Auto => "auto".to_owned(),
            ThemeChoice::Always(id) => id.key().to_owned(),
        }
    }
}

impl ThemeChoice {
    fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeChoice::Auto => egui::ThemePreference::System,
            ThemeChoice::Always(id) if id.is_dark() => egui::ThemePreference::Dark,
            ThemeChoice::Always(_) => egui::ThemePreference::Light,
        }
    }
}

/// The themes Auto goes between: `dark` while the system is dark, `light` while it is light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoThemes {
    #[serde(with = "theme_key")]
    pub dark: ThemeId,
    #[serde(with = "theme_key")]
    pub light: ThemeId,
}

impl Default for AutoThemes {
    fn default() -> Self {
        Self { dark: ThemeId::Dark, light: ThemeId::Light }
    }
}

/// A theme kept by its key; one this editor does not know reads as the standard dark theme, which
/// [`crate::theme::select`] swaps for the standard light one where a light theme is wanted.
mod theme_key {
    use super::ThemeId;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(id: &ThemeId, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(id.key())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ThemeId, D::Error> {
        Ok(ThemeId::from_key(&String::deserialize(d)?).unwrap_or_default())
    }
}

/// An accent of one's own kept by its hue's key, or left out for the theme's own; a hue this
/// editor does not know (from a newer one) reads as the theme's own.
mod accent_key {
    use super::AccentHue;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(hue: &Option<AccentHue>, s: S) -> Result<S::Ok, S::Error> {
        match hue {
            Some(hue) => s.serialize_str(hue.key()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AccentHue>, D::Error> {
        Ok(Option::<String>::deserialize(d)?.and_then(|key| AccentHue::from_key(&key)))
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
    /// The editor's colours; as the system is set unless one theme is chosen.
    pub theme: ThemeChoice,
    /// The dark and the light theme Auto uses.
    pub auto: AutoThemes,
    /// An accent colour of one's own in every theme, in place of each theme's own.
    #[serde(with = "accent_key", skip_serializing_if = "Option::is_none")]
    pub accent: Option<AccentHue>,
    /// Lines from an object to its children in the Hierarchy.
    pub tree_lines: bool,
    /// Every other row of long lists shaded (zebra stripes).
    pub stripes: bool,
    /// The Project panel's icon view with files closer together; off until turned on.
    pub compact: bool,
    /// Where the Scene view's tool palette sits, as last dragged there.
    pub palette: PalettePlace,
    /// Where the Scene view's view palette (drawing modes and overlays) sits; at first on the right.
    pub view_palette: PalettePlace,
    /// Transform's Scale keeps its proportions in the Inspector: one axis changed changes the others
    /// by the same factor. The Bounds tool sizes objects the same way while it is on.
    pub link_scale: bool,
    /// The steps the Scene view's tools go in with Shift held.
    pub snap: SnapSteps,
    /// What a drag with the right button does in the Scene view.
    pub right_drag: RightDrag,
    /// The game's folder opens in the system's file manager when an export succeeds.
    pub open_export_folder: bool,
    /// Which columns of row controls the Hierarchy shows at its left edge.
    pub hierarchy_columns: HierarchyColumns,
}

/// The columns of row controls at the Hierarchy's left edge, each lined up for every object
/// whatever its depth. All show at first; the menu above the list turns them off and on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HierarchyColumns {
    /// The eye of Hidden in Scene View.
    pub hidden_in_scene_view: bool,
    /// The Active switch.
    pub active: bool,
}

impl Default for HierarchyColumns {
    fn default() -> Self {
        Self { hidden_in_scene_view: true, active: true }
    }
}

impl Default for Personalization {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Auto,
            auto: AutoThemes::default(),
            accent: None,
            tree_lines: true,
            stripes: true,
            compact: false,
            palette: PalettePlace::default(),
            view_palette: PalettePlace { edge: Edge::Right, along: 0.0 },
            link_scale: false,
            snap: SnapSteps::default(),
            right_drag: RightDrag::default(),
            open_export_folder: true,
            hierarchy_columns: HierarchyColumns::default(),
        }
    }
}

/// The steps a drag in the Scene view goes in with Shift held (or always, with Snap to Grid on, and
/// then Shift drags freely); with Ctrl, a tenth of them. And how moving snaps to what is in the scene.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SnapSteps {
    /// Scene units a move or a Bounds edge goes by.
    pub distance: f32,
    /// Degrees a turn goes by.
    pub angle: f32,
    /// What a size (Scale) goes by.
    pub size: f32,
    /// Snap to Grid: drags go in the steps without Shift; Shift held drags freely.
    pub grid: bool,
    /// Snap to Surfaces: the Move tool's middle dot lays the object on the surface under the pointer.
    pub surface: bool,
    /// With Snap to Surfaces: the object also turns so its up follows the surface.
    pub turn_to_surface: bool,
}

impl Default for SnapSteps {
    fn default() -> Self {
        Self { distance: 1.0, angle: 15.0, size: 0.1, grid: false, surface: false, turn_to_surface: false }
    }
}

/// Smallest and largest steps the settings take.
pub const SNAP_RANGE: std::ops::RangeInclusive<f32> = 0.001..=1000.0;

impl SnapSteps {
    /// The steps a drag goes in with the keys held now: these with Shift, a tenth of them with Ctrl
    /// and Shift, none without Shift; with Snap to Grid on, these without Shift, a tenth of them with
    /// Ctrl (and Shift or not), none with Shift alone. Steps out of range (a hand-edited settings
    /// file) are put back in it.
    pub fn held(self, modifiers: egui::Modifiers) -> Option<Self> {
        let on = if self.grid { !modifiers.shift || modifiers.command } else { modifiers.shift };
        if !on {
            return None;
        }
        let fine = if modifiers.command { 0.1 } else { 1.0 };
        let step = |v: f32, default: f32| if v.is_finite() { v.clamp(*SNAP_RANGE.start(), *SNAP_RANGE.end()) * fine } else { default * fine };
        let defaults = Self::default();
        Some(Self { distance: step(self.distance, defaults.distance), angle: step(self.angle, defaults.angle), size: step(self.size, defaults.size), ..self })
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

    /// The dark and the light theme to install: Auto's two, with a theme chosen always in the
    /// place of the one of its kind.
    pub fn themes(&self) -> (ThemeId, ThemeId) {
        match self.theme {
            ThemeChoice::Auto => (self.auto.dark, self.auto.light),
            ThemeChoice::Always(id) if id.is_dark() => (id, self.auto.light),
            ThemeChoice::Always(id) => (self.auto.dark, id),
        }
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
    let (dark, light) = personalization.themes();
    theme::select(ctx, dark, light, personalization.accent);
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
            crate::hint::info(
                ui,
                tl("Theme"),
                &format!(
                    "{} {} {}",
                    tl("How the editor looks to you, in every project."),
                    tl("Auto follows the system's light or dark setting and changes with it, between the dark and the light theme chosen here."),
                    tl("Or choose a theme below to use it always.")
                ),
            );
        });
        auto_theme_row(ui, t, "Dark theme", "The theme Auto uses while the system is set to dark", &mut mine.auto.dark, true);
        auto_theme_row(ui, t, "Light theme", "The theme Auto uses while the system is set to light", &mut mine.auto.light, false);
        ui.add_space(theme::GAP);
        ui.label(egui::RichText::new(tl("One theme always")).color(t.text_muted));
        ui.horizontal_wrapped(|ui| {
            for id in ThemeId::ALL {
                if theme_tile(ui, id, mine.theme == ThemeChoice::Always(id), mine.accent).clicked() {
                    mine.theme = ThemeChoice::Always(id);
                }
            }
        });
        ui.add_space(theme::GAP);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tl("Accent colour")).color(t.text_muted));
            crate::hint::info(
                ui,
                tl("Accent colour"),
                tl("The colour of chosen things and main buttons, in every theme. Each theme makes it as light or dark as its text needs to read on it."),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for hue in std::iter::once(None).chain(AccentHue::ALL.map(Some)) {
                if accent_swatch(ui, hue, mine.accent == hue).clicked() {
                    mine.accent = hue;
                }
            }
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

/// A labelled choice of the dark (or light) theme Auto uses, among the themes of that kind.
fn auto_theme_row(ui: &mut egui::Ui, t: &theme::Tokens, label: &str, hint: &str, chosen: &mut ThemeId, dark: bool) {
    crate::value_editor::row(ui, t, label, |ui, label, width| {
        craft_ui::ComboBox::from_id_salt(("auto theme", dark))
            .width(width.min(180.0))
            .selected_text(tl(chosen.name()))
            .show_ui(ui, |ui| {
                for id in ThemeId::ALL.into_iter().filter(|id| id.is_dark() == dark) {
                    if ui.selectable_label(*chosen == id, tl(id.name())).on_hover_text(tl(id.about())).clicked() {
                        *chosen = id;
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(tl(hint));
    });
}

/// Side of an accent's swatch in the chooser.
const SWATCH: f32 = 26.0;

/// An accent's swatch: a square in the accent as the theme drawn now makes it (half the theme's
/// own and half a mark for the theme's own accent), as a radio button named after the hue.
fn accent_swatch(ui: &mut egui::Ui, hue: Option<AccentHue>, selected: bool) -> egui::Response {
    let now = theme::tokens(ui);
    let themes = theme::installed(ui.ctx());
    let drawn = if ui.visuals().dark_mode { themes.dark } else { themes.light };
    let its = drawn.tokens_with(hue);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(SWATCH, SWATCH), egui::Sense::click());
    let name = hue.map_or_else(|| tl("Theme's own"), |hue| tl(hue.name()));
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let swatch = rect.shrink(3.0);
        painter.rect_filled(swatch, theme::RADIUS, its.accent);
        if hue.is_none() {
            // The theme's own: a diagonal line through it, as each theme has its own.
            painter.line_segment([swatch.left_bottom(), swatch.right_top()], egui::Stroke::new(1.5, its.on_accent));
        }
        // Chosen: a mark in the text colour on the accent, so the choice does not rest on colour.
        if selected {
            painter.circle_filled(swatch.center(), 3.5, its.on_accent);
            painter.rect_stroke(rect, theme::RADIUS, egui::Stroke::new(1.5, now.text), egui::StrokeKind::Inside);
        }
        if response.has_focus() {
            painter.rect_stroke(rect.expand(2.0), theme::RADIUS, egui::Stroke::new(1.5, now.focus), egui::StrokeKind::Outside);
        }
    }
    response.on_hover_text(name)
}

/// Size of a theme's tile in the chooser: a small picture of the theme above its name.
const TILE: egui::Vec2 = egui::vec2(116.0, 90.0);

/// A theme's tile: a picture drawn in its own colours (a panel with text, a field and an accent
/// button on its backdrop) and its name, as a radio button. The frame and the name are in the
/// colours of the theme shown now; the picture's accent is `accent` where one of one's own is chosen.
fn theme_tile(ui: &mut egui::Ui, id: ThemeId, selected: bool, accent: Option<AccentHue>) -> egui::Response {
    let now = theme::tokens(ui);
    let its = id.tokens_with(accent);
    let (rect, response) = ui.allocate_exact_size(TILE, egui::Sense::click());
    let name = tl(id.name());
    let spoken = if id.high_contrast() { crate::i18n::tf("{name}, high contrast", &[("name", name)]) } else { name.to_owned() };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), selected, &spoken));
    if !ui.is_rect_visible(rect) {
        return response.on_hover_text(tl(id.about()));
    }
    let painter = ui.painter().with_clip_rect(rect.expand(3.0));
    let fill = if response.is_pointer_button_down_on() {
        now.surface_active
    } else if response.hovered() {
        now.surface_hover
    } else {
        now.surface
    };
    painter.rect_filled(rect, theme::CARD_RADIUS, fill);

    // The picture, in the theme's own colours.
    let picture = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), egui::vec2(rect.width() - 8.0, 50.0));
    painter.rect_filled(picture, theme::RADIUS, its.backdrop);
    let panel = picture.shrink(4.0);
    painter.rect_filled(panel, theme::RADIUS, its.panel);
    let bar = |x: f32, y: f32, width: f32, color: egui::Color32| {
        painter.rect_filled(egui::Rect::from_min_size(panel.min + egui::vec2(x, y), egui::vec2(width, 3.0)), 1.0, color);
    };
    bar(6.0, 5.0, 44.0, its.text);
    bar(6.0, 11.0, 30.0, its.text_muted);
    let field = egui::Rect::from_min_size(panel.min + egui::vec2(6.0, 19.0), egui::vec2(52.0, 11.0));
    painter.rect_filled(field, theme::RADIUS, its.field);
    bar(9.0, 23.0, 26.0, its.text);
    let button = egui::Rect::from_min_max(egui::pos2(panel.max.x - 34.0, field.min.y), egui::pos2(panel.max.x - 6.0, field.max.y));
    painter.rect_filled(button, theme::RADIUS, its.accent);
    painter.rect_filled(egui::Rect::from_center_size(button.center(), egui::vec2(14.0, 3.0)), 1.0, its.on_accent);
    let control = egui::Rect::from_min_size(egui::pos2(field.min.x, field.max.y + 3.0), egui::vec2(24.0, 5.0));
    painter.rect_filled(control, theme::RADIUS, its.control);

    // A radio mark (filled when chosen, so the choice does not rest on colour) and the name.
    let row = egui::Rect::from_min_max(egui::pos2(rect.min.x + 6.0, picture.max.y + 2.0), egui::pos2(rect.max.x - 4.0, rect.max.y - 2.0));
    let mark = egui::pos2(row.min.x + 5.0, row.min.y + 7.0);
    painter.circle_stroke(mark, 5.0, egui::Stroke::new(1.5, now.text_muted));
    if selected {
        painter.circle_filled(mark, 2.5, now.text);
    }
    let body = egui::TextStyle::Body.resolve(ui.style());
    painter.text(egui::pos2(mark.x + 9.0, mark.y), egui::Align2::LEFT_CENTER, name, body, now.text);
    if id.high_contrast() {
        let small = egui::TextStyle::Small.resolve(ui.style());
        painter.text(egui::pos2(row.min.x, row.max.y - 1.0), egui::Align2::LEFT_BOTTOM, tl("High contrast"), small, now.text_muted);
    }

    // Chosen: an accent frame; keyboard focus: the focus ring outside it.
    if selected {
        painter.rect_stroke(rect.shrink(1.0), theme::CARD_RADIUS, egui::Stroke::new(2.0, now.accent), egui::StrokeKind::Inside);
    }
    if response.has_focus() {
        painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, egui::Stroke::new(1.5, now.focus), egui::StrokeKind::Outside);
    }
    response.on_hover_text(tl(id.about()))
}

#[cfg(test)]
mod tests {
    use super::{AutoThemes, Personalization, ThemeChoice, ThemeId};

    #[test]
    fn settings_kept_before_there_were_more_themes_read_back_as_they_were() {
        let theme = |text: &str| Personalization::from_text(text).unwrap().theme;
        assert_eq!(theme(r#"{"theme":"light"}"#), ThemeChoice::Always(ThemeId::Light));
        assert_eq!(theme(r#"{"theme":"dark"}"#), ThemeChoice::Always(ThemeId::Dark));
        assert_eq!(theme(r#"{"theme":"auto"}"#), ThemeChoice::Auto);
        let old = Personalization::from_text(r#"{"theme":"dark","treeLines":false}"#).unwrap();
        assert_eq!(old.auto, AutoThemes::default(), "Auto keeps the standard themes");
        assert!(!old.tree_lines);
    }

    #[test]
    fn a_chosen_theme_and_autos_themes_come_back_and_unknown_ones_fall_back() {
        let mine = Personalization {
            theme: ThemeChoice::Always(ThemeId::Ember),
            auto: AutoThemes { dark: ThemeId::Tide, light: ThemeId::Linen },
            ..Default::default()
        };
        assert_eq!(Personalization::from_text(&mine.to_text()), Some(mine));
        // A theme from a newer editor that this one does not know.
        let newer = Personalization::from_text(r#"{"theme":"someNewTheme","auto":{"dark":"someNewTheme","light":"ink"}}"#).unwrap();
        assert_eq!(newer.theme, ThemeChoice::Auto);
        assert!(newer.auto.dark.is_dark());
        // A theme always takes the place of Auto's theme of its kind; the other stays installed.
        assert_eq!(mine.themes(), (ThemeId::Ember, ThemeId::Linen));
        let light = Personalization { theme: ThemeChoice::Always(ThemeId::Snow), ..mine };
        assert_eq!(light.themes(), (ThemeId::Tide, ThemeId::Snow));
    }

    #[test]
    fn snap_to_grid_snaps_without_shift_and_shift_then_drags_freely() {
        let (none, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);
        let ctrl = egui::Modifiers { command: true, ctrl: true, ..Default::default() };
        let ctrl_shift = egui::Modifiers { shift: true, ..ctrl };
        let steps = super::SnapSteps::default();
        assert!(steps.held(none).is_none() && steps.held(shift).is_some(), "off: Shift snaps");
        let grid = super::SnapSteps { grid: true, ..steps };
        assert!(grid.held(none).is_some(), "on: snaps without a key");
        assert!(grid.held(shift).is_none(), "on: Shift drags freely");
        let fine = grid.held(ctrl).unwrap();
        assert!(fine.distance < grid.distance && grid.held(ctrl_shift).is_some(), "Ctrl still gives a tenth");
        // Settings kept before these switches read back with them off.
        let old = Personalization::from_text(r#"{"snap":{"distance":2}}"#).unwrap();
        assert!(!old.snap.grid && !old.snap.surface && old.snap.distance == 2.0);
        assert_eq!(old.view_palette.edge, super::Edge::Right, "the view palette starts on the right");
    }

    #[test]
    fn an_accent_of_ones_own_comes_back_and_an_unknown_one_is_the_themes_own() {
        let mine = Personalization { accent: Some(super::AccentHue::Violet), ..Default::default() };
        assert_eq!(Personalization::from_text(&mine.to_text()), Some(mine));
        assert!(!Personalization::default().to_text().contains("accent"), "the theme's own is not written");
        let newer = Personalization::from_text(r#"{"accent":"someNewHue","treeLines":false}"#).unwrap();
        assert!(newer.accent.is_none() && !newer.tree_lines, "the rest still reads");
    }

    #[test]
    fn the_hierarchys_columns_come_back_and_older_settings_show_them_all() {
        let mine = Personalization { hierarchy_columns: super::HierarchyColumns { hidden_in_scene_view: false, active: true }, ..Default::default() };
        assert_eq!(Personalization::from_text(&mine.to_text()), Some(mine));
        let old = Personalization::from_text(r#"{"treeLines":false}"#).unwrap();
        assert!(old.hierarchy_columns.hidden_in_scene_view && old.hierarchy_columns.active, "kept before the columns could be chosen: all show");
    }
}

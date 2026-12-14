//! Theme tokens: every colour, size and spacing the editor uses comes from here (AA 14).
//!
//! There are several sets ([`ThemeId`]), each dark or light: the standard Dark and Light and
//! alternatives the person may choose. One dark and one light theme are installed at a time, and
//! the editor follows the system setting between them unless one theme is chosen always. Text pairs
//! meet WCAG 2.2 AA (4.5:1) and the keyboard focus ring 3:1 in every theme, and the high contrast
//! themes 7:1, checked by the tests at the bottom. Controls are told apart by fill shades instead
//! of outlines (outlined too in the high contrast themes); their labels identify them.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, ThemePreference, Vec2};

/// Named colours and sizes of one theme.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tokens {
    /// Behind panels and between docked areas.
    pub backdrop: Color32,
    /// Panel background.
    pub panel: Color32,
    /// Cards inside panels, such as inspector components.
    pub surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    /// Background of every other row in long lists (zebra stripes).
    pub stripe: Color32,
    /// Hairlines between areas; decorative only.
    pub divider: Color32,
    /// Lines that show how a list nests, such as the Hierarchy's from an object to its children:
    /// stronger than a divider, yet below text.
    pub guide: Color32,
    /// Recessed fill of text and number fields.
    pub field: Color32,
    pub field_hover: Color32,
    /// Fill of buttons, check boxes and choice lists, at rest, hovered and pressed.
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    /// Keyboard focus ring (3:1 against everything it surrounds).
    pub focus: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    /// Brand colour of the logo; decorative only, never for text.
    pub brand: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub axis_z: Color32,
    pub warning: Color32,
    /// Text and marks on a warning fill.
    pub on_warning: Color32,
    pub error: Color32,
    /// Graph pins and links, by what they carry. Pins also differ by shape (flow pins are arrows).
    pub pin_flow: Color32,
    pub pin_number: Color32,
    pub pin_vector: Color32,
    pub pin_color: Color32,
    pub pin_bool: Color32,
    pub pin_any: Color32,
    pub pin_object: Color32,
    pub pin_text: Color32,
    pub pin_int: Color32,
    pub pin_component: Color32,
    /// Motions in animation states.
    pub pin_motion: Color32,
    /// The links of a behaviour tree, from a node to the nodes below it.
    pub pin_behaviour: Color32,
    /// A behaviour tree node running now, and what one gave the last time it ran, on the canvas.
    pub status_running: Color32,
    pub status_succeeded: Color32,
    pub status_failed: Color32,
    /// The Project panel's folder colours, in the order of
    /// `bayleaf_engine::folder_styles::FolderColor::ALL` (the theme's own first): each 3:1 against
    /// panels, stripes and a hovered tile, checked by `folder_icon`'s tests.
    pub folders: [Color32; 10],
}

pub(crate) const DARK: Tokens = Tokens {
    backdrop: Color32::from_rgb(0x13, 0x15, 0x1A),
    panel: Color32::from_rgb(0x1B, 0x1E, 0x25),
    surface: Color32::from_rgb(0x23, 0x27, 0x31),
    surface_hover: Color32::from_rgb(0x2B, 0x30, 0x3B),
    surface_active: Color32::from_rgb(0x35, 0x3B, 0x48),
    stripe: Color32::from_rgb(0x21, 0x25, 0x2D),
    divider: Color32::from_rgb(0x2C, 0x31, 0x3B),
    guide: Color32::from_rgb(0x4A, 0x51, 0x5E),
    field: Color32::from_rgb(0x14, 0x17, 0x1C),
    field_hover: Color32::from_rgb(0x1C, 0x20, 0x27),
    control: Color32::from_rgb(0x2F, 0x35, 0x41),
    control_hover: Color32::from_rgb(0x39, 0x40, 0x4D),
    control_active: Color32::from_rgb(0x44, 0x4C, 0x5B),
    focus: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    text: Color32::from_rgb(0xE6, 0xE8, 0xEE),
    text_muted: Color32::from_rgb(0xA6, 0xAC, 0xB9),
    accent: Color32::from_rgb(0x3E, 0x7A, 0x58),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::WHITE,
    axis_x: Color32::from_rgb(0xF4, 0x70, 0x67),
    axis_y: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    axis_z: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    warning: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    on_warning: Color32::from_rgb(0x13, 0x15, 0x1A),
    error: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_flow: Color32::from_rgb(0xE6, 0xE8, 0xEE),
    pin_number: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    pin_vector: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    pin_color: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    pin_bool: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_any: Color32::from_rgb(0xC4, 0x9B, 0xFF),
    pin_object: Color32::from_rgb(0x4F, 0xD1, 0xC5),
    pin_text: Color32::from_rgb(0xF2, 0x8F, 0xC6),
    pin_int: Color32::from_rgb(0xB5, 0xD9, 0x6A),
    pin_component: Color32::from_rgb(0xFF, 0xA8, 0x5C),
    pin_motion: Color32::from_rgb(0x9C, 0xC8, 0xFF),
    pin_behaviour: Color32::from_rgb(0xE6, 0xC8, 0x5A),
    status_running: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    status_succeeded: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    status_failed: Color32::from_rgb(0xFF, 0x7B, 0x72),
    folders: [
        Color32::from_rgb(0xD9, 0xAE, 0x5C), // Default
        Color32::from_rgb(0xEF, 0x6B, 0x6B), // Red
        Color32::from_rgb(0xF0, 0x90, 0x4A), // Orange
        Color32::from_rgb(0xE8, 0xC9, 0x3A), // Yellow
        Color32::from_rgb(0x5C, 0xC0, 0x7A), // Green
        Color32::from_rgb(0x3F, 0xC1, 0xB0), // Teal
        Color32::from_rgb(0x5A, 0x9C, 0xF0), // Blue
        Color32::from_rgb(0xA9, 0x8A, 0xF0), // Purple
        Color32::from_rgb(0xEC, 0x7D, 0xB8), // Pink
        Color32::from_rgb(0x9A, 0xA1, 0xAD), // Grey
    ],
};

pub(crate) const LIGHT: Tokens = Tokens {
    backdrop: Color32::from_rgb(0xE6, 0xE9, 0xEE),
    panel: Color32::from_rgb(0xF5, 0xF6, 0xF8),
    surface: Color32::WHITE,
    surface_hover: Color32::from_rgb(0xEE, 0xF0, 0xF4),
    surface_active: Color32::from_rgb(0xE1, 0xE5, 0xEB),
    stripe: Color32::from_rgb(0xEC, 0xEE, 0xF2),
    divider: Color32::from_rgb(0xD9, 0xDD, 0xE3),
    guide: Color32::from_rgb(0xBC, 0xC2, 0xCC),
    field: Color32::from_rgb(0xED, 0xEF, 0xF3),
    field_hover: Color32::from_rgb(0xE4, 0xE8, 0xEE),
    control: Color32::from_rgb(0xE3, 0xE7, 0xED),
    control_hover: Color32::from_rgb(0xD8, 0xDD, 0xE5),
    control_active: Color32::from_rgb(0xCC, 0xD3, 0xDC),
    focus: Color32::from_rgb(0x2F, 0x6B, 0x4B),
    text: Color32::from_rgb(0x1B, 0x20, 0x2C),
    text_muted: Color32::from_rgb(0x55, 0x5D, 0x6C),
    accent: Color32::from_rgb(0x2F, 0x6B, 0x4B),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::WHITE,
    axis_x: Color32::from_rgb(0xC0, 0x36, 0x31),
    axis_y: Color32::from_rgb(0x2E, 0x7D, 0x32),
    axis_z: Color32::from_rgb(0x1F, 0x63, 0xC6),
    warning: Color32::from_rgb(0x9A, 0x67, 0x00),
    on_warning: Color32::WHITE,
    error: Color32::from_rgb(0xC6, 0x28, 0x28),
    pin_flow: Color32::from_rgb(0x1B, 0x20, 0x2C),
    pin_number: Color32::from_rgb(0x2E, 0x7D, 0x32),
    pin_vector: Color32::from_rgb(0x1F, 0x63, 0xC6),
    pin_color: Color32::from_rgb(0x9A, 0x67, 0x00),
    pin_bool: Color32::from_rgb(0xC6, 0x28, 0x28),
    pin_any: Color32::from_rgb(0x7B, 0x3F, 0xC4),
    pin_object: Color32::from_rgb(0x00, 0x79, 0x72),
    pin_text: Color32::from_rgb(0xB0, 0x2E, 0x78),
    pin_int: Color32::from_rgb(0x4F, 0x6B, 0x12),
    pin_component: Color32::from_rgb(0xA8, 0x4A, 0x00),
    pin_motion: Color32::from_rgb(0x1F, 0x55, 0xA8),
    pin_behaviour: Color32::from_rgb(0x7A, 0x5C, 0x00),
    status_running: Color32::from_rgb(0x1F, 0x63, 0xC6),
    status_succeeded: Color32::from_rgb(0x23, 0x6A, 0x28),
    status_failed: Color32::from_rgb(0xC6, 0x28, 0x28),
    folders: [
        Color32::from_rgb(0xA8, 0x75, 0x14), // Default
        Color32::from_rgb(0xC7, 0x38, 0x38), // Red
        Color32::from_rgb(0xC2, 0x57, 0x0F), // Orange
        Color32::from_rgb(0x8F, 0x72, 0x00), // Yellow
        Color32::from_rgb(0x2A, 0x83, 0x44), // Green
        Color32::from_rgb(0x00, 0x80, 0x6F), // Teal
        Color32::from_rgb(0x2F, 0x6C, 0xCB), // Blue
        Color32::from_rgb(0x7A, 0x52, 0xC7), // Purple
        Color32::from_rgb(0xBC, 0x3A, 0x7C), // Pink
        Color32::from_rgb(0x69, 0x71, 0x80), // Grey
    ],
};

/// One of the editor's colour themes. The first two are the standard ones; the others are
/// alternatives the person may choose in Project Settings > Preferences > Theme. A new theme is a
/// [`Tokens`] set here and a line in each `match` below; the contrast tests check it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeId {
    /// The standard dark theme.
    #[default]
    Dark,
    /// The standard light theme.
    Light,
    SoftDark,
    Ink,
    Snow,
    Ember,
    Tide,
    Linen,
}

impl ThemeId {
    /// Every theme, in the order the chooser shows them.
    pub const ALL: [ThemeId; 8] =
        [ThemeId::Dark, ThemeId::Light, ThemeId::SoftDark, ThemeId::Ink, ThemeId::Snow, ThemeId::Ember, ThemeId::Tide, ThemeId::Linen];

    /// As kept in the editor's settings. The standard themes keep the words saved before there were
    /// more, so older settings read back.
    pub fn key(self) -> &'static str {
        match self {
            ThemeId::Dark => "dark",
            ThemeId::Light => "light",
            ThemeId::SoftDark => "softDark",
            ThemeId::Ink => "ink",
            ThemeId::Snow => "snow",
            ThemeId::Ember => "ember",
            ThemeId::Tide => "tide",
            ThemeId::Linen => "linen",
        }
    }

    /// The theme kept as `key`, if there is one.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }

    /// The name the chooser shows (English; translated where shown).
    pub fn name(self) -> &'static str {
        match self {
            ThemeId::Dark => "Dark",
            ThemeId::Light => "Light",
            ThemeId::SoftDark => "Soft Dark",
            ThemeId::Ink => "Ink",
            ThemeId::Snow => "Snow",
            ThemeId::Ember => "Ember",
            ThemeId::Tide => "Tide",
            ThemeId::Linen => "Linen",
        }
    }

    /// How it looks, in a line (English; translated where shown).
    pub fn about(self) -> &'static str {
        match self {
            ThemeId::Dark => "The standard dark theme: blue-grey panels and a green accent.",
            ThemeId::Light => "The standard light theme: pale grey panels and a green accent.",
            ThemeId::SoftDark => "A dimmer dark: raised grey panels, softer text and a lavender accent, for less glare.",
            ThemeId::Ink => "High contrast dark: black panels, white text, outlined controls and a yellow focus ring.",
            ThemeId::Snow => "High contrast light: white panels, black text, outlined controls and a deep blue focus ring.",
            ThemeId::Ember => "A warm dark: brown-charcoal panels, an amber focus ring and a rust accent.",
            ThemeId::Tide => "A cool dark: navy panels, a sky-blue focus ring and an ocean-blue accent.",
            ThemeId::Linen => "A warm light: cream, paper-like panels and a brown accent.",
        }
    }

    /// Dark colours: egui's own widgets draw on its dark base, and Auto uses it when the system is dark.
    pub fn is_dark(self) -> bool {
        matches!(self, ThemeId::Dark | ThemeId::SoftDark | ThemeId::Ink | ThemeId::Ember | ThemeId::Tide)
    }

    /// Text at 7:1 or more and controls outlined, for people who need stronger contrast.
    pub fn high_contrast(self) -> bool {
        matches!(self, ThemeId::Ink | ThemeId::Snow)
    }

    pub(crate) fn tokens(self) -> &'static Tokens {
        match self {
            ThemeId::Dark => &DARK,
            ThemeId::Light => &LIGHT,
            ThemeId::SoftDark => &SOFT_DARK,
            ThemeId::Ink => &INK,
            ThemeId::Snow => &SNOW,
            ThemeId::Ember => &EMBER,
            ThemeId::Tide => &TIDE,
            ThemeId::Linen => &LINEN,
        }
    }
}

const SOFT_DARK: Tokens = Tokens {
    backdrop: Color32::from_rgb(0x21, 0x22, 0x28),
    panel: Color32::from_rgb(0x29, 0x2B, 0x32),
    surface: Color32::from_rgb(0x30, 0x32, 0x3A),
    surface_hover: Color32::from_rgb(0x37, 0x3A, 0x43),
    surface_active: Color32::from_rgb(0x40, 0x43, 0x4D),
    stripe: Color32::from_rgb(0x2E, 0x30, 0x38),
    divider: Color32::from_rgb(0x3A, 0x3C, 0x45),
    guide: Color32::from_rgb(0x5A, 0x5E, 0x6A),
    field: Color32::from_rgb(0x23, 0x25, 0x2B),
    field_hover: Color32::from_rgb(0x2A, 0x2C, 0x33),
    control: Color32::from_rgb(0x3B, 0x3E, 0x48),
    control_hover: Color32::from_rgb(0x44, 0x47, 0x51),
    control_active: Color32::from_rgb(0x4D, 0x51, 0x5C),
    focus: Color32::from_rgb(0xE8, 0xC2, 0x7A),
    text: Color32::from_rgb(0xDC, 0xDD, 0xE3),
    text_muted: Color32::from_rgb(0xAA, 0xAD, 0xB8),
    accent: Color32::from_rgb(0x9A, 0xA4, 0xE6),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0x16, 0x17, 0x1C),
    axis_x: Color32::from_rgb(0xF5, 0x7A, 0x70),
    axis_y: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    axis_z: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    warning: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    on_warning: Color32::from_rgb(0x13, 0x15, 0x1A),
    error: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_flow: Color32::from_rgb(0xDC, 0xDD, 0xE3),
    pin_number: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    pin_vector: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    pin_color: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    pin_bool: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_any: Color32::from_rgb(0xC4, 0x9B, 0xFF),
    pin_object: Color32::from_rgb(0x4F, 0xD1, 0xC5),
    pin_text: Color32::from_rgb(0xF2, 0x8F, 0xC6),
    pin_int: Color32::from_rgb(0xB5, 0xD9, 0x6A),
    pin_component: Color32::from_rgb(0xFF, 0xA8, 0x5C),
    pin_motion: Color32::from_rgb(0x9C, 0xC8, 0xFF),
    pin_behaviour: Color32::from_rgb(0xE6, 0xC8, 0x5A),
    status_running: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    status_succeeded: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    status_failed: Color32::from_rgb(0xFF, 0x7B, 0x72),
    folders: [
        Color32::from_rgb(0xDD, 0xB5, 0x66), // Default
        Color32::from_rgb(0xF2, 0x79, 0x79), // Red
        Color32::from_rgb(0xF2, 0x9A, 0x58), // Orange
        Color32::from_rgb(0xEA, 0xCF, 0x4E), // Yellow
        Color32::from_rgb(0x6C, 0xC9, 0x86), // Green
        Color32::from_rgb(0x52, 0xC9, 0xB9), // Teal
        Color32::from_rgb(0x6F, 0xA9, 0xF2), // Blue
        Color32::from_rgb(0xB4, 0x9A, 0xF2), // Purple
        Color32::from_rgb(0xEE, 0x8C, 0xC1), // Pink
        Color32::from_rgb(0xA6, 0xAD, 0xB8), // Grey
    ],
};

const INK: Tokens = Tokens {
    backdrop: Color32::from_rgb(0x00, 0x00, 0x00),
    panel: Color32::from_rgb(0x0B, 0x0B, 0x0B),
    surface: Color32::from_rgb(0x16, 0x16, 0x16),
    surface_hover: Color32::from_rgb(0x22, 0x22, 0x22),
    surface_active: Color32::from_rgb(0x2E, 0x2E, 0x2E),
    stripe: Color32::from_rgb(0x14, 0x14, 0x14),
    divider: Color32::from_rgb(0x6A, 0x6A, 0x6A),
    guide: Color32::from_rgb(0xA0, 0xA0, 0xA0),
    field: Color32::from_rgb(0x00, 0x00, 0x00),
    field_hover: Color32::from_rgb(0x10, 0x10, 0x10),
    control: Color32::from_rgb(0x1F, 0x1F, 0x1F),
    control_hover: Color32::from_rgb(0x2D, 0x2D, 0x2D),
    control_active: Color32::from_rgb(0x3C, 0x3C, 0x3C),
    focus: Color32::from_rgb(0xFF, 0xD4, 0x3B),
    text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    text_muted: Color32::from_rgb(0xD6, 0xD6, 0xD6),
    accent: Color32::from_rgb(0x5F, 0xD7, 0xE6),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0x00, 0x00, 0x00),
    axis_x: Color32::from_rgb(0xFF, 0x7D, 0x73),
    axis_y: Color32::from_rgb(0x7F, 0xE0, 0x82),
    axis_z: Color32::from_rgb(0x7F, 0xC6, 0xFF),
    warning: Color32::from_rgb(0xFF, 0xD4, 0x3B),
    on_warning: Color32::from_rgb(0x00, 0x00, 0x00),
    error: Color32::from_rgb(0xFF, 0x8A, 0x80),
    pin_flow: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    pin_number: Color32::from_rgb(0x7F, 0xE0, 0x82),
    pin_vector: Color32::from_rgb(0x7F, 0xC6, 0xFF),
    pin_color: Color32::from_rgb(0xFF, 0xD4, 0x3B),
    pin_bool: Color32::from_rgb(0xFF, 0x8A, 0x80),
    pin_any: Color32::from_rgb(0xD2, 0xB0, 0xFF),
    pin_object: Color32::from_rgb(0x5F, 0xE3, 0xD6),
    pin_text: Color32::from_rgb(0xFF, 0x9F, 0xD2),
    pin_int: Color32::from_rgb(0xC6, 0xE7, 0x7A),
    pin_component: Color32::from_rgb(0xFF, 0xB2, 0x6B),
    pin_motion: Color32::from_rgb(0xA9, 0xD2, 0xFF),
    pin_behaviour: Color32::from_rgb(0xF0, 0xD4, 0x6A),
    status_running: Color32::from_rgb(0x7F, 0xC6, 0xFF),
    status_succeeded: Color32::from_rgb(0x7F, 0xE0, 0x82),
    status_failed: Color32::from_rgb(0xFF, 0x8A, 0x80),
    folders: [
        Color32::from_rgb(0xF0, 0xC6, 0x74), // Default
        Color32::from_rgb(0xFF, 0x80, 0x80), // Red
        Color32::from_rgb(0xFF, 0xA3, 0x5C), // Orange
        Color32::from_rgb(0xFF, 0xE1, 0x4D), // Yellow
        Color32::from_rgb(0x6E, 0xE0, 0x8E), // Green
        Color32::from_rgb(0x4F, 0xE0, 0xCC), // Teal
        Color32::from_rgb(0x7A, 0xB8, 0xFF), // Blue
        Color32::from_rgb(0xC4, 0xA8, 0xFF), // Purple
        Color32::from_rgb(0xFF, 0x99, 0xCF), // Pink
        Color32::from_rgb(0xC2, 0xC7, 0xD0), // Grey
    ],
};

const SNOW: Tokens = Tokens {
    backdrop: Color32::from_rgb(0xDA, 0xDA, 0xDA),
    panel: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    surface: Color32::from_rgb(0xF6, 0xF6, 0xF6),
    surface_hover: Color32::from_rgb(0xEA, 0xEA, 0xEA),
    surface_active: Color32::from_rgb(0xDC, 0xDC, 0xDC),
    stripe: Color32::from_rgb(0xEF, 0xEF, 0xEF),
    divider: Color32::from_rgb(0x70, 0x70, 0x70),
    guide: Color32::from_rgb(0x50, 0x50, 0x50),
    field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    field_hover: Color32::from_rgb(0xF0, 0xF0, 0xF0),
    control: Color32::from_rgb(0xE4, 0xE4, 0xE4),
    control_hover: Color32::from_rgb(0xD4, 0xD4, 0xD4),
    control_active: Color32::from_rgb(0xC4, 0xC4, 0xC4),
    focus: Color32::from_rgb(0x00, 0x33, 0xB3),
    text: Color32::from_rgb(0x00, 0x00, 0x00),
    text_muted: Color32::from_rgb(0x33, 0x33, 0x33),
    accent: Color32::from_rgb(0x00, 0x4C, 0x99),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    axis_x: Color32::from_rgb(0xA3, 0x00, 0x00),
    axis_y: Color32::from_rgb(0x15, 0x60, 0x1A),
    axis_z: Color32::from_rgb(0x00, 0x38, 0xA8),
    warning: Color32::from_rgb(0x6B, 0x45, 0x00),
    on_warning: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    error: Color32::from_rgb(0xA3, 0x00, 0x00),
    pin_flow: Color32::from_rgb(0x00, 0x00, 0x00),
    pin_number: Color32::from_rgb(0x15, 0x60, 0x1A),
    pin_vector: Color32::from_rgb(0x00, 0x38, 0xA8),
    pin_color: Color32::from_rgb(0x6B, 0x45, 0x00),
    pin_bool: Color32::from_rgb(0xA3, 0x00, 0x00),
    pin_any: Color32::from_rgb(0x5F, 0x2A, 0xA6),
    pin_object: Color32::from_rgb(0x00, 0x5E, 0x58),
    pin_text: Color32::from_rgb(0x8F, 0x1F, 0x5E),
    pin_int: Color32::from_rgb(0x3A, 0x52, 0x09),
    pin_component: Color32::from_rgb(0x85, 0x3A, 0x00),
    pin_motion: Color32::from_rgb(0x17, 0x42, 0x8A),
    pin_behaviour: Color32::from_rgb(0x5E, 0x47, 0x00),
    status_running: Color32::from_rgb(0x00, 0x38, 0xA8),
    status_succeeded: Color32::from_rgb(0x15, 0x60, 0x1A),
    status_failed: Color32::from_rgb(0xA3, 0x00, 0x00),
    folders: [
        Color32::from_rgb(0x7F, 0x56, 0x00), // Default
        Color32::from_rgb(0xA3, 0x1F, 0x1F), // Red
        Color32::from_rgb(0x9A, 0x40, 0x00), // Orange
        Color32::from_rgb(0x6B, 0x55, 0x00), // Yellow
        Color32::from_rgb(0x1C, 0x6B, 0x33), // Green
        Color32::from_rgb(0x00, 0x66, 0x5A), // Teal
        Color32::from_rgb(0x1F, 0x55, 0xA8), // Blue
        Color32::from_rgb(0x5E, 0x3A, 0xA6), // Purple
        Color32::from_rgb(0x96, 0x2B, 0x60), // Pink
        Color32::from_rgb(0x4E, 0x55, 0x63), // Grey
    ],
};

const EMBER: Tokens = Tokens {
    backdrop: Color32::from_rgb(0x17, 0x12, 0x0F),
    panel: Color32::from_rgb(0x1F, 0x19, 0x15),
    surface: Color32::from_rgb(0x28, 0x21, 0x1C),
    surface_hover: Color32::from_rgb(0x31, 0x29, 0x23),
    surface_active: Color32::from_rgb(0x3B, 0x32, 0x2B),
    stripe: Color32::from_rgb(0x25, 0x1F, 0x1A),
    divider: Color32::from_rgb(0x36, 0x2D, 0x26),
    guide: Color32::from_rgb(0x5C, 0x4E, 0x43),
    field: Color32::from_rgb(0x15, 0x11, 0x0E),
    field_hover: Color32::from_rgb(0x1D, 0x18, 0x14),
    control: Color32::from_rgb(0x39, 0x2F, 0x28),
    control_hover: Color32::from_rgb(0x44, 0x39, 0x30),
    control_active: Color32::from_rgb(0x50, 0x43, 0x39),
    focus: Color32::from_rgb(0xE9, 0xA8, 0x5C),
    text: Color32::from_rgb(0xF1, 0xE7, 0xDD),
    text_muted: Color32::from_rgb(0xC2, 0xB1, 0xA2),
    accent: Color32::from_rgb(0xA4, 0x52, 0x1C),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    axis_x: Color32::from_rgb(0xF4, 0x70, 0x67),
    axis_y: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    axis_z: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    warning: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    on_warning: Color32::from_rgb(0x17, 0x12, 0x0F),
    error: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_flow: Color32::from_rgb(0xF1, 0xE7, 0xDD),
    pin_number: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    pin_vector: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    pin_color: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    pin_bool: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_any: Color32::from_rgb(0xC4, 0x9B, 0xFF),
    pin_object: Color32::from_rgb(0x4F, 0xD1, 0xC5),
    pin_text: Color32::from_rgb(0xF2, 0x8F, 0xC6),
    pin_int: Color32::from_rgb(0xB5, 0xD9, 0x6A),
    pin_component: Color32::from_rgb(0xFF, 0xA8, 0x5C),
    pin_motion: Color32::from_rgb(0x9C, 0xC8, 0xFF),
    pin_behaviour: Color32::from_rgb(0xE6, 0xC8, 0x5A),
    status_running: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    status_succeeded: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    status_failed: Color32::from_rgb(0xFF, 0x7B, 0x72),
    folders: [
        Color32::from_rgb(0xD9, 0xA8, 0x66), // Default
        Color32::from_rgb(0xEF, 0x6E, 0x62), // Red
        Color32::from_rgb(0xF0, 0x91, 0x4A), // Orange
        Color32::from_rgb(0xE6, 0xC5, 0x48), // Yellow
        Color32::from_rgb(0x7C, 0xC0, 0x7A), // Green
        Color32::from_rgb(0x4F, 0xBF, 0xAE), // Teal
        Color32::from_rgb(0x6F, 0xA3, 0xE8), // Blue
        Color32::from_rgb(0xB0, 0x8D, 0xE8), // Purple
        Color32::from_rgb(0xE8, 0x83, 0xAE), // Pink
        Color32::from_rgb(0xA8, 0x9F, 0x96), // Grey
    ],
};

const TIDE: Tokens = Tokens {
    backdrop: Color32::from_rgb(0x0D, 0x15, 0x20),
    panel: Color32::from_rgb(0x13, 0x1E, 0x2C),
    surface: Color32::from_rgb(0x19, 0x27, 0x37),
    surface_hover: Color32::from_rgb(0x20, 0x30, 0x43),
    surface_active: Color32::from_rgb(0x29, 0x3B, 0x50),
    stripe: Color32::from_rgb(0x17, 0x24, 0x34),
    divider: Color32::from_rgb(0x21, 0x33, 0x47),
    guide: Color32::from_rgb(0x3F, 0x58, 0x73),
    field: Color32::from_rgb(0x0C, 0x14, 0x1E),
    field_hover: Color32::from_rgb(0x12, 0x1D, 0x2A),
    control: Color32::from_rgb(0x22, 0x36, 0x4D),
    control_hover: Color32::from_rgb(0x2A, 0x40, 0x5A),
    control_active: Color32::from_rgb(0x33, 0x4B, 0x68),
    focus: Color32::from_rgb(0x6F, 0xC6, 0xEC),
    text: Color32::from_rgb(0xE2, 0xEB, 0xF4),
    text_muted: Color32::from_rgb(0xA3, 0xB5, 0xC7),
    accent: Color32::from_rgb(0x24, 0x74, 0xB2),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    axis_x: Color32::from_rgb(0xF4, 0x70, 0x67),
    axis_y: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    axis_z: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    warning: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    on_warning: Color32::from_rgb(0x0D, 0x15, 0x20),
    error: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_flow: Color32::from_rgb(0xE2, 0xEB, 0xF4),
    pin_number: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    pin_vector: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    pin_color: Color32::from_rgb(0xE5, 0xB5, 0x4B),
    pin_bool: Color32::from_rgb(0xFF, 0x7B, 0x72),
    pin_any: Color32::from_rgb(0xC4, 0x9B, 0xFF),
    pin_object: Color32::from_rgb(0x4F, 0xD1, 0xC5),
    pin_text: Color32::from_rgb(0xF2, 0x8F, 0xC6),
    pin_int: Color32::from_rgb(0xB5, 0xD9, 0x6A),
    pin_component: Color32::from_rgb(0xFF, 0xA8, 0x5C),
    pin_motion: Color32::from_rgb(0x9C, 0xC8, 0xFF),
    pin_behaviour: Color32::from_rgb(0xE6, 0xC8, 0x5A),
    status_running: Color32::from_rgb(0x6C, 0xB6, 0xFF),
    status_succeeded: Color32::from_rgb(0x6B, 0xC4, 0x6D),
    status_failed: Color32::from_rgb(0xFF, 0x7B, 0x72),
    folders: [
        Color32::from_rgb(0xD8, 0xB2, 0x6A), // Default
        Color32::from_rgb(0xEF, 0x73, 0x73), // Red
        Color32::from_rgb(0xF0, 0x96, 0x57), // Orange
        Color32::from_rgb(0xE8, 0xCB, 0x45), // Yellow
        Color32::from_rgb(0x5F, 0xC4, 0x8A), // Green
        Color32::from_rgb(0x40, 0xC6, 0xC0), // Teal
        Color32::from_rgb(0x6A, 0xB0, 0xF5), // Blue
        Color32::from_rgb(0xAE, 0x95, 0xF2), // Purple
        Color32::from_rgb(0xEE, 0x86, 0xC0), // Pink
        Color32::from_rgb(0x9D, 0xAA, 0xBB), // Grey
    ],
};

const LINEN: Tokens = Tokens {
    backdrop: Color32::from_rgb(0xE6, 0xDE, 0xCF),
    panel: Color32::from_rgb(0xF5, 0xF0, 0xE6),
    surface: Color32::from_rgb(0xFB, 0xF8, 0xF2),
    surface_hover: Color32::from_rgb(0xEF, 0xE8, 0xDB),
    surface_active: Color32::from_rgb(0xE4, 0xDB, 0xCA),
    stripe: Color32::from_rgb(0xEE, 0xE7, 0xDA),
    divider: Color32::from_rgb(0xD8, 0xCD, 0xB9),
    guide: Color32::from_rgb(0xB4, 0xA6, 0x8D),
    field: Color32::from_rgb(0xEE, 0xE6, 0xD8),
    field_hover: Color32::from_rgb(0xE5, 0xDC, 0xCB),
    control: Color32::from_rgb(0xE4, 0xDA, 0xC7),
    control_hover: Color32::from_rgb(0xDA, 0xCE, 0xB9),
    control_active: Color32::from_rgb(0xCE, 0xC0, 0xA8),
    focus: Color32::from_rgb(0x7A, 0x4A, 0x16),
    text: Color32::from_rgb(0x2A, 0x20, 0x18),
    text_muted: Color32::from_rgb(0x5C, 0x50, 0x44),
    accent: Color32::from_rgb(0x8A, 0x48, 0x12),
    brand: Color32::from_rgb(0x7F, 0xAA, 0x8C),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    axis_x: Color32::from_rgb(0xC0, 0x36, 0x31),
    axis_y: Color32::from_rgb(0x2E, 0x7D, 0x32),
    axis_z: Color32::from_rgb(0x1F, 0x63, 0xC6),
    warning: Color32::from_rgb(0x9A, 0x67, 0x00),
    on_warning: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    error: Color32::from_rgb(0xC6, 0x28, 0x28),
    pin_flow: Color32::from_rgb(0x2A, 0x20, 0x18),
    pin_number: Color32::from_rgb(0x2E, 0x7D, 0x32),
    pin_vector: Color32::from_rgb(0x1F, 0x63, 0xC6),
    pin_color: Color32::from_rgb(0x9A, 0x67, 0x00),
    pin_bool: Color32::from_rgb(0xC6, 0x28, 0x28),
    pin_any: Color32::from_rgb(0x7B, 0x3F, 0xC4),
    pin_object: Color32::from_rgb(0x00, 0x79, 0x72),
    pin_text: Color32::from_rgb(0xB0, 0x2E, 0x78),
    pin_int: Color32::from_rgb(0x4F, 0x6B, 0x12),
    pin_component: Color32::from_rgb(0xA8, 0x4A, 0x00),
    pin_motion: Color32::from_rgb(0x1F, 0x55, 0xA8),
    pin_behaviour: Color32::from_rgb(0x7A, 0x5C, 0x00),
    status_running: Color32::from_rgb(0x1A, 0x56, 0xAD),
    status_succeeded: Color32::from_rgb(0x23, 0x6A, 0x28),
    status_failed: Color32::from_rgb(0xB0, 0x20, 0x20),
    folders: [
        Color32::from_rgb(0xA0, 0x70, 0x1A), // Default
        Color32::from_rgb(0xBF, 0x3A, 0x30), // Red
        Color32::from_rgb(0xB5, 0x56, 0x0F), // Orange
        Color32::from_rgb(0x85, 0x70, 0x00), // Yellow
        Color32::from_rgb(0x35, 0x7D, 0x3E), // Green
        Color32::from_rgb(0x0F, 0x7A, 0x6A), // Teal
        Color32::from_rgb(0x35, 0x67, 0xBC), // Blue
        Color32::from_rgb(0x75, 0x52, 0xB8), // Purple
        Color32::from_rgb(0xB0, 0x3C, 0x72), // Pink
        Color32::from_rgb(0x6E, 0x6A, 0x62), // Grey
    ],
};

/// Corner radius of buttons and fields: nearly square, so short controls read as controls and not
/// as rounded chips, and rows of them line up into a grid.
pub(crate) const RADIUS: u8 = 2;
/// Corner radius of cards and popups.
pub(crate) const CARD_RADIUS: u8 = 4;
/// Corner radius of inspector sections: small, so stacked sections stay compact.
pub(crate) const SECTION_RADIUS: u8 = 2;
/// Height of an inspector section's title row: the 24-point minimum target size.
pub(crate) const SECTION_TITLE: f32 = 24.0;
/// Space between inspector sections.
pub(crate) const SECTION_GAP: f32 = 3.0;
/// Height of rows and controls: the 24-point minimum target size, so more rows fit.
pub(crate) const ROW_HEIGHT: f32 = 24.0;
/// Row height in long lists (hierarchy, project files): denser than controls, so more rows fit.
pub(crate) const LIST_ROW: f32 = 20.0;
/// Width of the label column in the inspector.
pub(crate) const LABEL_WIDTH: f32 = 88.0;
/// Space between related controls.
pub(crate) const GAP: f32 = 4.0;

/// The dark and the light theme installed now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    pub dark: ThemeId,
    pub light: ThemeId,
}

impl Default for Installed {
    fn default() -> Self {
        Self { dark: ThemeId::Dark, light: ThemeId::Light }
    }
}

fn installed_id() -> egui::Id {
    egui::Id::unique("bayleaf installed themes")
}

/// The dark and the light theme the context draws with.
pub(crate) fn installed(ctx: &egui::Context) -> Installed {
    ctx.data(|d| d.get_temp(installed_id())).unwrap_or_default()
}

/// The tokens for the theme `ui` is drawn with.
pub(crate) fn tokens(ui: &egui::Ui) -> &'static Tokens {
    let themes = installed(ui.ctx());
    if ui.visuals().dark_mode { themes.dark.tokens() } else { themes.light.tokens() }
}

/// The tokens for the context's current theme, outside any `Ui`.
pub(crate) fn tokens_for(ctx: &egui::Context) -> &'static Tokens {
    let themes = installed(ctx);
    if ctx.theme() == Theme::Dark { themes.dark.tokens() } else { themes.light.tokens() }
}

/// Installs the standard themes and follows the system's light or dark setting (until the person's
/// personalization chooses otherwise).
pub(crate) fn install(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Installed>(installed_id()));
    select(ctx, ThemeId::Dark, ThemeId::Light);
    ctx.set_theme(ThemePreference::System);
}

/// Makes `dark` the theme drawn when the context is dark and `light` when it is light. A theme of
/// the other kind is replaced by the standard one of the right kind. Styles are only rebuilt when
/// the choice changes.
pub(crate) fn select(ctx: &egui::Context, dark: ThemeId, light: ThemeId) {
    let wanted = Installed { dark: if dark.is_dark() { dark } else { ThemeId::Dark }, light: if light.is_dark() { ThemeId::Light } else { light } };
    if ctx.data(|d| d.get_temp::<Installed>(installed_id())) == Some(wanted) {
        return;
    }
    ctx.set_style_of(Theme::Dark, style(wanted.dark));
    ctx.set_style_of(Theme::Light, style(wanted.light));
    ctx.data_mut(|d| d.insert_temp(installed_id(), wanted));
}

/// Spacing for dense lists: rows touch (so stripes join) and buttons have little padding.
pub(crate) fn dense(ui: &mut egui::Ui) {
    let s = ui.spacing_mut();
    s.item_spacing.y = 0.0;
    s.button_padding = Vec2::new(6.0, 1.0);
    s.interact_size.y = LIST_ROW;
    // Small corners suit thin rows.
    let w = &mut ui.visuals_mut().widgets;
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = CornerRadius::same(RADIUS);
    }
}

/// A small flat tag beside a title or in the status bar ("Modified"): a square-cornered fill that
/// reads as a label, not as a button.
pub(crate) fn tag(ui: &mut egui::Ui, text: &str, fill: Color32, color: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(5, 0))
        .show(ui, |ui| ui.label(egui::RichText::new(crate::i18n::tl(text)).small().color(color)))
        .response
}

/// Paints zebra stripes behind `rows` into a shape slot reserved before the rows were drawn, unless
/// the personalization has them off.
pub(crate) fn stripes(ui: &egui::Ui, slot: egui::layers::ShapeIdx, rows: impl Iterator<Item = egui::Rect>, x: egui::Rangef) {
    stripes_from(ui, slot, 0, rows, x);
}

/// As [`stripes`], for rows counted from `first`: a list that draws only the rows in view keeps
/// each row's stripe as it scrolls.
pub(crate) fn stripes_from(ui: &egui::Ui, slot: egui::layers::ShapeIdx, first: usize, rows: impl Iterator<Item = egui::Rect>, x: egui::Rangef) {
    if !crate::personalization::current(ui.ctx()).stripes {
        return;
    }
    let t = tokens(ui);
    let shapes: Vec<egui::Shape> = rows
        .enumerate()
        .filter(|(i, _)| (first + i) % 2 == 1)
        .map(|(_, r)| egui::Shape::rect_filled(egui::Rect::from_x_y_ranges(x, r.y_range()), 0.0, t.stripe))
        .collect();
    ui.painter().set(slot, egui::Shape::Vec(shapes));
}

/// An inspector section: one component's fields under a title row. Tight margins and a small radius,
/// so a collapsed section is little more than its title.
pub(crate) fn section(t: &Tokens) -> egui::Frame {
    egui::Frame::new().fill(t.surface).corner_radius(SECTION_RADIUS).inner_margin(Margin { left: 6, right: 6, top: 0, bottom: 0 })
}

/// A group of settings under a heading, through the Craft apps' shared section
/// (`craft_ui::layout::Section`), framed like an inspector section. It fills the width.
pub(crate) fn headed<'a>(t: &Tokens, heading: &'a str) -> Headed<'a> {
    Headed { frame: section(t), heading: crate::i18n::tl(heading), about: None }
}

/// A section from [`headed`], with an optional "i" after its heading.
pub(crate) struct Headed<'a> {
    frame: egui::Frame,
    heading: &'a str,
    about: Option<String>,
}

impl Headed<'_> {
    /// An explanation of the section (already translated), behind an "i" after its heading.
    pub(crate) fn about(mut self, text: impl Into<String>) -> Self {
        self.about = Some(text.into());
        self
    }

    pub(crate) fn show<R>(self, ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
        let section = craft_ui::layout::Section::new(self.frame);
        let Some(about) = self.about else {
            return section.heading(egui::RichText::new(self.heading).strong()).show(ui, add_contents);
        };
        section.show(ui, |ui| {
            ui.horizontal(|ui| {
                let label = ui.label(egui::RichText::new(self.heading).strong());
                label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, ui.is_enabled(), self.heading));
                crate::hint::info(ui, self.heading, &about);
            });
            add_contents(ui)
        })
    }
}

fn style(theme: ThemeId) -> egui::Style {
    let t = theme.tokens();
    let mut style = egui::Style::default();
    let mut v = if theme.is_dark() { egui::Visuals::dark() } else { egui::Visuals::light() };

    // Text takes the widgets' foreground (`t.text`, set below) rather than an override, so a
    // selected button's text takes the selection's: `on_accent` on the accent fill.
    v.weak_text_color = Some(t.text_muted);
    v.panel_fill = t.panel;
    v.window_fill = t.surface;
    v.window_stroke = Stroke::new(1.0, t.divider);
    v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
    v.menu_corner_radius = CornerRadius::same(CARD_RADIUS);
    v.extreme_bg_color = t.field;
    v.text_edit_bg_color = Some(t.field);
    v.faint_bg_color = t.surface_hover;
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.error;
    v.selection.bg_fill = t.accent;
    v.selection.stroke = Stroke::new(1.5, t.on_accent);
    v.striped = false;
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    // Fills for each widget state, through the Craft apps' shared palette mechanism.
    let palette = craft_ui::theme::WidgetPalette {
        noninteractive: t.panel,
        inactive: t.control,
        hovered: t.control_hover,
        active: t.control_active,
        open: t.control_active,
    };
    palette.apply_to(w, CornerRadius::same(RADIUS), Stroke::new(1.5, t.text));
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    // Controls are told apart by fill, not outline. The only outline is the focus ring.
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.bg_stroke = Stroke::NONE;
        state.expansion = 0.0;
    }
    // The high contrast themes outline controls too, so a control's edge shows without its fill.
    if theme.high_contrast() {
        for state in [&mut w.inactive, &mut w.hovered, &mut w.open] {
            state.bg_stroke = Stroke::new(1.0, t.guide);
        }
    }
    // egui draws focused widgets with the active style, so this is the keyboard focus ring.
    w.active.bg_stroke = Stroke::new(1.5, t.focus);
    style.visuals = v;

    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(6.0, GAP);
    s.button_padding = Vec2::new(8.0, 2.0);
    s.interact_size = Vec2::new(40.0, ROW_HEIGHT);
    s.window_margin = Margin::same(8);
    s.menu_margin = Margin::same(4);
    s.indent = 14.0;
    s.icon_width = 14.0;
    s.icon_spacing = 6.0;
    s.combo_height = 240.0;

    style.text_styles = [
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    style
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{ThemeId, Tokens};
    use egui::Color32;

    fn luminance(c: Color32) -> f64 {
        let channel = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    pub(crate) fn contrast(a: Color32, b: Color32) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    fn check(name: &str, t: &Tokens) {
        let text_pairs = [
            ("text on panel", t.text, t.panel),
            ("text on surface", t.text, t.surface),
            ("text on hover", t.text, t.surface_hover),
            ("muted on hover", t.text_muted, t.surface_hover),
            // The dock's tabs not in front.
            ("muted on backdrop", t.text_muted, t.backdrop),
            ("text on stripe", t.text, t.stripe),
            ("muted on stripe", t.text_muted, t.stripe),
            ("text on active", t.text, t.surface_active),
            ("text on field", t.text, t.field),
            ("text on control", t.text, t.control),
            ("text on hovered control", t.text, t.control_hover),
            ("text on pressed control", t.text, t.control_active),
            ("muted on field", t.text_muted, t.field),
            ("muted on panel", t.text_muted, t.panel),
            ("muted on surface", t.text_muted, t.surface),
            ("on-accent on accent", t.on_accent, t.accent),
            ("x axis on surface", t.axis_x, t.surface),
            ("y axis on surface", t.axis_y, t.surface),
            ("z axis on surface", t.axis_z, t.surface),
            ("error on panel", t.error, t.panel),
            ("running on backdrop", t.status_running, t.backdrop),
            ("succeeded on backdrop", t.status_succeeded, t.backdrop),
            ("failed on backdrop", t.status_failed, t.backdrop),
            ("running on panel", t.status_running, t.panel),
            ("succeeded on panel", t.status_succeeded, t.panel),
            ("failed on panel", t.status_failed, t.panel),
        ];
        let pins = [
            ("flow", t.pin_flow),
            ("number", t.pin_number),
            ("vector", t.pin_vector),
            ("color", t.pin_color),
            ("bool", t.pin_bool),
            ("any", t.pin_any),
            ("object", t.pin_object),
            ("text", t.pin_text),
            ("whole", t.pin_int),
            ("component", t.pin_component),
            ("motion", t.pin_motion),
            ("behaviour", t.pin_behaviour),
        ];
        for (pin, color) in pins {
            // Pins sit on node cards; links run over the canvas backdrop.
            for (bg_name, bg) in [("surface", t.surface), ("backdrop", t.backdrop)] {
                assert!(contrast(color, bg) >= 3.0, "{name}: {pin} pin on {bg_name} is {:.2}:1", contrast(color, bg));
            }
        }
        assert!(contrast(t.on_warning, t.warning) >= 4.5, "{name}: the ! on a warning badge");
        for (what, fg, bg) in text_pairs {
            assert!(contrast(fg, bg) >= 4.5, "{name}: {what} is {:.2}:1", contrast(fg, bg));
        }
        for (what, fg, bg) in [
            ("focus ring on panel", t.focus, t.panel),
            ("focus ring on surface", t.focus, t.surface),
            ("focus ring on field", t.focus, t.field),
            ("focus ring on pressed control", t.focus, t.control_active),
            ("accent on panel", t.accent, t.panel),
            ("warning badge on surface", t.warning, t.surface),
            ("warning badge on panel", t.warning, t.panel),
        ] {
            assert!(contrast(fg, bg) >= 3.0, "{name}: {what} is {:.2}:1", contrast(fg, bg));
        }
    }

    #[test]
    fn every_theme_meets_wcag_contrast() {
        for id in ThemeId::ALL {
            check(id.name(), id.tokens());
        }
    }

    #[test]
    fn the_high_contrast_themes_have_stronger_text_and_outlined_controls() {
        let strong: Vec<ThemeId> = ThemeId::ALL.into_iter().filter(|id| id.high_contrast()).collect();
        assert!(strong.iter().any(|id| id.is_dark()) && strong.iter().any(|id| !id.is_dark()), "a dark and a light one");
        for id in strong {
            let t = id.tokens();
            for (what, fg) in [("text", t.text), ("muted text", t.text_muted)] {
                for (on, bg) in [("panel", t.panel), ("surface", t.surface), ("field", t.field), ("stripe", t.stripe), ("pressed control", t.control_active)] {
                    assert!(contrast(fg, bg) >= 7.0, "{}: {what} on {on} is {:.2}:1", id.name(), contrast(fg, bg));
                }
            }
            // Control outlines are drawn in the guide colour.
            for (on, bg) in [("panel", t.panel), ("surface", t.surface), ("control", t.control), ("hovered control", t.control_hover)] {
                assert!(contrast(t.guide, bg) >= 3.0, "{}: control outline on {on} is {:.2}:1", id.name(), contrast(t.guide, bg));
            }
        }
    }

    #[test]
    fn each_theme_is_as_dark_or_light_as_it_says_and_is_kept_by_its_own_key() {
        for id in ThemeId::ALL {
            let t = id.tokens();
            assert_eq!(luminance(t.panel) < luminance(t.text), id.is_dark(), "{}: panels darker than text", id.name());
            assert_eq!(ThemeId::from_key(id.key()), Some(id));
        }
        assert!(ThemeId::ALL.iter().any(|id| id.is_dark()) && ThemeId::ALL.iter().any(|id| !id.is_dark()));
    }

    #[test]
    fn a_theme_of_the_wrong_kind_is_replaced_by_the_standard_one_of_that_kind() {
        let ctx = egui::Context::default();
        super::select(&ctx, ThemeId::Linen, ThemeId::Ink);
        assert_eq!(super::installed(&ctx), super::Installed { dark: ThemeId::Dark, light: ThemeId::Light });
        assert!(ctx.style_of(egui::Theme::Dark).visuals.dark_mode && !ctx.style_of(egui::Theme::Light).visuals.dark_mode);
    }
}

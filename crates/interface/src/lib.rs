//! L2: game interfaces. A layout file (`.bui`) holds nested elements: panels, rows and columns,
//! text, images, buttons, toggles, sliders, text fields, lists and progress bars, and on-screen
//! controls for touch screens (virtual sticks and on-screen buttons). A style file
//! (`.bstyle`) holds rules that pick elements by kind, class or name and set their look. Styles
//! cascade in one plain order (the kind's defaults, kind rules, class rules, name rules, then the
//! element's own), with no selectors beyond that, and every length has its unit written out.
//! [`layout`] places the elements on a screen with flexible boxes only.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

mod layout;
mod style;

pub use layout::{Placed, Rect, STICK_DEAD_ZONE, TextMeasure, layout, mirror, mirror_slices, nine_slices, stick_value};
pub use style::{
    Align, Color, Direction, Justify, Length, MAX_COLUMNS, MAX_LAYER, PROPERTIES, Rule, STYLE_EXTENSION, STYLE_FORMAT, Style, StyleSheet, TextAlign,
    check_property,
};

pub const LAYOUT_FORMAT: &str = "bayleaf.interface";
pub const LAYOUT_EXTENSION: &str = "bui";
/// Version 2 lets a part change the text of named elements inside it (`texts`); version 3 adds the
/// `slices` style property (images cut in nine), and a file using it is written as version 3;
/// version 4 adds on-screen controls (`stick`, `screenButton`, and when they show, `shown`), and a
/// file holding one is written as version 4; version 5 adds choosing a font (`fontFamily`,
/// `fontWeight`, `italic`), and a file that chooses one is written as version 5; version 6 adds
/// `mirrorInRtl`, and a file that sets it is written as version 6; version 7 lets an image element
/// show a Camera Picture (`image` naming a `.bpicture`), and a file with one is written as version 7;
/// version 8 adds arranging children past one line (`wrap`, `columns`, `lineGap`), overlays
/// (`position`, `anchor`, `offset`), a draw order (`layer`) and `aspectRatio`, and a file setting
/// one is written as version 8.
pub const VERSION: u32 = 8;
/// The first version with the `slices` style property.
pub(crate) const SLICES_VERSION: u32 = 3;
/// The first version with on-screen controls.
pub(crate) const SCREEN_CONTROLS_VERSION: u32 = 4;
/// The first version with the font style properties.
pub(crate) const FONTS_VERSION: u32 = 5;
/// The first version with the `mirrorInRtl` style property.
pub(crate) const MIRROR_VERSION: u32 = 6;
/// The first version whose images may be Camera Pictures.
pub(crate) const PICTURE_VERSION: u32 = 7;
/// The first version with wrapping, grids, overlays, layers and aspect ratios.
pub(crate) const ARRANGEMENT_VERSION: u32 = 8;
/// The file extension of Camera Pictures (`bayleaf_assets::picture`), which an image element may show.
pub const PICTURE_EXTENSION: &str = "bpicture";
/// Most elements in one layout.
pub const MAX_ELEMENTS: usize = 4096;
/// Deepest nesting.
pub const MAX_DEPTH: usize = 32;
/// Longest text in an element, in bytes.
pub const MAX_TEXT: usize = 4096;
/// Longest element name, in bytes.
pub const MAX_NAME: usize = 48;

/// What an element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A box holding others, laid out as a column unless its style says otherwise.
    Panel,
    /// Children side by side.
    Row,
    /// Children one under another.
    Column,
    Text,
    Image,
    Button,
    /// On or off (`value` 1 or 0), with its text beside it.
    Toggle,
    /// A number from `min` to `max`.
    Slider,
    /// Text the player types.
    TextField,
    /// A column of entries that scrolls when it is taller than its box.
    List,
    /// A bar filled by `value`, 0 to 1.
    Progress,
    /// Another layout file (`layout`) put in its place: a part made once and used in bigger
    /// interfaces, such as a character menu inside the main display.
    Part,
    /// A virtual stick for touch screens: a finger (or the mouse, or the arrow keys while it has
    /// the focus) leans it, -1 to 1 each way, read by `screen:` bindings of the Input Map.
    Stick,
    /// An on-screen button for touch screens, held while a finger is on it, read by `screen:`
    /// bindings of the Input Map.
    ScreenButton,
}

/// When an on-screen control shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shown {
    /// Only on a touch device (one a finger touched, or the system says has a touch screen).
    #[default]
    Touch,
    /// Always, also with a mouse and keyboard.
    Always,
}

impl Shown {
    fn is_touch(&self) -> bool {
        *self == Shown::Touch
    }
}

impl Kind {
    pub const ALL: [Kind; 14] = [
        Kind::Panel,
        Kind::Row,
        Kind::Column,
        Kind::Text,
        Kind::Image,
        Kind::Button,
        Kind::Toggle,
        Kind::Slider,
        Kind::TextField,
        Kind::List,
        Kind::Progress,
        Kind::Part,
        Kind::Stick,
        Kind::ScreenButton,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Panel => "panel",
            Kind::Row => "row",
            Kind::Column => "column",
            Kind::Text => "text",
            Kind::Image => "image",
            Kind::Button => "button",
            Kind::Toggle => "toggle",
            Kind::Slider => "slider",
            Kind::TextField => "textField",
            Kind::List => "list",
            Kind::Progress => "progress",
            Kind::Part => "part",
            Kind::Stick => "stick",
            Kind::ScreenButton => "screenButton",
        }
    }

    /// Whether it is an on-screen control, for touch screens.
    pub fn is_on_screen(self) -> bool {
        matches!(self, Kind::Stick | Kind::ScreenButton)
    }

    /// Whether the kind holds other elements.
    pub fn holds_children(self) -> bool {
        matches!(self, Kind::Panel | Kind::Row | Kind::Column | Kind::List)
    }

    /// Whether the player can press, change or type into it (and so move focus to it).
    pub fn is_control(self) -> bool {
        matches!(self, Kind::Button | Kind::Toggle | Kind::Slider | Kind::TextField | Kind::Stick | Kind::ScreenButton)
    }
}

/// One element of a layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Element {
    pub kind: Kind,
    /// How scripts and name rules find it; unique in the layout when set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Class rules that apply to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// What text, a button, a toggle or a text field shows.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// An image file (PNG or JPEG), relative to the project folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// The message the object's scripts get when the player clicks this element (any kind: a
    /// panel, an image, a text...), such as `openInventory`; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub on_click: String,
    /// A part's layout file (`.bui`), relative to the project folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layout: String,
    /// A toggle's state (0 or 1), a slider's number, a progress bar's fill (0 to 1), how far a
    /// list is scrolled (points).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub value: f64,
    /// A slider's range.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min: f64,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub max: f64,
    /// Shows a game state value instead of `value` or `text`, with no script: `game:score`, or
    /// `player:health` for the first player; or `text:<key>`, a game text in the player's language
    /// instead of `text`, and `text:<key>#<value name>` a counted text whose form the game value's
    /// number picks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bind: String,
    /// Its own style, applied last: property name to value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "style::loose_map")]
    pub style: BTreeMap<String, String>,
    /// On a part: the text shown by named elements inside it, by their name in the part, instead
    /// of the part's own (a character card's name, say, different where each card is used).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// When an on-screen control shows: on touch devices (the default) or always.
    #[serde(default, skip_serializing_if = "Shown::is_touch")]
    pub shown: Shown,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Element>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

impl Element {
    /// Whether its image is a Camera Picture (a `.bpicture`), drawn by a camera, not read from a file.
    pub fn shows_picture(&self) -> bool {
        self.image.to_ascii_lowercase().ends_with(&format!(".{PICTURE_EXTENSION}"))
    }

    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            name: String::new(),
            classes: Vec::new(),
            text: String::new(),
            image: String::new(),
            layout: String::new(),
            on_click: String::new(),
            value: 0.0,
            min: 0.0,
            max: 1.0,
            bind: String::new(),
            style: BTreeMap::new(),
            texts: BTreeMap::new(),
            shown: Shown::Touch,
            children: Vec::new(),
        }
    }

    /// Every element in this one's tree, this one first, depth first.
    pub fn walk(&self) -> Vec<&Element> {
        let mut out = Vec::new();
        let mut pending = vec![self];
        while let Some(element) = pending.pop() {
            out.push(element);
            pending.extend(element.children.iter().rev());
        }
        out
    }
}

/// A layout file: the element tree and the style files it uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layout {
    pub format: String,
    pub version: u32,
    /// Style files (`.bstyle`), relative to the project folder, applied in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    pub root: Element,
}

impl Layout {
    /// A new layout: a full-screen panel with a title and a button.
    pub fn starter() -> Self {
        let mut root = Element::new(Kind::Panel);
        root.name = "Screen".to_owned();
        root.style.insert("width".to_owned(), "100%".to_owned());
        root.style.insert("height".to_owned(), "100%".to_owned());
        root.style.insert("alignItems".to_owned(), "center".to_owned());
        root.style.insert("justify".to_owned(), "center".to_owned());
        root.style.insert("gap".to_owned(), "16px".to_owned());
        let mut title = Element::new(Kind::Text);
        title.name = "Title".to_owned();
        title.text = "My Game".to_owned();
        title.style.insert("fontSize".to_owned(), "40px".to_owned());
        let mut start = Element::new(Kind::Button);
        start.name = "Start".to_owned();
        start.text = "Start".to_owned();
        root.children = vec![title, start];
        Self { format: LAYOUT_FORMAT.to_owned(), version: VERSION, styles: Vec::new(), root }
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let layout: Self = serde_json::from_str(text).map_err(|e| format!("not an interface layout: {e}"))?;
        layout.validate()?;
        Ok(layout)
    }

    /// The file's text; a layout whose elements use `slices` is written as at least version 3, one
    /// holding an on-screen control as at least version 4, one whose elements choose a font as
    /// at least version 5, one whose elements set `mirrorInRtl` as at least version 6, one with
    /// an image showing a Camera Picture as at least version 7, and one whose elements wrap, lay a
    /// grid, lie over their parent, set a layer or an aspect ratio as version 8, so an editor that
    /// cannot read them says the file is newer.
    pub fn to_text(&self) -> String {
        let elements = self.root.walk();
        let needed = if elements.iter().any(|e| e.style.keys().any(|p| style::is_arrangement_property(p))) {
            ARRANGEMENT_VERSION
        } else if elements.iter().any(|e| e.shows_picture()) {
            PICTURE_VERSION
        } else if elements.iter().any(|e| e.style.contains_key(style::MIRROR_PROPERTY)) {
            MIRROR_VERSION
        } else if elements.iter().any(|e| e.style.keys().any(|p| style::is_font_property(p))) {
            FONTS_VERSION
        } else if elements.iter().any(|e| e.kind.is_on_screen()) {
            SCREEN_CONTROLS_VERSION
        } else if elements.iter().any(|e| e.style.contains_key("slices")) {
            SLICES_VERSION
        } else {
            0
        };
        let written = if self.version < needed { &Self { version: needed, ..self.clone() } } else { self };
        let mut text = serde_json::to_string_pretty(written).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let size = bayleaf_core::files::len(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if size > 4 << 20 {
            return Err(format!("{} is larger than 4 MiB", path.display()));
        }
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Checks the format, the tree's size and depth, names, kinds that hold children, values and
    /// every inline style.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != LAYOUT_FORMAT {
            return Err(format!("the format is {:?}, not {LAYOUT_FORMAT:?}", self.format));
        }
        if self.version > VERSION {
            return Err(format!("layout version {} is newer than this engine reads ({VERSION})", self.version));
        }
        for style in &self.styles {
            if !style.to_ascii_lowercase().ends_with(&format!(".{STYLE_EXTENSION}")) || style.len() > 512 {
                return Err(format!("{style:?} is not a .{STYLE_EXTENSION} file"));
            }
        }
        let mut count = 0;
        let mut names = std::collections::HashSet::new();
        let mut pending = vec![(&self.root, 1usize)];
        while let Some((element, depth)) = pending.pop() {
            count += 1;
            if count > MAX_ELEMENTS {
                return Err(format!("a layout holds at most {MAX_ELEMENTS} elements"));
            }
            if depth > MAX_DEPTH {
                return Err(format!("elements nest at most {MAX_DEPTH} deep"));
            }
            check_element(element)?;
            if !element.name.is_empty() && !names.insert(element.name.as_str()) {
                return Err(format!("two elements are named {:?}; a name is used once", element.name));
            }
            pending.extend(element.children.iter().map(|c| (c, depth + 1)));
        }
        Ok(())
    }

    /// The element named `name`.
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.root.walk().into_iter().find(|e| e.name == name)
    }

    /// The element at `at`: child indices from the root (empty for the root itself).
    pub fn element_at(&self, at: &[usize]) -> Option<&Element> {
        at.iter().try_fold(&self.root, |element, i| element.children.get(*i))
    }

    pub fn element_at_mut(&mut self, at: &[usize]) -> Option<&mut Element> {
        at.iter().try_fold(&mut self.root, |element, i| element.children.get_mut(*i))
    }
}

fn check_element(element: &Element) -> Result<(), String> {
    let what = if element.name.is_empty() { element.kind.name().to_owned() } else { format!("{} {:?}", element.kind.name(), element.name) };
    if !element.children.is_empty() && !element.kind.holds_children() {
        return Err(format!("{what} holds other elements; only panels, rows, columns and lists do"));
    }
    // Short enough that `pressed:<name>` fits in a message name.
    if element.name.len() > MAX_NAME || element.name.chars().any(char::is_control) || element.name.contains(':') {
        return Err(format!("{what}: a name has at most {MAX_NAME} bytes, and no control characters or colons"));
    }
    if element.text.len() > MAX_TEXT {
        return Err(format!("{what}: text is at most {MAX_TEXT} bytes"));
    }
    if !element.texts.is_empty() && element.kind != Kind::Part {
        return Err(format!("{what}: only a part changes the texts inside it"));
    }
    if !element.shown.is_touch() && !element.kind.is_on_screen() {
        return Err(format!("{what}: only a stick or an on-screen button says when it shows"));
    }
    if element.texts.len() > 256 || element.texts.iter().any(|(name, text)| name.is_empty() || name.len() > MAX_PART_NAME || text.len() > MAX_TEXT) {
        return Err(format!("{what}: texts holds at most 256 names, each of an element inside the part, and texts of at most {MAX_TEXT} bytes"));
    }
    if element.classes.len() > 16 || element.classes.iter().any(|c| c.is_empty() || c.len() > 64 || c.contains(char::is_whitespace)) {
        return Err(format!("{what}: at most 16 classes, each 1 to 64 characters without spaces"));
    }
    if element.on_click.len() > 64 || element.on_click.chars().any(char::is_control) {
        return Err(format!("{what}: onClick is a message name of at most 64 bytes, without control characters"));
    }
    match (element.kind, element.layout.is_empty()) {
        (Kind::Part, true) => return Err(format!("{what}: a part names its layout file (.bui)")),
        (Kind::Part, false) if element.layout.len() > 512 || !element.layout.to_ascii_lowercase().ends_with(&format!(".{LAYOUT_EXTENSION}")) => {
            return Err(format!("{what}: layout must be the path of a .{LAYOUT_EXTENSION} file"));
        }
        (Kind::Part, false) | (_, true) => {}
        (_, false) => return Err(format!("{what}: only a part names a layout file")),
    }
    if !element.image.is_empty() {
        let lower = element.image.to_ascii_lowercase();
        let picture = lower.ends_with(&format!(".{PICTURE_EXTENSION}"));
        if element.image.len() > 512 || !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || picture) {
            return Err(format!("{what}: image must be the path of a .png or .jpg file, or of a Camera Picture (.{PICTURE_EXTENSION})"));
        }
    }
    if !(element.value.is_finite() && element.min.is_finite() && element.max.is_finite()) || element.min > element.max {
        return Err(format!("{what}: value, min and max are finite numbers, min at most max"));
    }
    if !element.bind.is_empty() && bind_target(&element.bind).is_none() {
        return Err(format!("{what}: bind is game:<name>, player:<name>, text:<key>, text:<key>#<value name> or {LANGUAGE_MENU}, not {:?}", element.bind));
    }
    if element.bind == LANGUAGE_MENU && !element.kind.holds_children() {
        return Err(format!("{what}: the language menu ({LANGUAGE_MENU}) is a panel, row, column or list, which holds its buttons"));
    }
    for (property, value) in &element.style {
        style::check_property(property, value).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}

/// Most parts nested inside one another.
pub const MAX_PART_DEPTH: usize = 8;

/// A layout with every part put in its place, and the files that took.
#[derive(Clone, Debug, PartialEq)]
pub struct Expanded {
    pub root: Element,
    /// The style files the parts' layouts name, after the layout's own, each once.
    pub styles: Vec<String>,
    /// The parts' layout files, each once.
    pub parts: Vec<String>,
}

/// Puts each part of `layout` in its place: the part's layout root, named as the part element
/// (and its classes and own style added, so the bigger layout sizes and places it), with every
/// named element inside it named `<part>/<element>`, so the same part can be used twice. `load`
/// reads a part's layout file. A part that names itself, a missing file or a name grown too long
/// for a message (`pressed:<name>`) is an error.
pub fn expand(layout: &Layout, load: &mut dyn FnMut(&str) -> Result<Layout, String>) -> Result<Expanded, String> {
    let mut out = Expanded { root: layout.root.clone(), styles: layout.styles.clone(), parts: Vec::new() };
    let mut root = std::mem::replace(&mut out.root, Element::new(Kind::Panel));
    expand_in(&mut root, load, &mut out, &mut Vec::new())?;
    out.root = root;
    if out.root.walk().len() > MAX_ELEMENTS {
        return Err(format!("with its parts, the layout holds more than {MAX_ELEMENTS} elements"));
    }
    Ok(out)
}

/// Longest name of an element inside a part, so `pressed:<name>` stays a message name.
pub const MAX_PART_NAME: usize = 56;

fn expand_in(element: &mut Element, load: &mut dyn FnMut(&str) -> Result<Layout, String>, out: &mut Expanded, open: &mut Vec<String>) -> Result<(), String> {
    if element.kind == Kind::Part {
        if open.contains(&element.layout) || open.len() >= MAX_PART_DEPTH {
            return Err(format!("the part {} is inside itself, or parts nest more than {MAX_PART_DEPTH} deep", element.layout));
        }
        let part = load(&element.layout).map_err(|e| format!("part {}: {e}", element.layout))?;
        for style in &part.styles {
            if !out.styles.contains(style) {
                out.styles.push(style.clone());
            }
        }
        if !out.parts.contains(&element.layout) {
            out.parts.push(element.layout.clone());
        }
        let mut root = part.root;
        open.push(element.layout.clone());
        expand_in(&mut root, load, out, open)?;
        open.pop();
        // Texts changed where the part is used, by the names inside it.
        for (name, text) in &element.texts {
            let mut found = false;
            let mut pending: Vec<&mut Element> = vec![&mut root];
            while let Some(inner) = pending.pop() {
                if inner.name == *name {
                    inner.text.clone_from(text);
                    found = true;
                }
                pending.extend(inner.children.iter_mut());
            }
            if !found {
                return Err(format!("part {}: no element inside it is named {name:?}, so its text cannot change", element.layout));
            }
        }
        if !element.name.is_empty() {
            let prefix = element.name.clone();
            for child in &mut root.children {
                let mut pending = vec![child];
                while let Some(inner) = pending.pop() {
                    if !inner.name.is_empty() {
                        inner.name = format!("{prefix}/{}", inner.name);
                        if inner.name.len() > MAX_PART_NAME {
                            return Err(format!("{} is too long a name inside a part (at most {MAX_PART_NAME} bytes)", inner.name));
                        }
                    }
                    pending.extend(inner.children.iter_mut());
                }
            }
            root.name = prefix;
        }
        root.classes.extend(element.classes.iter().cloned());
        root.style.extend(element.style.iter().map(|(k, v)| (k.clone(), v.clone())));
        *element = root;
        return Ok(());
    }
    for child in &mut element.children {
        expand_in(child, load, out, open)?;
    }
    Ok(())
}

/// Whether a placed element takes the pointer: its style's `pointer`, else by default controls,
/// elements with On Click and boxes with a background (text, images and empty boxes let it
/// through, so a display's layout never stops the game).
pub fn blocks_pointer(element: &Element, style: &Style) -> bool {
    style.pointer.unwrap_or_else(|| element.kind.is_control() || !element.on_click.is_empty() || style.background.0[3] > 0)
}

/// Where a bound value comes from: the game's state, the first player's, or the game's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindScope {
    Game,
    Player,
    /// A key of the game's text tables (`text:menu.start`): the element shows that text in the
    /// player's language; a counted text with the game value that counts it
    /// (`text:apples#apples`) shows the form the language uses for that many.
    Text,
    /// The game's language menu (`language:menu`), on an element that holds others: while the game
    /// plays it holds a button for each of the project's languages, named in that language, and
    /// pressing one plays in that language.
    LanguageMenu,
}

/// What binds an element to the game's language menu.
pub const LANGUAGE_MENU: &str = "language:menu";

/// The On Click message of the language menu's button for language `code`; pressing it plays in
/// that language.
pub const LANGUAGE_MESSAGE: &str = "language:";

/// Longest game text key, in bytes, as text tables allow.
const MAX_TEXT_KEY: usize = 128;
/// Longest game value name, in bytes.
const MAX_VALUE_NAME: usize = 64;
/// What parts a counted text's key from the game value that counts it: `text:apples#apples`.
pub const COUNT_MARK: char = '#';

/// A `bind` text read: its scope and the value's name (or the text's key, with the value that
/// counts it for a counted text: see [`text_bind`]).
pub fn bind_target(bind: &str) -> Option<(BindScope, &str)> {
    if bind == LANGUAGE_MENU {
        return Some((BindScope::LanguageMenu, "menu"));
    }
    let (scope, name) = bind.split_once(':')?;
    let fits = |name: &str, longest: usize| !name.is_empty() && name.len() <= longest && !name.chars().any(char::is_control);
    let scope = match scope {
        "game" => BindScope::Game,
        "player" => BindScope::Player,
        "text" => BindScope::Text,
        _ => return None,
    };
    let fine = if scope == BindScope::Text {
        let (key, count) = text_bind(name);
        fits(key, MAX_TEXT_KEY) && count.is_none_or(|value| fits(value, MAX_VALUE_NAME) && !value.contains(COUNT_MARK))
    } else {
        fits(name, MAX_VALUE_NAME)
    };
    fine.then_some((scope, name))
}

/// What a `text:` bind names after its colon: the game text's key, and for a counted text
/// (`apples#apples`) the game value whose number picks the text's form and fills its `{count}`.
pub fn text_bind(name: &str) -> (&str, Option<&str>) {
    match name.split_once(COUNT_MARK) {
        Some((key, value)) => (key, Some(value)),
        None => (name, None),
    }
}

#[cfg(test)]
mod tests;

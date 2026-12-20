//! Data files (`.bdata`) and their shapes (`.bshape`): plain data that scripts and scenes share
//! instead of copying the same values into every object, such as an enemy type's settings, a
//! weapon's numbers or a level's list of waves.
//!
//! A shape declares fields, each with a name, a type (the script property types, lists and maps of
//! them, and paths of prefabs, sounds, materials and other data files) and a default, plus how the
//! Inspector shows it (label, hint, range, overridable, slider, group). A data file names its shape and keeps
//! the values that differ from the defaults; a field it leaves out reads as the default, and a
//! value that no longer fits its field (the shape changed) reads as the default too, and is
//! reported. Scripts read data files as they were saved; play mode never writes them.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::components::{DeclaredProperty, PropertyShape, PropertyType, PropertyValue};
use crate::inspector::{InspectorItem, PropertyLayout};

/// File extension of data shapes.
pub const SHAPE_EXTENSION: &str = "bshape";
/// File extension of data files.
pub const DATA_EXTENSION: &str = "bdata";
/// `format` of shape files.
pub const SHAPE_FORMAT: &str = "bayleaf.shape";
/// `format` of data files.
pub const DATA_FORMAT: &str = "bayleaf.data";
/// Current version of data files: 2 lets text be up to [`MAX_TEXT`] bytes (1024 before).
pub const VERSION: u32 = 2;
/// Current version of shape files: 2 adds the Create menu path (`menu`) and `description`, 3 a
/// field's `choicesFrom`, 4 a ranged field's `overridable`, 5 defaults with text up to
/// [`MAX_TEXT`] bytes (1024 before), and a list's or map's default written as a plain array or
/// object.
pub const SHAPE_VERSION: u32 = 5;
/// Longest text one value of a data file (or a field's default) holds, in bytes: a text field, or
/// a text item of a list or map. Longer than a script property's text
/// ([`MAX_PROPERTY_TEXT`](crate::components::MAX_PROPERTY_TEXT)), so a file can hold a dialogue's
/// lines or a description; a map's keys and objects' names keep that limit, and a whole file is at
/// most [`MAX_FILE_BYTES`].
pub const MAX_TEXT: usize = 64 * 1024;
/// Most fields a shape declares.
pub const MAX_FIELDS: usize = 256;
/// Largest shape or data file read, in bytes.
pub const MAX_FILE_BYTES: u64 = 4 << 20;
/// Longest field name, label or group title, in bytes.
pub const MAX_NAME: usize = 64;
/// Longest hint, in bytes.
pub const MAX_HINT: usize = 512;

/// One field of a shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, try_from = "FieldText")]
pub struct DataField {
    /// 1 to 64 bytes, no `:`; unique in the shape.
    pub name: String,
    /// The type as scripts declare property types: `number`, `whole`, `bool`, `vector`, `color`,
    /// `text`, `object`, `prefab`, `sound`, `material`, `data`, or a list or map of one
    /// (`list:number`, `map:text:whole`).
    #[serde(rename = "type")]
    pub code: String,
    /// The value a data file reads when it does not set this field.
    pub default: PropertyValue,
    /// Shown instead of the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Said on hover and to screen readers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// The lowest and highest value a number may be set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
    /// Shown as a slider across `range`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slider: bool,
    /// Dragging (and a slider) keep to `range`, but a value typed in may go past it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overridable: bool,
    /// The group the field shows in; fields of one group show together, in the order of the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// An enum (`.benum`, see [`crate::enums`]) by its path in the project, whose names the field
    /// takes: a text the name, a whole number its place. Only for one text or whole number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices_from: Option<String>,
}

/// A field as written: its default as plain JSON until its type is known, so a list's or map's
/// default may be a plain array or object as well as `{"list": [...]}` or `{"map": {...}}`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FieldText {
    name: String,
    #[serde(rename = "type")]
    code: String,
    default: serde_json::Value,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    hint: String,
    #[serde(default)]
    range: Option<[f64; 2]>,
    #[serde(default)]
    slider: bool,
    #[serde(default)]
    overridable: bool,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    choices_from: Option<String>,
}

impl TryFrom<FieldText> for DataField {
    type Error = String;

    fn try_from(f: FieldText) -> Result<Self, String> {
        let default = match PropertyShape::parse(&f.code) {
            Some((ty, shape)) => {
                PropertyValue::read_as(&f.default, ty, shape, MAX_TEXT).map_err(|why| format!("field {}'s default is not a {}: {why}", f.name, f.code))?
            }
            // An unknown type is refused when the shape is checked, by its name.
            None => PropertyValue::from_json(&f.default).map_err(|why| format!("field {}'s default: {why}", f.name))?,
        };
        Ok(Self {
            name: f.name,
            code: f.code,
            default,
            label: f.label,
            hint: f.hint,
            range: f.range,
            slider: f.slider,
            overridable: f.overridable,
            group: f.group,
            choices_from: f.choices_from,
        })
    }
}

impl DataField {
    /// A field of this type and shape with the type's zero as its default.
    pub fn new(name: &str, ty: PropertyType, shape: PropertyShape) -> Self {
        Self {
            name: name.to_owned(),
            code: type_code(ty, shape),
            default: ty.zero_of(shape),
            label: None,
            hint: String::new(),
            range: None,
            slider: false,
            overridable: false,
            group: None,
            choices_from: None,
        }
    }

    /// The field's type and shape; `None` for a code that names none.
    pub fn kind(&self) -> Option<(PropertyType, PropertyShape)> {
        PropertyShape::parse(&self.code)
    }

    /// The field as a declared property: its name, type, shape and default.
    pub fn declared(&self) -> Option<DeclaredProperty> {
        let (ty, shape) = self.kind()?;
        Some(DeclaredProperty { name: self.name.clone(), ty, shape, default: self.default.clone() })
    }

    /// Why `value` cannot be this field's (naming the item or key that does not fit, and a text's
    /// length against [`MAX_TEXT`]); `None` when it can.
    pub fn misfit(&self, value: &PropertyValue) -> Option<String> {
        match self.kind() {
            Some((ty, shape)) => value.misfit(ty, shape, MAX_TEXT),
            None => Some(format!("the field's type {:?} is unknown", self.code)),
        }
    }

    /// A value for this field from JSON, written as `data.get` shows values or, for a list or map,
    /// as a plain array or object; else why not.
    pub fn read(&self, value: &serde_json::Value) -> Result<PropertyValue, String> {
        let (ty, shape) = self.kind().ok_or_else(|| format!("the field's type {:?} is unknown", self.code))?;
        PropertyValue::read_as(value, ty, shape, MAX_TEXT)
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() || self.name.len() > MAX_NAME || self.name.contains(':') || self.name.chars().any(char::is_control) {
            return Err(format!("field name {:?} must be 1 to {MAX_NAME} bytes without : or control characters", self.name));
        }
        let Some((ty, shape)) = self.kind() else {
            return Err(format!("field {} has an unknown type {:?}", self.name, self.code));
        };
        if let Some(why) = self.default.misfit(ty, shape, MAX_TEXT) {
            return Err(format!("field {}'s default does not fit its type {}: {why}", self.name, self.code));
        }
        let short = |what: &str, text: &str, max: usize| {
            if text.len() <= max && !text.chars().any(char::is_control) {
                Ok(())
            } else {
                Err(format!("field {}'s {what} is longer than {max} bytes", self.name))
            }
        };
        short("label", self.label.as_deref().unwrap_or(""), MAX_NAME)?;
        short("hint", &self.hint, MAX_HINT)?;
        short("group", self.group.as_deref().unwrap_or(""), MAX_NAME)?;
        if let Some([low, high]) = self.range {
            if !matches!(ty, PropertyType::Number | PropertyType::WholeNumber) || shape != PropertyShape::Single {
                return Err(format!("field {} has a range, but only a number or whole number takes one", self.name));
            }
            if !(low.is_finite() && high.is_finite() && low < high) {
                return Err(format!("field {}'s range must be two finite numbers, the lower first", self.name));
            }
        }
        if self.slider && self.range.is_none() {
            return Err(format!("field {} is a slider without a range", self.name));
        }
        if self.overridable && self.range.is_none() {
            return Err(format!("field {} is overridable without a range to go past", self.name));
        }
        if let Some(path) = &self.choices_from {
            if !matches!(ty, PropertyType::WholeNumber | PropertyType::Text) || shape != PropertyShape::Single {
                return Err(format!("field {} takes choices from an enum, but only one text or whole number does", self.name));
            }
            crate::enums::check_path(path).map_err(|e| format!("field {}: {e}", self.name))?;
        }
        Ok(())
    }
}

/// The code a type and shape are declared with (`number`, `list:number`, `map:whole:number`).
pub fn type_code(ty: PropertyType, shape: PropertyShape) -> String {
    match shape {
        PropertyShape::Single => ty.code().to_owned(),
        PropertyShape::List => format!("list:{}", ty.code()),
        PropertyShape::Map(PropertyType::Text) => format!("map:{}", ty.code()),
        PropertyShape::Map(key) => format!("map:{}:{}", key.code(), ty.code()),
    }
}

/// The fields a data file has: what the Inspector shows and what scripts read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataShape {
    #[serde(default)]
    pub fields: Vec<DataField>,
    /// Where the Project panel's Create menu offers a new data file of this shape
    /// (`Enemies/Enemy Type`: a submenu, then the entry); empty for nowhere.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub menu: String,
    /// What a data file of this shape is, one line the Create menu shows under its entry; empty
    /// for the shape's file name there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeFile {
    format: String,
    version: u32,
    #[serde(default)]
    fields: Vec<DataField>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    menu: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
}

impl DataShape {
    /// The shape a new shape file starts with: one number field.
    pub fn starter() -> Self {
        Self { fields: vec![DataField::new("value", PropertyType::Number, PropertyShape::Single)], ..Self::default() }
    }

    /// Checks every field, that names are unique, and the menu path.
    pub fn validate(&self) -> Result<(), String> {
        if !self.menu.trim().is_empty() {
            bayleaf_core::menu_path(&self.menu)?;
        }
        if self.description.chars().count() > MAX_HINT || self.description.chars().any(char::is_control) {
            return Err(format!("a shape's description is one line of at most {MAX_HINT} characters"));
        }
        if self.fields.len() > MAX_FIELDS {
            return Err(format!("a shape has at most {MAX_FIELDS} fields"));
        }
        for (i, field) in self.fields.iter().enumerate() {
            field.validate()?;
            if self.fields[..i].iter().any(|f| f.name == field.name) {
                return Err(format!("two fields are named {}", field.name));
            }
        }
        Ok(())
    }

    pub fn field(&self, name: &str) -> Option<&DataField> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Every field as a declared property, in order.
    pub fn declared(&self) -> Vec<DeclaredProperty> {
        self.fields.iter().filter_map(DataField::declared).collect()
    }

    /// How the Inspector lays the fields out: one row each, those of a group together in a group
    /// placed where its first field is.
    pub fn layout(&self) -> Vec<InspectorItem> {
        let row = |f: &DataField| {
            InspectorItem::Property(PropertyLayout {
                name: f.name.clone(),
                label: f.label.clone(),
                hint: f.hint.clone(),
                range: f.range.map(|[low, high]| (low, high)),
                slider: f.slider,
                overridable: f.overridable,
                choices_from: f.choices_from.clone(),
                ..PropertyLayout::default()
            })
        };
        let mut items: Vec<InspectorItem> = Vec::new();
        let mut placed: Vec<&str> = Vec::new();
        for field in &self.fields {
            match field.group.as_deref().filter(|g| !g.is_empty()) {
                None => items.push(row(field)),
                Some(group) if placed.contains(&group) => {}
                Some(group) => {
                    placed.push(group);
                    let members = self.fields.iter().filter(|f| f.group.as_deref() == Some(group)).map(row).collect();
                    items.push(InspectorItem::Group { title: group.to_owned(), closed: false, items: members, show_if: None });
                }
            }
        }
        items
    }

    pub fn to_text(&self) -> String {
        let file = ShapeFile {
            format: SHAPE_FORMAT.to_owned(),
            version: SHAPE_VERSION,
            fields: self.fields.clone(),
            menu: tidy_menu(&self.menu),
            description: self.description.trim().to_owned(),
        };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: ShapeFile = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != SHAPE_FORMAT {
            return Err(SceneError::Format(format!("not a data shape (format \"{}\")", file.format)));
        }
        if !(1..=SHAPE_VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported data shape version {}", file.version)));
        }
        let shape = Self { fields: file.fields, menu: tidy_menu(&file.menu), description: file.description.trim().to_owned() };
        shape.validate().map_err(SceneError::Format)?;
        Ok(shape)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        Self::from_text(&read_limited(path)?)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        write_replacing(path, &self.to_text())
    }
}

/// A menu path as kept: its parts trimmed (`Enemies/Boss`), empty for only spaces. One that does
/// not read is kept as written, for [`DataShape::validate`] to refuse.
fn tidy_menu(menu: &str) -> String {
    if menu.trim().is_empty() { String::new() } else { bayleaf_core::menu_path(menu).unwrap_or_else(|_| menu.to_owned()) }
}

/// A data file: its shape and the values it sets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataFile {
    /// The shape file, by its path in the project; empty until one is chosen.
    #[serde(default)]
    pub shape: String,
    /// The values that differ from the shape's defaults, by field name.
    #[serde(default)]
    pub values: BTreeMap<String, PropertyValue>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DataText {
    format: String,
    version: u32,
    shape: String,
    #[serde(default)]
    values: BTreeMap<String, PropertyValue>,
}

/// One field of a data file as it reads: its type, shape and value.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedField {
    pub ty: PropertyType,
    pub shape: PropertyShape,
    pub value: PropertyValue,
}

impl DataFile {
    pub fn new(shape: &str) -> Self {
        Self { shape: shape.to_owned(), values: BTreeMap::new() }
    }

    /// Checks the shape's path and the values' names and sizes (not that they fit the shape, which
    /// may change after the file is written: see [`DataFile::problems`]).
    pub fn validate(&self) -> Result<(), String> {
        if !self.shape.is_empty() && !(self.shape.len() <= 512 && self.shape.to_ascii_lowercase().ends_with(&format!(".{SHAPE_EXTENSION}"))) {
            return Err(format!("shape must be the path of a .{SHAPE_EXTENSION} file (at most 512 characters)"));
        }
        if self.values.len() > MAX_FIELDS {
            return Err(format!("a data file sets at most {MAX_FIELDS} values"));
        }
        for (name, value) in &self.values {
            if name.is_empty() || name.len() > MAX_NAME || name.contains(':') {
                return Err(format!("value name {name:?} must be 1 to {MAX_NAME} bytes without :"));
            }
            if !holdable(value) {
                return Err(format!("value {name} is not a value any field holds: {}", unfit(value)));
            }
        }
        Ok(())
    }

    /// Every field of `shape` as this file reads: its own value where it sets one that fits, else
    /// the default.
    pub fn resolved(&self, shape: &DataShape) -> BTreeMap<String, ResolvedField> {
        shape
            .fields
            .iter()
            .filter_map(|f| {
                let (ty, kind) = f.kind()?;
                let value = self.values.get(&f.name).filter(|v| v.fits_shape_within(ty, kind, MAX_TEXT)).unwrap_or(&f.default).clone();
                Some((f.name.clone(), ResolvedField { ty, shape: kind, value }))
            })
            .collect()
    }

    /// What does not read as written against `shape`: values of fields the shape lacks, and values
    /// that no longer fit their field (those read as the default).
    pub fn problems(&self, shape: &DataShape) -> Vec<String> {
        let mut out = Vec::new();
        for (name, value) in &self.values {
            match shape.field(name).filter(|f| f.kind().is_some()) {
                None => out.push(format!("{name} is not a field of the shape; it is kept but not read")),
                Some(f) => {
                    if let Some(why) = f.misfit(value) {
                        out.push(format!("{name} does not fit its field's type {} ({why}); it reads as the default", f.code));
                    }
                }
            }
        }
        out
    }

    pub fn to_text(&self) -> String {
        let file = DataText { format: DATA_FORMAT.to_owned(), version: VERSION, shape: self.shape.clone(), values: self.values.clone() };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: DataText = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != DATA_FORMAT {
            return Err(SceneError::Format(format!("not a data file (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported data file version {}", file.version)));
        }
        let data = Self { shape: file.shape, values: file.values };
        data.validate().map_err(SceneError::Format)?;
        Ok(data)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        Self::from_text(&read_limited(path)?)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        write_replacing(path, &self.to_text())
    }
}

/// Whether some field could hold `value`: a value of a data file is kept, even when its field's
/// type changed since, when it is.
pub fn holdable(value: &PropertyValue) -> bool {
    PropertyShape::all().any(|shape| PropertyType::ALL.iter().any(|ty| value.fits_shape_within(*ty, shape, MAX_TEXT)))
}

/// Why a value of a data file is none any field holds, with no shape to check it against: a text
/// too long (anywhere in it), too many items, or no form a value has.
fn unfit(value: &PropertyValue) -> String {
    fn longest(value: &PropertyValue) -> usize {
        match value {
            PropertyValue::Text(t) => t.len(),
            PropertyValue::List { list } => list.iter().map(longest).max().unwrap_or(0),
            PropertyValue::Map { map } => map.values().map(longest).max().unwrap_or(0),
            _ => 0,
        }
    }
    let items = match value {
        PropertyValue::List { list } => list.len(),
        PropertyValue::Map { map } => map.len(),
        _ => 0,
    };
    let key = match value {
        PropertyValue::Map { map } => map.keys().map(String::len).max().unwrap_or(0),
        _ => 0,
    };
    let nested = match value {
        PropertyValue::List { list } => list.iter().any(|v| matches!(v, PropertyValue::List { .. } | PropertyValue::Map { .. })),
        PropertyValue::Map { map } => map.values().any(|v| matches!(v, PropertyValue::List { .. } | PropertyValue::Map { .. })),
        _ => false,
    };
    let text = longest(value);
    if text > MAX_TEXT {
        format!("a text in it is {text} bytes; the limit is {MAX_TEXT}")
    } else if items > crate::components::MAX_PROPERTY_ITEMS {
        format!("it holds {items} items; the most is {}", crate::components::MAX_PROPERTY_ITEMS)
    } else if key > crate::components::MAX_PROPERTY_TEXT {
        format!("a key is {key} bytes; the limit is {}", crate::components::MAX_PROPERTY_TEXT)
    } else if nested {
        "a list or map holds single values, not lists or maps".to_owned()
    } else {
        "its text holds a null character, or its numbers are not finite".to_owned()
    }
}

pub(crate) fn read_limited(path: &Path) -> Result<String, SceneError> {
    let len = bayleaf_core::files::len(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))?;
    if len > MAX_FILE_BYTES {
        return Err(SceneError::Format(format!("{} is larger than {} MiB", path.display(), MAX_FILE_BYTES >> 20)));
    }
    bayleaf_core::files::read_to_string(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))
}

pub(crate) fn write_replacing(path: &Path, text: &str) -> Result<(), SceneError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| SceneError::Io(format!("cannot write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| SceneError::Io(format!("cannot replace {}: {e}", path.display())))
}

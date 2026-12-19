//! Material variants: a `.bmaterial` that names another material, its base, and sets some of its
//! properties, so one graph gives several looks ("Wood" and "Metal") without a copy of the graph.
//! A variant may be the base of another, up to [`MAX_DEPTH`] deep; one made from itself is refused.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::PropertyValues;

/// What a variant file's `format` says.
pub const FORMAT: &str = "bayleaf.materialVariant";
/// The version variant files are written at.
pub const VERSION: u32 = 1;
/// Most variants a material may be made through (a variant of a variant of …).
pub const MAX_DEPTH: usize = 8;

/// A material variant file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialVariant {
    pub format: String,
    pub version: u32,
    /// The material it is made from (a material graph or another variant), relative to the
    /// project folder.
    pub base: String,
    /// The properties it sets, by name: a number, three numbers, or an image's path (`""` for none).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: PropertyValues,
}

impl MaterialVariant {
    /// A variant of `base` that sets nothing yet.
    pub fn new(base: &str) -> Self {
        Self { format: FORMAT.to_owned(), version: VERSION, base: base.replace('\\', "/"), values: BTreeMap::new() }
    }

    /// Whether a material file's text is a variant's (not a graph's).
    pub fn is_variant(text: &str) -> bool {
        #[derive(Deserialize)]
        struct Format {
            #[serde(default)]
            format: String,
        }
        serde_json::from_str::<Format>(text).is_ok_and(|f| f.format == FORMAT)
    }

    /// Reads and checks a variant file.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let variant: MaterialVariant = serde_json::from_str(text).map_err(|e| format!("not a material variant: {e}"))?;
        variant.check()?;
        Ok(variant)
    }

    /// Checks what a variant holds: its format and version, its base (a `.bmaterial`) and values.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format must be \"{FORMAT}\""));
        }
        if !(1..=VERSION).contains(&self.version) {
            return Err(format!("material variant version {} is not supported (this engine reads version 1 to {VERSION})", self.version));
        }
        let base = self.base.trim();
        if base.is_empty() || base.len() > 512 || !base.to_ascii_lowercase().ends_with(".bmaterial") {
            return Err("base must be the path of the .bmaterial it is made from (at most 512 characters)".to_owned());
        }
        // Inside the project folder: not from the root of a drive, and never up out of it.
        let path = std::path::Path::new(base);
        if path.has_root() || path.is_absolute() || path.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_))) {
            return Err(format!("base {base} must be a path inside the project folder, relative to it"));
        }
        bayleaf_scene::components::check_material_values("values", &self.values)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

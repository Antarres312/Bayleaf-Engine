//! Import settings: a small JSON file beside a model or image brought into a project
//! (`robot.glb.bimport` beside `robot.glb`), saying how to read it: a model's scale and which way
//! is up, whether an image gets smaller copies for far away, holds colour or plain numbers, and is
//! kept block-compressed on the GPU, whether a sound is played straight from its file, and which
//! characters of a font are baked ahead into its atlas, how large and of what kind. The
//! loaders apply them, and read the
//! file again when the settings change. A file without settings is read with the defaults.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The settings file's extension, added after the file's own.
pub const SETTINGS_EXTENSION: &str = "bimport";
pub const FORMAT: &str = "bayleaf.import";
/// Version 2 added an image's sharp pixels (`image.sharp`); version 3 a model placed as objects
/// (`model.objects`); version 4 a font's atlas (`font`); version 5 a file a plugin imports
/// (`plugin`).
pub const VERSION: u32 = 5;
/// Largest settings file read, in bytes.
const MAX_SETTINGS_BYTES: u64 = 64 << 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportSettings {
    pub format: String,
    pub version: u32,
    /// For a model (`.glb`, `.gltf`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelImport>,
    /// For an image (`.png`, `.jpg`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageImport>,
    /// For a sound (`.wav`, `.ogg`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundImport>,
    /// For a font (`.ttf`, `.otf`; version 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontImport>,
    /// For a file a plugin's importer brings in (version 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginImport>,
}

/// How a plugin's importer reads a file, and what it made of it last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginImport {
    /// The importer: its plugin's id, a dot, and its name.
    pub importer: String,
    /// Its settings, as the importer's manifest describes them.
    #[serde(default)]
    pub settings: serde_json::Value,
    /// The project files its last import wrote, from the project folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
}

/// Most files one plugin import is recorded as making.
pub const MAX_MADE: usize = 256;

/// How a font's atlas is baked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontImport {
    /// The ranges of characters baked ahead.
    #[serde(default = "default_ranges")]
    pub ranges: Vec<crate::font::CharRange>,
    /// More characters baked ahead (a title's letters, a language's own), as text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The atlas's side in pixels: 256, 512, 1024, 2048 or 4096.
    #[serde(default = "default_atlas_size")]
    pub atlas_size: u32,
    /// What the atlas holds.
    #[serde(default)]
    pub atlas: AtlasKind,
}

fn default_ranges() -> Vec<crate::font::CharRange> {
    vec![crate::font::CharRange::Latin]
}

fn default_atlas_size() -> u32 {
    1024
}

/// Most characters of a font's own text baked ahead.
pub const MAX_FONT_TEXT: usize = 4096;

impl Default for FontImport {
    fn default() -> Self {
        Self { ranges: default_ranges(), text: String::new(), atlas_size: default_atlas_size(), atlas: AtlasKind::Distance }
    }
}

impl FontImport {
    pub fn validate(&self) -> Result<(), String> {
        if !crate::font::ATLAS_SIZES.contains(&self.atlas_size) {
            return Err(format!("a font's atlas size is one of {:?} pixels", crate::font::ATLAS_SIZES));
        }
        if self.text.chars().count() > MAX_FONT_TEXT {
            return Err(format!("a font's own characters are at most {MAX_FONT_TEXT}"));
        }
        if self.ranges.is_empty() && self.text.is_empty() {
            return Err("a font's atlas bakes at least one range or some characters".to_owned());
        }
        Ok(())
    }
}

/// What a font's atlas holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AtlasKind {
    /// How far each pixel is from the glyph's edge: sharp at any size, with outlines.
    #[default]
    Distance,
    /// How much of each pixel the glyph covers: crisp at the size it was drawn (pixel fonts), soft
    /// when much larger.
    Coverage,
}

/// How a sound is played.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundImport {
    /// Read from its file as it plays (long music), instead of decoded whole when first played.
    pub stream: bool,
}

/// File extensions of sounds, as the scene's Audio Source takes them.
pub const SOUND_EXTENSIONS: &[&str] = &["wav", "ogg", "flac", "mp3", "aif", "aiff", "opus", "m4a", "aac"];

/// How a model is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelImport {
    /// Every position times this: 0.01 for a model made in centimetres.
    pub scale: f32,
    /// Which axis the model's maker used as up; the engine's up is Y.
    pub up_axis: UpAxis,
    /// Placed as an object for each of its nodes, linked to the file, instead of one object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub objects: bool,
    /// Share of the screen's height below which a model with levels of detail draws its first
    /// simpler level (each further one at half the size before); 0 for [`crate::detail::DEFAULT_SIZE`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub detail_size: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl Default for ModelImport {
    fn default() -> Self {
        Self { scale: 1.0, up_axis: UpAxis::Y, objects: false, detail_size: 0.0 }
    }
}

impl ModelImport {
    /// [`Self::detail_size`] as the renderer takes it: the default for 0, and within 0.001 to 1.
    pub fn detail_size(&self) -> f32 {
        if self.detail_size > 0.0 && self.detail_size.is_finite() { self.detail_size.clamp(0.001, 1.0) } else { crate::detail::DEFAULT_SIZE }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpAxis {
    #[default]
    Y,
    Z,
}

/// How an image is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageImport {
    /// Smaller copies for far away, so it does not shimmer; off keeps every pixel sharp (pixel art).
    pub mipmaps: bool,
    /// Whether the pixels are colours (stored as sRGB) or plain numbers (a normal map, a mask).
    #[serde(default)]
    pub color_space: ColorSpace,
    /// How it is kept on the GPU: as it is, or in 4 x 4 blocks that take an eighth or a quarter
    /// of the memory and lose a little detail.
    #[serde(default)]
    pub compression: Compression,
    /// Shown larger than it is, each pixel stays a sharp square instead of blending into the next
    /// (pixel art).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sharp: bool,
}

impl Default for ImageImport {
    fn default() -> Self {
        Self { mipmaps: true, color_space: ColorSpace::Color, compression: Compression::None, sharp: false }
    }
}

/// What an image's pixels are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorSpace {
    /// Colours, stored as sRGB: shown as they look.
    #[default]
    Color,
    /// Plain numbers (normals, roughness, masks): read as stored.
    Data,
}

/// How an image is kept on the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Compression {
    /// Every pixel as it is: 4 bytes each.
    #[default]
    None,
    /// BC1: half a byte a pixel; transparency only on or off.
    Bc1,
    /// BC3: a byte a pixel, with smooth transparency.
    Bc3,
}

/// What files brought into a project start with, for each kind (Project Settings > Import). Files
/// already in the project keep their own settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportDefaults {
    #[serde(default)]
    pub image: ImageImport,
    #[serde(default)]
    pub model: ModelImport,
    #[serde(default)]
    pub sound: SoundImport,
    #[serde(default)]
    pub font: FontImport,
}

impl ImportDefaults {
    /// The settings a file of `file`'s kind starts with, or `None` for a kind without settings.
    pub fn settings_for(&self, file: &Path) -> Option<ImportSettings> {
        let kind = Imported::of(file)?;
        Some(ImportSettings {
            format: FORMAT.to_owned(),
            version: VERSION,
            model: (kind == Imported::Model).then(|| self.model.clone()),
            image: (kind == Imported::Image).then(|| self.image.clone()),
            sound: (kind == Imported::Sound).then(|| self.sound.clone()),
            font: (kind == Imported::Font).then(|| self.font.clone()),
            plugin: None,
        })
    }

    /// Checks every value, as a file's own settings are checked.
    pub fn validate(&self) -> Result<(), String> {
        ImportSettings {
            format: FORMAT.to_owned(),
            version: VERSION,
            model: Some(self.model.clone()),
            image: None,
            sound: None,
            font: Some(self.font.clone()),
            plugin: None,
        }
        .validate()
    }
}

/// What kind of file settings are kept for, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Imported {
    Model,
    Image,
    Sound,
    Font,
}

impl Imported {
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            e if crate::MODEL_EXTENSIONS.contains(&e) => Some(Imported::Model),
            e if crate::IMAGE_EXTENSIONS.contains(&e) => Some(Imported::Image),
            e if SOUND_EXTENSIONS.contains(&e) => Some(Imported::Sound),
            e if crate::font::FONT_EXTENSIONS.contains(&e) => Some(Imported::Font),
            _ => None,
        }
    }
}

/// The settings file beside `file`.
pub fn settings_path(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(SETTINGS_EXTENSION);
    file.with_file_name(name)
}

/// Whether `path` is a settings file.
pub fn is_settings_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(SETTINGS_EXTENSION))
}

impl ImportSettings {
    /// The engine's defaults for `file`, or `None` for a kind of file without settings.
    pub fn defaults_for(file: &Path) -> Option<Self> {
        ImportDefaults::default().settings_for(file)
    }

    /// Checks the format and every value.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("not import settings: the format is {:?}, not {FORMAT:?}", self.format));
        }
        if self.version > VERSION {
            return Err(format!("import settings version {} is newer than this engine reads ({VERSION})", self.version));
        }
        if let Some(model) = &self.model
            && !(model.scale.is_finite() && (0.0001..=10_000.0).contains(&model.scale))
        {
            return Err("a model's scale must be between 0.0001 and 10000".to_owned());
        }
        if let Some(model) = &self.model
            && !(model.detail_size.is_finite() && (0.0..=1.0).contains(&model.detail_size))
        {
            return Err("a model's detail size must be a share of the screen from 0 to 1 (0 for the default)".to_owned());
        }
        if let Some(font) = &self.font {
            font.validate()?;
        }
        if let Some(plugin) = &self.plugin {
            let id = plugin.importer.len() <= 200 && plugin.importer.contains('.') && plugin.importer.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
            if !id {
                return Err(format!("{:?} does not name a plugin's importer", plugin.importer));
            }
            if !(plugin.settings.is_object() || plugin.settings.is_null()) {
                return Err("a plugin import's settings are a map".to_owned());
            }
            if plugin.made.len() > MAX_MADE || plugin.made.iter().any(|m| m.is_empty() || m.len() > 1024) {
                return Err(format!("a plugin import makes 1 to {MAX_MADE} files, each named by its path"));
            }
        }
        Ok(())
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let settings: Self = serde_json::from_str(text).map_err(|e| format!("broken import settings: {e}"))?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The settings saved beside `file`, or its defaults when there are none. An error when the
    /// settings file is there but broken, so a mistake there is not silently ignored.
    pub fn read_for(file: &Path) -> Result<Option<Self>, String> {
        let path = settings_path(file);
        let Ok(size) = bayleaf_core::files::len(&path) else { return Ok(Self::defaults_for(file)) };
        if size > MAX_SETTINGS_BYTES {
            return Err(format!("{} is too large for import settings", path.display()));
        }
        let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Self::from_text(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }
}

//! Lighting assets (`.blight`): what a scene's light looks like, kept in a file of its own so
//! several scenes can share it. A scene names one in its settings (`SceneSettings::lighting`).
//! It holds the sky's colours (or an image of the surroundings), the light around everything, fog,
//! and a sun that lights the scene where it has no Directional Light of its own.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::components::{DirectionalLight, Environment};

/// File extension of lighting assets.
pub const EXTENSION: &str = "blight";
/// `format` of lighting files.
pub const FORMAT: &str = "bayleaf.lighting";
/// Current lighting file version.
pub const VERSION: u32 = 1;

/// A scene's light.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lighting {
    /// Linear RGB straight up, each 0 to 1.
    pub sky_color: [f32; 3],
    /// Linear RGB at the horizon; also the fog's colour.
    pub horizon_color: [f32; 3],
    /// Linear RGB below the horizon.
    pub ground_color: [f32; 3],
    /// How strongly the sky and the ground light shapes, 0 to 4.
    pub ambient: f32,
    /// Draw the sky behind the scene; off, the background is the horizon colour.
    pub show_sky: bool,
    /// Distance at which fog hides half of what is behind it; 0 for no fog.
    #[serde(default)]
    pub fog_distance: f32,
    #[serde(default)]
    pub sun: Sun,
    /// An image of everything around (a panorama, 2 by 1, the view straight ahead in its middle),
    /// relative to the project: drawn as the sky, it lights shapes from all around and is what they
    /// reflect, in place of the colours. An OpenEXR image keeps light brighter than 1. Empty for
    /// the colours.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sky_image: String,
    /// Degrees the image is turned around the up axis, -360 to 360.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sky_turn: f32,
    /// How bright the image is, as drawn and as light, 0 to 100.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub sky_strength: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

/// File extensions a sky image may have: the images the engine reads.
pub const SKY_IMAGE_EXTENSIONS: &[&str] = &["exr", "png", "jpg", "jpeg"];

/// The sun of a lighting asset: a light from far away, as a Directional Light gives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sun {
    /// Lights scenes that have no Directional Light of their own.
    pub enabled: bool,
    /// Its direction as an object's rotation in degrees: the light travels along the object's −Z.
    pub rotation: [f32; 3],
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    /// 0 to 100.
    pub intensity: f32,
    pub shadows: bool,
}

impl Default for Sun {
    fn default() -> Self {
        let light = DirectionalLight::default();
        Self { enabled: true, rotation: [-50.0, 30.0, 0.0], color: light.color, intensity: light.intensity, shadows: light.shadows }
    }
}

impl Default for Lighting {
    fn default() -> Self {
        Self::from_environment(&Environment::default(), Sun::default())
    }
}

/// A lighting file: its format and version around the lighting itself.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LightingFile {
    format: String,
    version: u32,
    lighting: Lighting,
}

fn unit(name: &str, values: &[f32; 3]) -> Result<(), String> {
    if values.iter().all(|v| (0.0..=1.0).contains(v)) { Ok(()) } else { Err(format!("{name} values must be between 0 and 1")) }
}

impl Lighting {
    /// The light an Environment component gave, with `sun`; how older scenes move to lighting assets.
    pub fn from_environment(env: &Environment, sun: Sun) -> Self {
        Self {
            sky_color: env.sky_color,
            horizon_color: env.horizon_color,
            ground_color: env.ground_color,
            ambient: env.ambient,
            show_sky: env.show_sky,
            fog_distance: env.fog_distance,
            sun,
            sky_image: String::new(),
            sky_turn: 0.0,
            sky_strength: 1.0,
        }
    }

    /// The same light as an Environment component, for drawing (the sun aside).
    pub fn environment(&self) -> Environment {
        Environment {
            sky_color: self.sky_color,
            horizon_color: self.horizon_color,
            ground_color: self.ground_color,
            ambient: self.ambient,
            show_sky: self.show_sky,
            fog_distance: self.fog_distance,
        }
    }

    /// Checks every value is in its range.
    pub fn validate(&self) -> Result<(), String> {
        crate::components::SceneComponent::validate(&self.environment())?;
        unit("sun.color", &self.sun.color)?;
        if !self.sun.rotation.iter().all(|r| r.is_finite()) {
            return Err("sun.rotation values must be finite".to_owned());
        }
        if !(0.0..=100.0).contains(&self.sun.intensity) {
            return Err("sun.intensity must be between 0 and 100".to_owned());
        }
        let lower = self.sky_image.to_ascii_lowercase();
        if !self.sky_image.is_empty() && (self.sky_image.len() > 512 || !SKY_IMAGE_EXTENSIONS.iter().any(|e| lower.ends_with(&format!(".{e}")))) {
            return Err("skyImage must be the path of an .exr, .png or .jpg image".to_owned());
        }
        if !(-360.0..=360.0).contains(&self.sky_turn) {
            return Err("skyTurn must be between -360 and 360".to_owned());
        }
        if !(0.0..=100.0).contains(&self.sky_strength) {
            return Err("skyStrength must be between 0 and 100".to_owned());
        }
        unit("skyColor", &self.sky_color)
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let file = LightingFile { format: FORMAT.to_owned(), version: VERSION, lighting: self.clone() };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Reads a lighting file's text.
    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: LightingFile = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != FORMAT {
            return Err(SceneError::Format(format!("not a lighting file (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported lighting version {}", file.version)));
        }
        file.lighting.validate().map_err(SceneError::Format)?;
        Ok(file.lighting)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_text(&text)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        let tmp = path.with_extension("blight.tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| SceneError::Io(format!("cannot write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path).map_err(|e| SceneError::Io(format!("cannot replace {}: {e}", path.display())))
    }
}

/// A scene's own settings, kept in its file beside its objects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SceneSettings {
    /// A lighting asset (`.blight`), relative to the project folder; empty for the engine's light.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lighting: String,
    /// A post-processing asset (`.bpost`), relative to the project folder; empty for none. A
    /// camera's own comes first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub post_processing: String,
    /// The content packs the scene needs, by name (the project names them): loading the scene
    /// loads those not loaded yet first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packs: Vec<String>,
    /// Scene view cameras kept under names (version 77), for the editor to go back to; the game
    /// does not read them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<SavedView>,
}

/// A Scene view camera kept with the scene: the point it circles and looks at, which way it looks
/// from there, and how far back it stands; or, `flat`, straight at the XY plane (the 2D view).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedView {
    pub name: String,
    /// The point looked at, in the world.
    pub target: [f64; 3],
    /// Degrees around the up axis, from +Z.
    #[serde(default)]
    pub yaw: f32,
    /// Degrees above the horizon.
    #[serde(default)]
    pub pitch: f32,
    /// How far the eye stands from the target (in 2D, how much of the plane shows).
    pub distance: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flat: bool,
}

/// Most views a scene keeps, the longest name of one, how far back a view stands at the least and
/// most, and how far above or below the horizon it looks at most, in degrees.
pub const MAX_SAVED_VIEWS: usize = 64;
pub const MAX_VIEW_NAME: usize = 64;
pub const VIEW_DISTANCE: std::ops::RangeInclusive<f32> = 0.05..=10_000.0;
pub const VIEW_PITCH: f32 = 89.0;

impl SavedView {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_VIEW_NAME || self.name.chars().any(char::is_control) {
            return Err(format!("a view's name must be 1 to {MAX_VIEW_NAME} characters"));
        }
        if !self.target.iter().all(|v| v.is_finite() && v.abs() <= 1e9) {
            return Err(format!("view {}: target must be three numbers within a billion units", self.name));
        }
        if !self.yaw.is_finite() || !(-VIEW_PITCH..=VIEW_PITCH).contains(&self.pitch) {
            return Err(format!("view {}: yaw must be a number and pitch between -{VIEW_PITCH} and {VIEW_PITCH}", self.name));
        }
        if !VIEW_DISTANCE.contains(&self.distance) {
            return Err(format!("view {}: distance must be between {} and {}", self.name, VIEW_DISTANCE.start(), VIEW_DISTANCE.end()));
        }
        Ok(())
    }
}

/// Most packs a scene lists, and the longest name of one.
pub const MAX_SCENE_PACKS: usize = 256;
pub const MAX_PACK_NAME: usize = 64;

/// Whether `path` is empty or a short path of a file with `extension`.
pub(crate) fn file_path(field: &str, path: &str, extension: &str) -> Result<(), String> {
    if path.is_empty() || (path.len() <= 512 && path.to_ascii_lowercase().ends_with(&format!(".{extension}"))) {
        Ok(())
    } else {
        Err(format!("{field} must be the path of a .{extension} file"))
    }
}

impl SceneSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        file_path("lighting", &self.lighting, EXTENSION)?;
        file_path("postProcessing", &self.post_processing, crate::post::EXTENSION)?;
        if self.packs.len() > MAX_SCENE_PACKS {
            return Err(format!("a scene lists at most {MAX_SCENE_PACKS} packs"));
        }
        for (n, pack) in self.packs.iter().enumerate() {
            if pack.trim().is_empty() || pack.chars().count() > MAX_PACK_NAME {
                return Err(format!("packs names a pack with an empty or too long name ({pack:?})"));
            }
            if self.packs[..n].contains(pack) {
                return Err(format!("packs lists {pack} twice"));
            }
        }
        if self.views.len() > MAX_SAVED_VIEWS {
            return Err(format!("a scene keeps at most {MAX_SAVED_VIEWS} views"));
        }
        for (n, view) in self.views.iter().enumerate() {
            view.validate()?;
            if self.views[..n].iter().any(|v| v.name == view.name) {
                return Err(format!("views has two named {}", view.name));
            }
        }
        Ok(())
    }
}

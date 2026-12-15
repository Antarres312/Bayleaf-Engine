//! Baked light files (`.bbake`): the light reaching points of a grid inside a Baked Light Area,
//! from the sky and bounced off the scene's shapes, worked out once by Bake Light (`light.bake`).
//! Each point keeps, for red, green and blue, four numbers: the light a matte surface there gives
//! back facing each way, as the first two bands of spherical harmonics (in the order constant, up,
//! ahead, right; the light reaching the surface divided by π).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;

/// File extension of baked light files.
pub const EXTENSION: &str = "bbake";
/// `format` of baked light files.
pub const FORMAT: &str = "bayleaf.bakedLight";
/// Current baked light file version.
pub const VERSION: u32 = 1;
/// Most points along each side of the grid.
pub const MAX_POINTS: u32 = 64;
/// Most points a grid has in all.
pub const MAX_TOTAL: usize = 65_536;
/// Numbers each point keeps: four for each of red, green and blue.
pub const PER_POINT: usize = 12;

/// The light baked for one Baked Light Area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BakedLight {
    /// Points across (x), up (y) and along (z) the area's box, each in the middle of its cell.
    pub counts: [u32; 3],
    /// [`PER_POINT`] numbers a point, x fastest, then y, then z.
    pub light: Vec<f32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BakedFile {
    format: String,
    version: u32,
    baked: BakedLight,
}

impl BakedLight {
    /// How many points the grid has.
    pub fn points(&self) -> usize {
        self.counts.iter().map(|c| *c as usize).product()
    }

    /// Checks the grid's size and that every number is finite.
    pub fn validate(&self) -> Result<(), String> {
        if !self.counts.iter().all(|c| (1..=MAX_POINTS).contains(c)) || self.points() > MAX_TOTAL {
            return Err(format!("counts must be between 1 and {MAX_POINTS}, and {MAX_TOTAL} points in all at most"));
        }
        if self.light.len() != self.points() * PER_POINT {
            return Err(format!("light must hold {PER_POINT} numbers for each of the {} points", self.points()));
        }
        if !self.light.iter().all(|v| v.is_finite()) {
            return Err("light values must be finite".to_owned());
        }
        Ok(())
    }

    /// The file's text, each number to four decimal places.
    pub fn to_text(&self) -> String {
        let rounded = BakedLight { counts: self.counts, light: self.light.iter().map(|v| (v * 1e4).round() / 1e4).collect() };
        let file = BakedFile { format: FORMAT.to_owned(), version: VERSION, baked: rounded };
        let mut text = serde_json::to_string(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Reads a baked light file's text.
    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: BakedFile = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != FORMAT {
            return Err(SceneError::Format(format!("not a baked light file (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported baked light version {}", file.version)));
        }
        file.baked.validate().map_err(SceneError::Format)?;
        Ok(file.baked)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_text(&text)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        let tmp = path.with_extension("bbake.tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| SceneError::Io(format!("cannot write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path).map_err(|e| SceneError::Io(format!("cannot replace {}: {e}", path.display())))
    }
}

//! Baked light files (`.bbake`): the light reaching points of a grid inside a Baked Light Area,
//! from the sky and bounced off the scene's shapes, worked out once by Bake Light (`light.bake`).
//! Each point keeps, for red, green and blue, four numbers: the light a matte surface there gives
//! back facing each way, as the first two bands of spherical harmonics (in the order constant, up,
//! ahead, right; the light reaching the surface divided by π).
//!
//! A file may also hold a light map (version 2): the same light, for the surfaces of the still
//! shapes inside the area, a texel at a time, with where each of their triangles' corners lies in
//! it. Its numbers are kept as base64 text, so a large map stays a small file.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;

/// File extension of baked light files.
pub const EXTENSION: &str = "bbake";
/// `format` of baked light files.
pub const FORMAT: &str = "bayleaf.bakedLight";
/// Current baked light file version: 2 holds a light map. A file without one is written as
/// version 1, which older programs read too.
pub const VERSION: u32 = 2;
/// Most texels along each side of a light map.
pub const MAX_LIGHT_MAP: u32 = 1024;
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
    /// The light on the surfaces of the still shapes inside the area, when it was baked with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_map: Option<LightMap>,
}

/// The light a matte surface gives back (over π, as the grid's), a texel at a time, for the
/// surfaces of still shapes: each shape's triangles laid flat in it, apart from one another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LightMap {
    pub width: u32,
    pub height: u32,
    /// Red, green and blue a texel, rows from the top, as half-precision floats' bits (base64 of
    /// their little-endian bytes in the file).
    #[serde(with = "base64_halves")]
    pub texels: Vec<u16>,
    pub objects: Vec<LightMapped>,
}

/// One still shape's place in a light map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LightMapped {
    pub object: bayleaf_core::StableId,
    /// The vertices its mesh had when baked: a mesh that has changed since is not lit by the map.
    pub vertices: u32,
    /// Where each corner of its triangles lies in the map (in the order of the mesh's indices),
    /// across then down, each as a share of 65535 (base64 of little-endian bytes in the file).
    #[serde(with = "base64_halves")]
    pub corners: Vec<u16>,
}

impl LightMapped {
    /// Each corner's place in the map, 0 to 1 across and down.
    pub fn corner_uvs(&self) -> Vec<[f32; 2]> {
        self.corners.as_chunks::<2>().0.iter().map(|c| [f32::from(c[0]) / 65535.0, f32::from(c[1]) / 65535.0]).collect()
    }
}

impl LightMap {
    /// Whether its size is one a light map may have and its texels fill it.
    pub fn validate_size(&self) -> bool {
        (1..=MAX_LIGHT_MAP).contains(&self.width)
            && (1..=MAX_LIGHT_MAP).contains(&self.height)
            && self.texels.len() == self.width as usize * self.height as usize * 3
    }

    fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_LIGHT_MAP).contains(&self.width) || !(1..=MAX_LIGHT_MAP).contains(&self.height) {
            return Err(format!("a light map is 1 to {MAX_LIGHT_MAP} texels a side"));
        }
        if self.texels.len() != self.width as usize * self.height as usize * 3 {
            return Err("a light map holds red, green and blue for each of its texels".to_owned());
        }
        // Half floats with every exponent bit set are infinite or not numbers.
        if self.texels.iter().any(|t| t & 0x7c00 == 0x7c00) {
            return Err("light map values must be finite".to_owned());
        }
        if self.objects.iter().any(|o| o.corners.len() % 6 != 0) {
            return Err("a light-mapped shape gives two numbers for each corner of whole triangles".to_owned());
        }
        Ok(())
    }
}

/// Numbers of 16 bits as base64 text (RFC 4648, padded) of their little-endian bytes.
mod base64_halves {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn serialize<S: Serializer>(values: &[u16], serializer: S) -> Result<S::Ok, S::Error> {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
            let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    text.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
                } else {
                    text.push('=');
                }
            }
        }
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u16>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).map_err(serde::de::Error::custom)
    }

    pub(super) fn decode(text: &str) -> Result<Vec<u16>, String> {
        let digits = text.trim_end_matches('=').as_bytes();
        let mut bytes = Vec::with_capacity(digits.len() * 3 / 4);
        let (mut acc, mut bits) = (0u32, 0u32);
        for d in digits {
            let value = ALPHABET.iter().position(|a| a == d).ok_or("not base64 text")? as u32;
            acc = acc << 6 | value;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                bytes.push((acc >> bits & 0xff) as u8);
            }
        }
        if bytes.len() % 2 != 0 {
            return Err("base64 text of 16-bit numbers holds an even number of bytes".to_owned());
        }
        Ok(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
    }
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
        self.light_map.as_ref().map_or(Ok(()), LightMap::validate)
    }

    /// The file's text, each number of the grid to four decimal places.
    pub fn to_text(&self) -> String {
        let rounded =
            BakedLight { counts: self.counts, light: self.light.iter().map(|v| (v * 1e4).round() / 1e4).collect(), light_map: self.light_map.clone() };
        let version = if self.light_map.is_some() { VERSION } else { 1 };
        let file = BakedFile { format: FORMAT.to_owned(), version, baked: rounded };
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
        if file.version < 2 && file.baked.light_map.is_some() {
            return Err(SceneError::Format("a light map needs baked light version 2".to_owned()));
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

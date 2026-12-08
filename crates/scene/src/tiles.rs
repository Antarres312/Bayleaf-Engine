//! Tile sets (`.btileset`): an image cut into a grid of equal tiles, numbered left to right and top
//! to bottom from 0, and which of them are solid (2D Physics gives a Tile Map's solid tiles
//! colliders). A Tile Map component names one and lays its tiles on a grid of cells. Its normal map,
//! cut the same way, says which way each pixel faces for 2D lights. A sprite sheet is a tile set
//! with clips of its tiles, a pivot and a size in pixels per unit, which a Sprite Animation without
//! clips of its own plays; one made from an art tool's numbered frames remembers where they are.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::components::SpriteClip;

/// File extension of tile sets.
pub const EXTENSION: &str = "btileset";
/// `format` of tile set files.
pub const FORMAT: &str = "bayleaf.tileset";
/// Current tile set file version.
pub const VERSION: u32 = 3;
/// Most tiles across or down a tile set.
pub const MAX_TILES_ACROSS: u32 = 1024;

/// An image cut into `columns` by `rows` tiles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileSet {
    /// A PNG or JPEG image, relative to the project folder.
    pub image: String,
    /// The image's normal map, the same size, relative like `image`; empty for flat tiles.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub normal: String,
    /// Each tile's width and height in the image's pixels.
    pub tile_size: [u32; 2],
    pub columns: u32,
    pub rows: u32,
    /// The tiles 2D Physics gives a collider, by number, in increasing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solid: Vec<u32>,
    /// A sprite sheet's clips of its tiles, which a Sprite Animation without clips of its own plays.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<SpriteClip>,
    /// Where a sheet's frame stands on its object: shares of the tile, x from its left, y up from
    /// its bottom (0.5, 0 is the middle of its bottom edge).
    #[serde(default = "centre", skip_serializing_if = "is_centre")]
    pub pivot: [f32; 2],
    /// How many of a tile's pixels make one scene unit, for a sprite placed from it; 0 when not set.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pixels_per_unit: f32,
    /// The numbered frames it was made from, to make it again when they are rendered again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<SequenceSource>,
}

/// Where a sheet's frames are and how it was made from them (`asset.sequence.import`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SequenceSource {
    /// A folder of sequences or one frame of a sequence, relative to the project folder.
    pub from: String,
    /// Frames a second its clips play at.
    pub rate: f32,
    /// The pivot as given, in a frame as rendered (before trimming).
    pub pivot: [f32; 2],
}

fn centre() -> [f32; 2] {
    [0.5, 0.5]
}

fn is_centre(pivot: &[f32; 2]) -> bool {
    *pivot == centre()
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TileSetFile {
    format: String,
    version: u32,
    #[serde(flatten)]
    tiles: TileSet,
}

impl TileSet {
    /// A tile set cutting an image of `width` by `height` pixels into tiles of `tile_size`; a part
    /// tile at the right or bottom edge is left out.
    pub fn cut(image: &str, width: u32, height: u32, tile_size: [u32; 2]) -> Result<Self, String> {
        if tile_size.contains(&0) {
            return Err("the tile size must be at least 1 by 1 pixel".to_owned());
        }
        let (columns, rows) = (width / tile_size[0], height / tile_size[1]);
        if columns == 0 || rows == 0 {
            return Err(format!("a {width} by {height} image holds no tile of {} by {} pixels", tile_size[0], tile_size[1]));
        }
        let tiles = Self {
            image: image.to_owned(),
            normal: String::new(),
            clips: Vec::new(),
            pivot: centre(),
            pixels_per_unit: 0.0,
            sequence: None,
            tile_size,
            columns: columns.min(MAX_TILES_ACROSS),
            rows: rows.min(MAX_TILES_ACROSS),
            solid: Vec::new(),
        };
        tiles.validate()?;
        Ok(tiles)
    }

    /// How many tiles it has.
    pub fn count(&self) -> u32 {
        self.columns * self.rows
    }

    /// Whether tile `tile` is solid.
    pub fn is_solid(&self, tile: u32) -> bool {
        self.solid.binary_search(&tile).is_ok()
    }

    /// The part of the image tile `tile` shows: offset x and y, then width and height, in texture
    /// coordinates; `None` for a tile past the last.
    pub fn uv_rect(&self, tile: u32) -> Option<[f32; 4]> {
        (tile < self.count()).then(|| {
            let (w, h) = (1.0 / self.columns as f32, 1.0 / self.rows as f32);
            [(tile % self.columns) as f32 * w, (tile / self.columns) as f32 * h, w, h]
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        crate::components::file_field("image", &self.image, &["png", "jpg", "jpeg"])?;
        if self.image.is_empty() {
            return Err("a tile set needs an image".to_owned());
        }
        crate::components::file_field("normal", &self.normal, &["png", "jpg", "jpeg"])?;
        if self.tile_size.iter().any(|s| !(1..=8192).contains(s)) {
            return Err("tileSize must be 1 to 8192 pixels each way".to_owned());
        }
        if !(1..=MAX_TILES_ACROSS).contains(&self.columns) || !(1..=MAX_TILES_ACROSS).contains(&self.rows) {
            return Err(format!("columns and rows must be 1 to {MAX_TILES_ACROSS}"));
        }
        if self.solid.iter().any(|t| *t >= self.count()) {
            return Err(format!("solid names a tile past the last ({})", self.count() - 1));
        }
        if !self.solid.windows(2).all(|w| w[0] < w[1]) {
            return Err("solid must list each tile once, in increasing order".to_owned());
        }
        // Its clips follow a Sprite Animation's rules, and name its own tiles.
        let as_animation = crate::components::SpriteAnimation { clips: self.clips.clone(), ..Default::default() };
        crate::components::SceneComponent::validate(&as_animation)?;
        if self.clips.iter().flat_map(|c| &c.frames).any(|f| *f >= self.count()) {
            return Err(format!("a clip names a tile past the last ({})", self.count() - 1));
        }
        if !self.pivot.iter().all(|c| c.is_finite() && (-100.0..=100.0).contains(c)) {
            return Err("pivot must be two finite shares of a tile, -100 to 100".to_owned());
        }
        let most = crate::components::MAX_PIXELS_PER_UNIT;
        if !(self.pixels_per_unit.is_finite() && (0.0..=most).contains(&self.pixels_per_unit)) {
            return Err(format!("pixelsPerUnit must be 0 (not set) to {most}"));
        }
        if let Some(source) = &self.sequence {
            if source.from.is_empty() || source.from.len() > 1024 || source.from.chars().any(char::is_control) {
                return Err("sequence.from must be a path of 1 to 1024 bytes".to_owned());
            }
            if !(source.rate.is_finite() && source.rate > 0.0 && source.rate <= crate::components::MAX_FRAME_RATE) {
                return Err("sequence.rate must be more than 0 frames a second".to_owned());
            }
            if !source.pivot.iter().all(|c| c.is_finite() && (-10.0..=10.0).contains(c)) {
                return Err("sequence.pivot must be two finite shares of a frame".to_owned());
            }
        }
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let file = TileSetFile { format: FORMAT.to_owned(), version: VERSION, tiles: self.clone() };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: TileSetFile = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != FORMAT {
            return Err(SceneError::Format(format!("not a tile set file (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported tile set version {}", file.version)));
        }
        file.tiles.validate().map_err(SceneError::Format)?;
        Ok(file.tiles)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_text(&text)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        let tmp = path.with_extension("btileset.tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| SceneError::Io(format!("cannot write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path).map_err(|e| SceneError::Io(format!("cannot replace {}: {e}", path.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_image_numbers_its_tiles_across_then_down_and_reads_back() {
        let tiles = TileSet::cut("tiles.png", 70, 33, [16, 16]).unwrap();
        assert_eq!((tiles.columns, tiles.rows), (4, 2), "part tiles at the edges are left out");
        let third = tiles.uv_rect(5).unwrap();
        assert!(third[0] > 0.0 && third[1] > 0.0, "tile 5 is on the second row, past the first column: {third:?}");
        assert!(tiles.uv_rect(8).is_none(), "there is no ninth tile");
        let solid = TileSet { solid: vec![1, 5], ..tiles };
        assert_eq!(TileSet::from_text(&solid.to_text()).unwrap(), solid);
        assert!(solid.is_solid(5) && !solid.is_solid(4));
        for bad in
            [TileSet { solid: vec![9], ..solid.clone() }, TileSet { solid: vec![5, 1], ..solid.clone() }, TileSet { image: String::new(), ..solid.clone() }]
        {
            assert!(TileSet::from_text(&bad.to_text()).is_err(), "refused: {bad:?}");
        }
        assert!(TileSet::cut("tiles.png", 8, 8, [16, 16]).is_err(), "an image smaller than a tile");
    }

    #[test]
    fn painting_in_any_order_keeps_a_map_valid_and_reads_back() {
        use crate::components::{SceneComponent, TileMap};
        let mut map = TileMap::default();
        for (x, y, tile) in [(3, 1, 2), (-4, 1, 0), (0, -2, 7), (3, 1, 5), (1, 1, 1)] {
            assert!(map.paint(x, y, Some(tile)));
        }
        assert!(map.paint(1, 1, None), "emptying a cell");
        assert!(map.validate().is_ok(), "{:?}", map.cells);
        assert_eq!((map.tile(3, 1), map.tile(1, 1), map.tile(-4, 1)), (Some(5), None, Some(0)), "the last paint wins; emptied cells read empty");
        assert_eq!(map.cells.len(), 3);
        assert!(!map.paint(crate::components::MAX_TILE_REACH + 1, 0, Some(1)), "out of reach");
        map.cell_size = [0.5, 2.0];
        assert_eq!(map.cell_at(-0.1, 3.9), (-1, 1), "a point's cell, below and left of the origin too");
    }
}

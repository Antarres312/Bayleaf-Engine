//! Tile sets (`.btileset`): an image cut into a grid of equal tiles, numbered left to right and top
//! to bottom from 0, and which of them are solid (2D Physics gives a Tile Map's solid tiles
//! colliders). A Tile Map component names one and lays its tiles on a grid of cells. Its normal map,
//! cut the same way, says which way each pixel faces for 2D lights. A sprite sheet is a tile set
//! with clips of its tiles, a pivot and a size in pixels per unit, which a Sprite Animation without
//! clips of its own plays; one made from an art tool's numbered frames remembers where they are.
//! Its joined groups are tiles a Tile Map picks by their neighbours (see
//! [`crate::tile_grid::paint_joined`]), and its animated tiles show other tiles in turn.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::components::SpriteClip;

/// File extension of tile sets.
pub const EXTENSION: &str = "btileset";
/// `format` of tile set files.
pub const FORMAT: &str = "bayleaf.tileset";
/// Current tile set file version: 4 added joined groups (`groups`) and animated tiles (`animated`);
/// 5 one-way tiles (`oneWay`), hexagonal groups (`hex`), groups' variants and the groups they join
/// (`variants`, `joins`).
pub const VERSION: u32 = 5;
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
    /// Solid tiles that are solid from one side only, by tile in increasing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub one_way: Vec<OneWayTile>,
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
    /// Groups of tiles that join up: painting with one picks, for each cell, the tile whose edges
    /// and corners match its neighbours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<TileGroup>,
    /// Tiles that show other tiles in turn, by the tile painted, in increasing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animated: Vec<TileAnimation>,
}

/// A solid tile that bodies pass from every side but one, as a one-way Collider 2D: they land on
/// its solid side and pass through it from the others.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OneWayTile {
    pub tile: u32,
    /// Degrees counter-clockwise its solid side is turned from the tile's top.
    #[serde(default)]
    pub angle: f32,
}

impl OneWayTile {
    /// The way its solid side faces, in the map's own X and Y, at unit length.
    pub fn solid_side(&self) -> [f64; 2] {
        let (sin, cos) = f64::from(self.angle).to_radians().sin_cos();
        [-sin, cos]
    }
}

/// Which neighbours a joined group's tiles tell apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinKind {
    /// The four side by side: 16 tiles.
    #[default]
    Sides,
    /// The four sides and the four corners, a corner only where both sides beside it join: 47
    /// tiles.
    SidesAndCorners,
    /// The six sides of a hexagon, for hexagonal grids: 64 tiles. The bits go counter-clockwise
    /// round the cell from the first side right of its middle: on a pointy-top grid east (1),
    /// north-east (2), north-west (4), west (8), south-west (16), south-east (32); on a flat-top
    /// grid north-east (1), north (2), north-west (4), south-west (8), south (16), south-east (32).
    Hex,
}

/// The bits of a joined group's pattern, one for each neighbour of a cell in the order of
/// [`crate::tile_grid::AROUND`]: north (+y), north-east, east, south-east, south, south-west,
/// west, north-west.
pub const NORTH: u32 = 1;
pub const NORTH_EAST: u32 = 2;
pub const EAST: u32 = 4;
pub const SOUTH_EAST: u32 = 8;
pub const SOUTH: u32 = 16;
pub const SOUTH_WEST: u32 = 32;
pub const WEST: u32 = 64;
pub const NORTH_WEST: u32 = 128;
/// Each corner with the two sides beside it.
const CORNERS: [(u32, u32, u32); 4] = [(NORTH_EAST, NORTH, EAST), (SOUTH_EAST, SOUTH, EAST), (SOUTH_WEST, SOUTH, WEST), (NORTH_WEST, NORTH, WEST)];

impl JoinKind {
    /// `pattern` without the neighbours this kind does not tell apart: corners for
    /// [`JoinKind::Sides`], and corners whose sides do not both join.
    pub fn reduce(self, pattern: u32) -> u32 {
        if self == JoinKind::Hex {
            return pattern & 0x3f;
        }
        let mut pattern = pattern & 0xff;
        for (corner, a, b) in CORNERS {
            if self == JoinKind::Sides || pattern & (a | b) != a | b {
                pattern &= !corner;
            }
        }
        pattern
    }

    /// Every pattern this kind tells apart, in increasing order: 16, 47 or 64.
    pub fn patterns(self) -> Vec<u32> {
        (0..256).filter(|p| self.reduce(*p) == *p).collect()
    }

    /// Whether its groups paint on `grid`: hexagons on hexagonal grids, the others on grids of
    /// eight neighbours.
    pub fn fits(self, grid: crate::components::TileGrid) -> bool {
        use crate::components::TileGrid;
        let hexagonal = matches!(grid, TileGrid::HexPointyTop | TileGrid::HexFlatTop);
        (self == JoinKind::Hex) == hexagonal
    }
}

/// Most variants a joined group has.
pub const MAX_VARIANTS: usize = 4096;
/// Heaviest a variant's weight is, against its pattern's own tile's 1.
pub const MAX_WEIGHT: f32 = 1000.0;

/// A tile a joined group shows now and then in place of a pattern's own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileVariant {
    pub pattern: u32,
    pub tile: u32,
    /// How often it shows against the pattern's own tile, which weighs 1.
    pub weight: f32,
}

/// A share from 0 up to 1 that cell (x, y) always gets, and its neighbours seldom share: which of
/// a pattern's variants it shows.
pub fn cell_share(x: i32, y: i32) -> f64 {
    let mut h = (u64::from(x as u32) << 32) | u64::from(y as u32);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Most joined groups a tile set has.
pub const MAX_GROUPS: usize = 64;
/// Most animated tiles a tile set has.
pub const MAX_ANIMATED: usize = 4096;
/// Most frames an animated tile shows.
pub const MAX_TILE_FRAMES: usize = 256;
/// Longest a frame of an animated tile shows, in seconds.
pub const MAX_FRAME_SECONDS: f32 = 3600.0;

/// A joined group: its tiles by the pattern of neighbours each is for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileGroup {
    pub name: String,
    pub kind: JoinKind,
    /// `[pattern, tile]` pairs, by pattern in increasing order, each once; a pattern without a
    /// tile of its own shows the tile of the nearest one.
    pub tiles: Vec<[u32; 2]>,
    /// Other tiles shown now and then in place of a pattern's own, by pattern in increasing order:
    /// each cell picks one by its weight, the same each time it is painted (version 5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<TileVariant>,
    /// Other groups of the set whose tiles count as this group's around its cells, so it joins
    /// them without an edge (grass running into water); by name (version 5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<String>,
}

impl TileGroup {
    /// A group laid out the usual way: its kind's patterns in increasing order, on the tiles from
    /// `first` on. `None` when they run past the last of `count` tiles.
    pub fn laid_out(name: &str, kind: JoinKind, first: u32, count: u32) -> Option<Self> {
        let patterns = kind.patterns();
        (u64::from(first) + patterns.len() as u64 <= u64::from(count)).then(|| Self {
            name: name.to_owned(),
            kind,
            tiles: patterns.into_iter().zip(first..).map(|(pattern, tile)| [pattern, tile]).collect(),
            variants: Vec::new(),
            joins: Vec::new(),
        })
    }

    /// Whether `tile` is one of the group's, a variant too.
    pub fn has(&self, tile: u32) -> bool {
        self.tiles.iter().any(|[_, t]| *t == tile) || self.variants.iter().any(|v| v.tile == tile)
    }

    /// The pattern whose tile stands for `pattern`: itself when the group has a tile for it, else
    /// the one differing in the fewest neighbours (the lowest of those).
    fn nearest(&self, pattern: u32) -> Option<[u32; 2]> {
        let wanted = self.kind.reduce(pattern);
        self.tiles.iter().min_by_key(|[p, _]| ((p ^ wanted).count_ones(), *p)).copied()
    }

    /// The tile for a cell whose neighbours of the group make `pattern`: the pattern's own, else
    /// that of the pattern differing in the fewest neighbours (the lowest of those); `None` for a
    /// group without tiles.
    pub fn pick(&self, pattern: u32) -> Option<u32> {
        self.nearest(pattern).map(|[_, tile]| tile)
    }

    /// As [`TileGroup::pick`], for cell (x, y): its pattern's own tile or one of the pattern's
    /// variants, by their weights against the own tile's 1, chosen by [`cell_share`] so the cell
    /// shows the same one whenever it is painted.
    pub fn pick_at(&self, pattern: u32, x: i32, y: i32) -> Option<u32> {
        let [found, own] = self.nearest(pattern)?;
        let start = self.variants.partition_point(|v| v.pattern < found);
        let variants = self.variants[start..].iter().take_while(|v| v.pattern == found);
        let total = 1.0 + variants.clone().map(|v| f64::from(v.weight)).sum::<f64>();
        let mut left = cell_share(x, y) * total - 1.0;
        if left < 0.0 {
            return Some(own);
        }
        for variant in variants {
            left -= f64::from(variant.weight);
            if left < 0.0 {
                return Some(variant.tile);
            }
        }
        Some(own)
    }

    fn validate(&self, count: u32) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.len() > 64 || self.name.chars().any(char::is_control) {
            return Err("a group needs a name of 1 to 64 bytes".to_owned());
        }
        if self.tiles.is_empty() {
            return Err(format!("the group {} has no tiles", self.name));
        }
        if let Some([pattern, _]) = self.tiles.iter().find(|[p, _]| self.kind.reduce(*p) != *p) {
            return Err(format!("the group {} has a pattern its kind does not tell apart: {pattern}", self.name));
        }
        if !self.tiles.windows(2).all(|w| w[0][0] < w[1][0]) {
            return Err(format!("the group {} must list each pattern once, in increasing order", self.name));
        }
        if self.tiles.iter().any(|[_, tile]| *tile >= count) || self.variants.iter().any(|v| v.tile >= count) {
            return Err(format!("the group {} names a tile past the last ({})", self.name, count - 1));
        }
        if self.variants.len() > MAX_VARIANTS {
            return Err(format!("the group {} has more than {MAX_VARIANTS} variants", self.name));
        }
        if !self.variants.windows(2).all(|w| w[0].pattern <= w[1].pattern) {
            return Err(format!("the group {} must list its variants by pattern, in increasing order", self.name));
        }
        if let Some(v) = self.variants.iter().find(|v| self.tiles.binary_search_by_key(&v.pattern, |[p, _]| *p).is_err()) {
            return Err(format!("a variant of the group {} is for the pattern {}, which has no tile of its own", self.name, v.pattern));
        }
        if !self.variants.iter().all(|v| v.weight.is_finite() && v.weight > 0.0 && v.weight <= MAX_WEIGHT) {
            return Err(format!("a variant's weight must be more than 0 and at most {MAX_WEIGHT}"));
        }
        if self.joins.len() > MAX_GROUPS {
            return Err(format!("the group {} joins at most {MAX_GROUPS} groups", self.name));
        }
        Ok(())
    }
}

/// A tile that shows other tiles in turn wherever it is painted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileAnimation {
    /// The tile painted.
    pub tile: u32,
    pub frames: Vec<TileFrame>,
}

/// One frame of an animated tile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TileFrame {
    /// The tile shown.
    pub tile: u32,
    /// How long it shows.
    pub seconds: f32,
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
            groups: Vec::new(),
            animated: Vec::new(),
            tile_size,
            columns: columns.min(MAX_TILES_ACROSS),
            rows: rows.min(MAX_TILES_ACROSS),
            solid: Vec::new(),
            one_way: Vec::new(),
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

    /// How tile `tile` is solid from one side only; `None` when it is solid from every side, or
    /// not solid.
    pub fn one_way(&self, tile: u32) -> Option<&OneWayTile> {
        self.one_way.binary_search_by_key(&tile, |o| o.tile).ok().map(|i| &self.one_way[i])
    }

    /// The joined group named `name`.
    pub fn group(&self, name: &str) -> Option<&TileGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// The first joined group `tile` is of.
    pub fn group_of(&self, tile: u32) -> Option<&TileGroup> {
        self.groups.iter().find(|g| g.has(tile))
    }

    /// The frames tile `tile` shows in turn; `None` when it is not animated.
    pub fn animation(&self, tile: u32) -> Option<&TileAnimation> {
        self.animated.binary_search_by_key(&tile, |a| a.tile).ok().map(|i| &self.animated[i])
    }

    /// The tile shown where `tile` is painted, `seconds` after its animation started: itself when
    /// it is not animated.
    pub fn shown(&self, tile: u32, seconds: f32) -> u32 {
        let Some(animation) = self.animation(tile) else { return tile };
        let first = animation.frames.first().map_or(tile, |f| f.tile);
        let length: f32 = animation.frames.iter().map(|f| f.seconds).sum();
        if !(length.is_finite() && length > 0.0 && seconds.is_finite()) {
            return first;
        }
        let mut left = seconds.rem_euclid(length);
        for frame in &animation.frames {
            if left < frame.seconds {
                return frame.tile;
            }
            left -= frame.seconds;
        }
        animation.frames.last().map_or(first, |f| f.tile)
    }

    /// The shortest frame of its animated tiles that change, in seconds; `None` when none does.
    pub fn shortest_frame(&self) -> Option<f32> {
        self.animated.iter().filter(|a| a.frames.len() > 1).flat_map(|a| a.frames.iter().map(|f| f.seconds)).reduce(f32::min)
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
        if !self.one_way.windows(2).all(|w| w[0].tile < w[1].tile) {
            return Err("oneWay must list each tile once, in increasing order".to_owned());
        }
        if let Some(o) = self.one_way.iter().find(|o| !self.is_solid(o.tile)) {
            return Err(format!("the one-way tile {} must be solid too", o.tile));
        }
        if !self.one_way.iter().all(|o| o.angle.is_finite() && o.angle.abs() <= 360.0) {
            return Err("a one-way tile's angle must be -360 to 360 degrees".to_owned());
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
        if self.groups.len() > MAX_GROUPS {
            return Err(format!("a tile set has at most {MAX_GROUPS} groups"));
        }
        for (i, group) in self.groups.iter().enumerate() {
            group.validate(self.count())?;
            if self.groups[..i].iter().any(|g| g.name == group.name) {
                return Err(format!("two groups are named {}", group.name));
            }
            for (j, other) in group.joins.iter().enumerate() {
                if *other == group.name || self.group(other).is_none() || group.joins[..j].contains(other) {
                    return Err(format!("the group {} joins {other}: name another group of the set, once", group.name));
                }
            }
        }
        if self.animated.len() > MAX_ANIMATED {
            return Err(format!("a tile set has at most {MAX_ANIMATED} animated tiles"));
        }
        if !self.animated.windows(2).all(|w| w[0].tile < w[1].tile) {
            return Err("animated must list each tile once, in increasing order".to_owned());
        }
        for animation in &self.animated {
            if animation.tile >= self.count() || animation.frames.iter().any(|f| f.tile >= self.count()) {
                return Err(format!("an animated tile names a tile past the last ({})", self.count() - 1));
            }
            if !(1..=MAX_TILE_FRAMES).contains(&animation.frames.len()) {
                return Err(format!("an animated tile shows 1 to {MAX_TILE_FRAMES} frames"));
            }
            if !animation.frames.iter().all(|f| f.seconds.is_finite() && f.seconds > 0.0 && f.seconds <= MAX_FRAME_SECONDS) {
                return Err(format!("each frame of an animated tile shows for more than 0 and at most {MAX_FRAME_SECONDS} seconds"));
            }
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
            assert!(map.paint(0, x, y, Some(tile)));
        }
        assert!(map.paint(0, 1, 1, None), "emptying a cell");
        assert!(map.validate().is_ok(), "{:?}", map.tile_layers);
        assert_eq!((map.tile(0, 3, 1), map.tile(0, 1, 1), map.tile(0, -4, 1)), (Some(5), None, Some(0)), "the last paint wins; emptied cells read empty");
        assert_eq!(map.cell_count(), 3);
        assert!(!map.paint(0, crate::components::MAX_TILE_REACH + 1, 0, Some(1)), "out of reach");
        assert!(!map.paint(1, 0, 0, Some(1)), "a layer the map does not have");
        map.cell_size = [0.5, 2.0];
        assert_eq!(map.cell_at(-0.1, 3.9), (-1, 1), "a point's cell, below and left of the origin too");
    }

    #[test]
    fn an_older_map_s_cells_read_as_its_one_layer_and_layers_paint_apart() {
        use crate::components::{SceneComponent, TileLayer, TileMap};
        let older: TileMap =
            serde_json::from_value(serde_json::json!({"tileSet": "", "cellSize": [1, 1], "color": [1, 1, 1, 1], "cells": [[0, 0, 2], [1, 0, 3]]})).unwrap();
        assert_eq!(older.tile_layers.len(), 1);
        assert_eq!((older.tile(0, 0, 0), older.tile(0, 1, 0)), (Some(2), Some(3)));
        let written = serde_json::to_value(&older).unwrap();
        assert!(written.get("cells").is_none() && written["tileLayers"][0]["cells"] == serde_json::json!([[0, 0, 2], [1, 0, 3]]), "{written}");
        let both = serde_json::json!({"tileSet": "", "cellSize": [1, 1], "color": [1, 1, 1, 1], "cells": [], "tileLayers": []});
        assert!(serde_json::from_value::<TileMap>(both).is_err(), "not both ways at once");

        let mut map = older;
        map.tile_layers.push(TileLayer::new("Trees", Vec::new()));
        assert!(map.paint(1, 0, 0, Some(9)));
        assert_eq!((map.tile(0, 0, 0), map.tile(1, 0, 0)), (Some(2), Some(9)), "each layer keeps its own cell");
        assert!(map.validate().is_ok());
        map.tile_layers[1].name = map.tile_layers[0].name.clone();
        assert!(map.validate().is_err(), "two layers of one name");
        map.tile_layers.clear();
        assert!(map.validate().is_err(), "a map without layers");
    }

    fn set_with_group(kind: JoinKind) -> TileSet {
        let mut set = TileSet::cut("tiles.png", 8 * 16, 8 * 16, [16, 16]).unwrap();
        set.groups.push(TileGroup::laid_out("Grass", kind, 10, set.count()).unwrap());
        set
    }

    #[test]
    fn a_group_of_each_kind_tells_its_patterns_apart_and_picks_the_nearest_for_a_missing_one() {
        assert_eq!(JoinKind::Sides.patterns().len(), 16);
        assert_eq!(JoinKind::SidesAndCorners.patterns().len(), 47);
        let set = set_with_group(JoinKind::SidesAndCorners);
        assert!(TileSet::from_text(&set.to_text()).is_ok(), "a laid-out group reads back");
        let group = set.group("Grass").unwrap();
        // A lone corner without its sides does not count.
        assert_eq!(group.pick(NORTH_EAST), group.pick(0));
        assert_ne!(group.pick(NORTH | EAST | NORTH_EAST), group.pick(NORTH | EAST), "a corner between two joined sides does");
        let sides = set_with_group(JoinKind::Sides);
        let group = sides.group("Grass").unwrap();
        assert_eq!(group.pick(NORTH | EAST | NORTH_EAST), group.pick(NORTH | EAST), "the sides kind sees no corners");
        let mut partial = group.clone();
        partial.tiles.retain(|[p, _]| *p == 0 || *p == NORTH | SOUTH);
        assert_eq!(partial.pick(NORTH | SOUTH | EAST), partial.pick(NORTH | SOUTH), "the nearest pattern stands in for one it lacks");
        assert!(TileGroup::laid_out("Too many", JoinKind::SidesAndCorners, 20, 64).is_none(), "47 tiles from 20 pass the 64th");
        for bad in [
            TileGroup { tiles: vec![[NORTH_EAST, 0]], ..group.clone() },
            TileGroup { tiles: vec![[4, 0], [1, 1]], ..group.clone() },
            TileGroup { tiles: vec![[1, 64]], ..group.clone() },
            TileGroup { tiles: Vec::new(), ..group.clone() },
            TileGroup { name: String::new(), ..group.clone() },
        ] {
            let set = TileSet { groups: vec![bad.clone()], ..sides.clone() };
            assert!(set.validate().is_err(), "refused: {bad:?}");
        }
    }

    #[test]
    fn painting_a_group_joins_cells_to_their_neighbours_and_erasing_unjoins_them() {
        use crate::components::TileMap;
        use crate::tile_grid::paint_joined;
        let set = set_with_group(JoinKind::Sides);
        let group = set.group("Grass").unwrap();
        let mut map = TileMap::default();
        let row: Vec<[i32; 2]> = (0..3).map(|x| [x, 0]).collect();
        assert_eq!(paint_joined(&mut map, 0, &set, Some(group), &row), Ok(3));
        let tile = |map: &TileMap, x| map.tile(0, x, 0);
        assert_eq!(tile(&map, 0), group.pick(EAST), "the left end joins only east");
        assert_eq!(tile(&map, 1), group.pick(EAST | WEST));
        assert_eq!(tile(&map, 2), group.pick(WEST));
        // A cell painted above the middle joins it, and the middle now joins north too.
        assert_eq!(paint_joined(&mut map, 0, &set, Some(group), &[[1, 1]]), Ok(2));
        assert_eq!(map.tile(0, 1, 1), group.pick(SOUTH));
        assert_eq!(tile(&map, 1), group.pick(NORTH | EAST | WEST));
        // Erasing the right end turns its neighbour back.
        assert_eq!(paint_joined(&mut map, 0, &set, None, &[[2, 0]]), Ok(2));
        assert_eq!((tile(&map, 2), tile(&map, 1)), (None, group.pick(NORTH | WEST)));
        // A tile of no group beside them is left alone, and does not join.
        map.paint(0, -1, 0, Some(0));
        assert_eq!(paint_joined(&mut map, 0, &set, Some(group), &[[0, 0]]), Ok(0), "painted again, nothing changes");
        assert_eq!(map.tile(0, -1, 0), Some(0));
        let mut hex = TileMap { grid: crate::components::TileGrid::HexFlatTop, ..TileMap::default() };
        assert!(paint_joined(&mut hex, 0, &set, Some(group), &row).is_err(), "not on a grid of six neighbours");
        assert!(paint_joined(&mut map, 3, &set, Some(group), &row).is_err(), "not on a layer the map does not have");
    }

    #[test]
    fn a_hexagonal_group_joins_the_six_cells_around_each_on_both_hexagonal_grids_only() {
        use crate::components::{TileGrid, TileMap};
        use crate::tile_grid::{centre, neighbours, paint_joined};
        let mut set = TileSet::cut("tiles.png", 8 * 16, 8 * 16, [16, 16]).unwrap();
        set.groups.push(TileGroup::laid_out("Hills", JoinKind::Hex, 0, set.count()).unwrap());
        assert_eq!(JoinKind::Hex.patterns().len(), 64);
        let group = set.group("Hills").unwrap();
        // Each neighbour's middle lies a cell's width or so away, all round, counter-clockwise.
        for grid in [TileGrid::HexPointyTop, TileGrid::HexFlatTop] {
            for (x, y) in [(0, 0), (3, 1), (-2, -3)] {
                let middle = centre(grid, [1.0, 1.0], x, y);
                let turns: Vec<f32> = neighbours(grid, x, y)
                    .into_iter()
                    .map(|(nx, ny)| {
                        let m = centre(grid, [1.0, 1.0], nx, ny);
                        assert!((m[0] - middle[0]).hypot(m[1] - middle[1]) < 1.01, "{grid:?}: ({nx}, {ny}) is beside ({x}, {y})");
                        (m[1] - middle[1]).atan2(m[0] - middle[0]).rem_euclid(std::f32::consts::TAU)
                    })
                    .collect();
                assert!(turns.windows(2).all(|w| w[0] < w[1]), "{grid:?}: counter-clockwise from the first right of the middle: {turns:?}");
            }
        }
        let mut map = TileMap { grid: TileGrid::HexPointyTop, ..TileMap::default() };
        assert_eq!(paint_joined(&mut map, 0, &set, Some(group), &[[0, 0], [1, 0]]), Ok(2));
        assert_eq!((map.tile(0, 0, 0), map.tile(0, 1, 0)), (group.pick(1), group.pick(8)), "east and west of each other");
        // Above and right of (0, 0) on an even row is (0, 1).
        paint_joined(&mut map, 0, &set, Some(group), &[[0, 1]]).unwrap();
        assert_eq!(map.tile(0, 0, 0), group.pick(1 | 2), "it now joins north-east too");
        assert_eq!(map.tile(0, 0, 1), group.pick(16 | 32), "the new cell joins both below it");
        assert_eq!(map.tile(0, 1, 0), group.pick(4 | 8));
        let mut square = TileMap::default();
        assert!(paint_joined(&mut square, 0, &set, Some(group), &[[0, 0]]).is_err(), "hexagons do not paint on a square grid");
    }

    #[test]
    fn a_pattern_s_variants_show_by_weight_the_same_at_a_cell_each_time() {
        use crate::components::TileMap;
        use crate::tile_grid::paint_joined;
        let mut set = set_with_group(JoinKind::Sides);
        let own = set.groups[0].pick(0).unwrap();
        set.groups[0].variants = vec![TileVariant { pattern: 0, tile: 60, weight: 1.0 }, TileVariant { pattern: 0, tile: 61, weight: 2.0 }];
        assert!(set.validate().is_ok());
        let group = set.group("Grass").unwrap();
        // Lone cells, two apart, so each has no neighbour of the group.
        let cells: Vec<[i32; 2]> = (0..300).map(|i| [(i % 30) * 2, (i / 30) * 2]).collect();
        let mut map = TileMap::default();
        paint_joined(&mut map, 0, &set, Some(group), &cells).unwrap();
        let count = |tile| cells.iter().filter(|[x, y]| map.tile(0, *x, *y) == Some(tile)).count();
        let (a, b, c) = (count(own), count(60), count(61));
        assert_eq!(a + b + c, cells.len(), "every cell shows the pattern's tile or a variant");
        assert!(a > 20 && b > 20 && c > a && c > b, "about one in four, one in four and two in four: {a} {b} {c}");
        let before = map.clone();
        paint_joined(&mut map, 0, &set, Some(group), &cells).unwrap();
        assert_eq!(map, before, "painted again, each cell keeps its pick");
        assert!(group.has(61), "a variant is of the group, so it joins its neighbours");
        for bad in [
            vec![TileVariant { pattern: 0, tile: 60, weight: 0.0 }],
            vec![TileVariant { pattern: 0, tile: 999, weight: 1.0 }],
            vec![TileVariant { pattern: 4, tile: 60, weight: 1.0 }, TileVariant { pattern: 0, tile: 60, weight: 1.0 }],
        ] {
            let mut wrong = set.clone();
            wrong.groups[0].variants = bad.clone();
            assert!(wrong.validate().is_err(), "refused: {bad:?}");
        }
        let mut partial = set.clone();
        partial.groups[0].tiles.retain(|[p, _]| *p != 0);
        assert!(partial.validate().is_err(), "a variant of a pattern without a tile of its own");
    }

    #[test]
    fn a_group_that_joins_another_counts_its_tiles_as_its_own_around_it() {
        use crate::components::TileMap;
        use crate::tile_grid::paint_joined;
        let mut set = set_with_group(JoinKind::Sides);
        set.groups.push(TileGroup::laid_out("Water", JoinKind::Sides, 40, set.count()).unwrap());
        set.groups[0].joins = vec!["Water".to_owned()];
        assert!(set.validate().is_ok());
        let (grass, water) = (set.group("Grass").unwrap().clone(), set.group("Water").unwrap().clone());
        let mut map = TileMap::default();
        paint_joined(&mut map, 0, &set, Some(&water), &[[1, 0]]).unwrap();
        paint_joined(&mut map, 0, &set, Some(&grass), &[[0, 0]]).unwrap();
        assert_eq!(map.tile(0, 0, 0), grass.pick(EAST), "the grass runs on into the water");
        assert_eq!(map.tile(0, 1, 0), water.pick(0), "the water does not join the grass");
        paint_joined(&mut map, 0, &set, None, &[[1, 0]]).unwrap();
        assert_eq!(map.tile(0, 0, 0), grass.pick(0), "with the water gone, the grass ends");
        for joins in [vec!["Sand".to_owned()], vec!["Grass".to_owned()], vec!["Water".to_owned(), "Water".to_owned()]] {
            let mut wrong = set.clone();
            wrong.groups[0].joins = joins.clone();
            assert!(wrong.validate().is_err(), "refused: {joins:?}");
        }
    }

    #[test]
    fn an_animated_tile_shows_its_frames_in_turn_for_their_seconds() {
        let mut set = TileSet::cut("tiles.png", 64, 16, [16, 16]).unwrap();
        set.animated.push(TileAnimation { tile: 0, frames: vec![TileFrame { tile: 1, seconds: 0.5 }, TileFrame { tile: 2, seconds: 0.25 }] });
        assert_eq!(TileSet::from_text(&set.to_text()).unwrap(), set);
        let shown: Vec<u32> = [0.0, 0.49, 0.5, 0.74, 0.75, 1.3].iter().map(|t| set.shown(0, *t)).collect();
        assert_eq!(shown, [1, 1, 2, 2, 1, 2], "and over again");
        assert_eq!(set.shown(3, 0.6), 3, "a tile that is not animated shows itself");
        assert_eq!(set.shortest_frame(), Some(0.25));
        for bad in [
            TileAnimation { tile: 4, frames: vec![TileFrame { tile: 1, seconds: 1.0 }] },
            TileAnimation { tile: 0, frames: vec![TileFrame { tile: 9, seconds: 1.0 }] },
            TileAnimation { tile: 0, frames: vec![TileFrame { tile: 1, seconds: 0.0 }] },
            TileAnimation { tile: 0, frames: Vec::new() },
        ] {
            assert!(TileSet { animated: vec![bad.clone()], ..set.clone() }.validate().is_err(), "refused: {bad:?}");
        }
        let twice = TileSet { animated: vec![set.animated[0].clone(), set.animated[0].clone()], ..set.clone() };
        assert!(twice.validate().is_err(), "one tile animated twice");
        let older = set.to_text().replace(&format!("\"version\": {VERSION}"), "\"version\": 3");
        assert!(TileSet::from_text(&older).is_ok(), "an older file reads");
    }
}

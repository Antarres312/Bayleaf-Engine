//! Image streaming: a large image (more than [`STREAM_FROM`] pixels on its longer side) keeps on
//! the GPU only the sizes of it the frame needs. Each frame works out, from how large its objects
//! show on screen, the finest size each such image is seen at. An image goes on the GPU from that
//! size down (never larger than [`FIRST_SIDE`] until something needs more), a finer size is added
//! a frame at a time as the camera nears (within [`BYTES_PER_FRAME`]), and sizes nothing has
//! needed for [`KEEP_FRAMES`] frames are let go.

use std::collections::HashMap;

use bayleaf_core::math::Vec4Swizzles;

use crate::extract::{CameraView, DrawItem, item_bounds};

/// Images larger than this on their longer side stream.
pub const STREAM_FROM: u32 = 1024;

/// The largest side an image starts on the GPU with, when nothing needs it larger.
pub const FIRST_SIDE: u32 = 256;

/// Frames a finer size stays on the GPU after the last frame that needed it.
pub const KEEP_FRAMES: u32 = 120;

/// Most bytes of finer sizes written to the GPU in one frame (one image's step is always taken).
pub const BYTES_PER_FRAME: usize = 32 << 20;

/// An image as the GPU stores it: its formats (as stored, and as colour) and its sizes, largest
/// first, each as width, height and bytes.
pub(crate) struct ImageLevels {
    pub raw: wgpu::TextureFormat,
    pub color: wgpu::TextureFormat,
    pub levels: Vec<(u32, u32, Vec<u8>)>,
    /// Bytes are in 4 x 4 blocks: a size can start the GPU's copy only when its sides are
    /// multiples of 4.
    pub blocks: bool,
}

impl ImageLevels {
    /// Whether the GPU's copy may start at `level`.
    pub fn can_start_at(&self, level: usize) -> bool {
        self.levels.get(level).is_some_and(|(w, h, _)| !self.blocks || (w.is_multiple_of(4) && h.is_multiple_of(4)))
    }

    /// The finest level at or after `level` the GPU's copy can start at (`level` itself when it
    /// can; else the next coarser that can; else the largest).
    pub fn start_near(&self, level: usize) -> usize {
        (level..self.levels.len()).find(|l| self.can_start_at(*l)).or_else(|| (0..level).rev().find(|l| self.can_start_at(*l))).unwrap_or(0)
    }

    /// The bytes of the levels from `level` down.
    pub fn bytes_from(&self, level: usize) -> usize {
        self.levels.iter().skip(level).map(|(_, _, b)| b.len()).sum()
    }
}

/// A streaming image: its sizes on the CPU, the largest on the GPU, and the frames since a size
/// as fine as that was last needed.
pub(crate) struct Streamed {
    pub levels: ImageLevels,
    pub resident: usize,
    pub idle: u32,
}

impl Streamed {
    /// The level it starts at when nothing needs it larger: the first no larger than
    /// [`FIRST_SIDE`].
    pub fn first_level(&self) -> usize {
        let first = self.levels.levels.iter().position(|(w, h, _)| (*w).max(*h) <= FIRST_SIDE).unwrap_or(0);
        self.levels.start_near(first)
    }
}

/// Whether `image` streams.
pub fn streams(image: &bayleaf_assets::Image) -> bool {
    image.mipmaps && image.width.max(image.height) > STREAM_FROM
}

/// The finest level of an image `side` pixels on its longer side that `item` needs, as large as
/// it shows on a picture `height` pixels high: a level finer than its size on screen, so surfaces
/// seen at a slant or with their image repeated stay sharp. `None` when it is behind the camera.
pub fn level_needed(item: &DrawItem, camera: &CameraView, height: u32, side: u32) -> Option<usize> {
    let (center, radius) = item_bounds(std::iter::once(item))?;
    let clip = camera.view_proj() * center.extend(1.0);
    // Perspective: w is the distance ahead; orthographic: 1.
    let ahead = clip.w;
    if ahead + radius <= 0.0 {
        return None;
    }
    if ahead <= radius || !clip.xyz().is_finite() {
        return Some(0);
    }
    let pixels = radius * camera.proj.y_axis.y.abs() * height as f32 / ahead;
    if !(pixels.is_finite() && pixels > 0.0) {
        return Some(0);
    }
    let level = (side as f32 / pixels).log2().floor() - 1.0;
    Some(if level.is_finite() && level > 0.0 { level as usize } else { 0 })
}

/// The finest level each streaming image is needed at this frame, by image id.
pub(crate) fn levels_needed(items: &[DrawItem], camera: &CameraView, height: u32, streamed: &HashMap<u64, Streamed>) -> HashMap<u64, usize> {
    let mut needed: HashMap<u64, usize> = HashMap::new();
    for item in items {
        for image in item.textures.iter().flatten() {
            if !streamed.contains_key(&image.id) && !streams(image) {
                continue;
            }
            if let Some(level) = level_needed(item, camera, height, image.width.max(image.height)) {
                needed.entry(image.id).and_modify(|l| *l = (*l).min(level)).or_insert(level);
            }
        }
    }
    needed
}

/// What to do with a streaming image this frame: the level its GPU copy should start at, if it
/// should change. Finer by one level a frame while `budget` (bytes left this frame, from
/// [`BYTES_PER_FRAME`]) lasts, the frame's first step always; coarser, back to what is needed (no
/// coarser than it started), once nothing has needed it for [`KEEP_FRAMES`] frames.
pub(crate) fn next_level(streamed: &mut Streamed, needed: Option<usize>, budget: &mut usize) -> Option<usize> {
    let wanted = streamed.levels.start_near(needed.unwrap_or(usize::MAX).min(streamed.first_level()));
    if wanted < streamed.resident {
        streamed.idle = 0;
        let step = (wanted..streamed.resident).rev().find(|l| streamed.levels.can_start_at(*l))?;
        let bytes = streamed.levels.bytes_from(step);
        if bytes > *budget && *budget < BYTES_PER_FRAME {
            return None;
        }
        *budget = budget.saturating_sub(bytes);
        return Some(step);
    }
    if wanted == streamed.resident {
        streamed.idle = 0;
        return None;
    }
    streamed.idle += 1;
    (streamed.idle > KEEP_FRAMES).then(|| {
        streamed.idle = 0;
        wanted
    })
}

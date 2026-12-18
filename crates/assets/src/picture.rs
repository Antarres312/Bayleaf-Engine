//! Camera Pictures (`.bpicture`): a picture a camera draws into instead of the screen (a Camera
//! Picture component on the camera names the file), which materials' Image nodes, sprites and
//! interface images show as they would an image file. The file holds only the picture's size; the
//! pixels are drawn on the GPU while the game or the editor draws, never read from the file.
//!
//! Read as an image ([`crate::load_image`]), the file gives a stand-in of one black pixel, the
//! picture's look wherever no camera draws it; the renderer puts the drawn picture in its place.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Image;

/// File extension of Camera Pictures.
pub const EXTENSION: &str = "bpicture";
/// `format` of Camera Picture files.
pub const FORMAT: &str = "bayleaf.picture";
/// Current Camera Picture file version.
pub const VERSION: u32 = 1;
/// The narrowest a picture may be, in pixels.
pub const MIN_SIDE: u32 = 16;
/// The widest a picture may be, in pixels: each one drawn costs a picture of this size more a frame.
pub const MAX_SIDE: u32 = 2048;
/// A new picture's width and height.
pub const DEFAULT_SIDE: u32 = 512;
/// Largest Camera Picture file read, in bytes: it holds a few numbers.
const MAX_FILE_BYTES: u64 = 64 << 10;

/// The file extensions a field that shows an image may name: the images, and Camera Pictures.
pub const SHOWN_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "exr", EXTENSION];

/// A Camera Picture's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureFile {
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    format: String,
    version: u32,
    width: u32,
    height: u32,
}

impl Default for PictureFile {
    fn default() -> Self {
        Self { width: DEFAULT_SIDE, height: DEFAULT_SIDE }
    }
}

impl PictureFile {
    /// A picture `width` × `height` pixels, each from [`MIN_SIDE`] to [`MAX_SIDE`].
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let picture = Self { width, height };
        picture.validate()?;
        Ok(picture)
    }

    pub fn validate(&self) -> Result<(), String> {
        if [self.width, self.height].iter().all(|side| (MIN_SIDE..=MAX_SIDE).contains(side)) {
            Ok(())
        } else {
            Err(format!("a Camera Picture's width and height must be between {MIN_SIDE} and {MAX_SIDE} pixels"))
        }
    }

    pub fn to_text(&self) -> String {
        let stored = Stored { format: FORMAT.to_owned(), version: VERSION, width: self.width, height: self.height };
        let mut text = serde_json::to_string_pretty(&stored).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let stored: Stored = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if stored.format != FORMAT {
            return Err(format!("not a Camera Picture file (format \"{}\")", stored.format));
        }
        if !(1..=VERSION).contains(&stored.version) {
            return Err(format!("unsupported Camera Picture version {}", stored.version));
        }
        Self::new(stored.width, stored.height)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let size = bayleaf_core::files::len(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if size > MAX_FILE_BYTES {
            return Err(format!("{} is larger than {} KiB", path.display(), MAX_FILE_BYTES >> 10));
        }
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let tmp = path.with_extension("bpicture.tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
    }
}

/// Whether `path` names a Camera Picture (by its extension).
pub fn is_picture(path: impl AsRef<Path>) -> bool {
    path.as_ref().extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// The stand-in a Camera Picture reads as, as an image of id `id`: one opaque black pixel, without
/// smaller copies.
pub(crate) fn stand_in(id: u64) -> Image {
    Image { mipmaps: false, ..Image::new(id, 1, 1, vec![0, 0, 0, 255]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_file_keeps_its_size_and_refuses_sizes_out_of_range() {
        let picture = PictureFile::new(320, 180).unwrap();
        assert_eq!(PictureFile::from_text(&picture.to_text()).unwrap(), picture);
        for (width, height) in [(MIN_SIDE - 1, 64), (64, MAX_SIDE + 1), (0, 0)] {
            assert!(PictureFile::new(width, height).is_err(), "{width} x {height}");
        }
        let wrong = picture.to_text().replace(FORMAT, "bayleaf.post");
        assert!(PictureFile::from_text(&wrong).is_err(), "another kind of file");
        let newer = picture.to_text().replace("\"version\": 1", "\"version\": 2");
        assert!(PictureFile::from_text(&newer).is_err(), "a newer version");
    }
}

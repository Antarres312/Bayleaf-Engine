//! Image sequences: the numbered images an art tool renders an animation to (`walk_0001.png`,
//! `walk_0002.png`, …), grouped by name, with the normal images rendered beside them
//! (`walk_normal_0001.png` or `walk_0001_normal.png`), and packed into one sprite sheet: every frame
//! trimmed of the empty border they all share, laid out across and then down.

use std::path::{Path, PathBuf};

use crate::Image;

/// Most frames a sheet packs.
pub const MAX_SHEET_FRAMES: usize = 4096;
/// Most pixels across or down a sheet image.
pub const MAX_SHEET_SIDE: u32 = 8192;
/// Image files a sequence's frames may be.
pub const EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// A numbered image's name split up: `walk_0001.png` is `("walk", 1, false)`; `walk_normal_0001.png`
/// and `walk_0001_normal.png` are `("walk", 1, true)`. The name loses the separator before the
/// number and may be empty (`0001.png`). `None` for a file that is not a numbered image.
pub fn numbered(file_name: &str) -> Option<(String, u64, bool)> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    if !EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(extension)) {
        return None;
    }
    let (stem, normal_after) = match strip_suffix_ignore_case(stem, "_normal") {
        Some(rest) => (rest, true),
        None => (stem, false),
    };
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 12 {
        return None;
    }
    let (base, number) = stem.split_at(stem.len() - digits);
    let number = number.parse().ok()?;
    let base = base.trim_end_matches(['_', '-', '.', ' ']);
    let (base, normal_before) = match strip_suffix_ignore_case(base, "_normal") {
        Some(rest) => (rest, true),
        None if base.eq_ignore_ascii_case("normal") => ("", true),
        None => (base, false),
    };
    if normal_before && normal_after {
        return None;
    }
    Some((base.to_owned(), number, normal_before || normal_after))
}

fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(suffix.len())?;
    (text.is_char_boundary(at) && text[at..].eq_ignore_ascii_case(suffix)).then(|| &text[..at])
}

/// A sequence of frames, in number order, each with its normal image when one was rendered.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    /// Its name: the frames' names without their numbers ("walk"); empty for bare numbers.
    pub name: String,
    pub frames: Vec<PathBuf>,
    pub normals: Vec<Option<PathBuf>>,
}

/// The sequences of numbered images in `folder`, by name. A folder of one unnamed sequence
/// (`0001.png`, …) gives it the folder's name.
pub fn in_folder(folder: &Path) -> Result<Vec<Sequence>, String> {
    let mut sequences = named_as_found(folder)?;
    if let [only] = sequences.as_mut_slice()
        && only.name.is_empty()
    {
        only.name = folder_name(folder);
    }
    Ok(sequences)
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The sequences in `folder` with the names their files give (empty for bare numbers).
fn named_as_found(folder: &Path) -> Result<Vec<Sequence>, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    let mut found: Vec<(String, u64, bool, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some((name, number, normal)) = path.file_name().and_then(|n| n.to_str()).and_then(numbered) {
            found.push((name, number, normal, path));
            if found.len() > MAX_SHEET_FRAMES * 2 {
                return Err(format!("{} holds more than {MAX_SHEET_FRAMES} frames", folder.display()));
            }
        }
    }
    let mut names: Vec<String> = found.iter().map(|f| f.0.clone()).collect();
    names.sort();
    names.dedup();
    let sequences: Vec<Sequence> = names.into_iter().filter_map(|name| gather(&name, &found)).collect();
    if sequences.is_empty() {
        return Err(format!("{} holds no numbered images (walk_0001.png, walk_0002.png, …)", folder.display()));
    }
    Ok(sequences)
}

/// The sequence `image` is a frame (or a frame's normal image) of, from the images beside it.
pub fn of_image(image: &Path) -> Result<Sequence, String> {
    let name = image.file_name().and_then(|n| n.to_str()).and_then(numbered).map(|n| n.0);
    let Some(name) = name else {
        return Err(format!("{} is not a numbered image (walk_0001.png)", image.display()));
    };
    let folder = image.parent().unwrap_or(Path::new("."));
    let mut sequence = named_as_found(folder)?.into_iter().find(|s| s.name == name).ok_or_else(|| format!("{} has no frames beside it", image.display()))?;
    if sequence.name.is_empty() {
        sequence.name = folder_name(folder);
    }
    Ok(sequence)
}

/// The frames named `name` in number order, with their normals; `None` when there are only normals.
fn gather(name: &str, found: &[(String, u64, bool, PathBuf)]) -> Option<Sequence> {
    let mut frames: Vec<(u64, PathBuf)> = found.iter().filter(|f| f.0 == name && !f.2).map(|f| (f.1, f.3.clone())).collect();
    if frames.is_empty() {
        return None;
    }
    frames.sort();
    frames.dedup_by_key(|f| f.0);
    let normals = frames.iter().map(|(number, _)| found.iter().find(|f| f.0 == name && f.2 && f.1 == *number).map(|f| f.3.clone())).collect();
    Some(Sequence { name: name.to_owned(), frames: frames.into_iter().map(|f| f.1).collect(), normals })
}

/// Frames packed into one sheet.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub image: Image,
    /// The normal images packed the same way, when any frame has one (a frame without one is flat).
    pub normal: Option<Image>,
    /// Each frame's size in the sheet, trimmed.
    pub tile_size: [u32; 2],
    pub columns: u32,
    pub rows: u32,
    /// The frames' size as rendered.
    pub frame_size: [u32; 2],
    /// The part of each rendered frame kept: x and y from its top left, then width and height.
    pub trim: [u32; 4],
    /// Each sequence's frames as tiles of the sheet, in order.
    pub clips: Vec<Vec<u32>>,
}

/// A normal straight out of the image.
const FLAT: [u8; 4] = [128, 128, 255, 255];

/// Packs sequences of frames (each with its normal images, `None` where there is none) into one
/// sheet. Every frame must be the same size; the border no frame draws in (fully clear pixels) is
/// trimmed from all of them alike, so they stay in place against each other.
pub fn pack(sequences: &[(Vec<Image>, Vec<Option<Image>>)]) -> Result<Sheet, String> {
    let count: usize = sequences.iter().map(|s| s.0.len()).sum();
    if count == 0 {
        return Err("there are no frames".to_owned());
    }
    if count > MAX_SHEET_FRAMES {
        return Err(format!("{count} frames are more than a sheet holds ({MAX_SHEET_FRAMES})"));
    }
    let first = &sequences.iter().find_map(|s| s.0.first()).ok_or("there are no frames")?;
    let (width, height) = (first.width, first.height);
    for (frames, normals) in sequences {
        if let Some(other) = frames.iter().chain(normals.iter().flatten()).find(|f| (f.width, f.height) != (width, height)) {
            return Err(format!("the frames are not all one size: {width} by {height} and {} by {}", other.width, other.height));
        }
    }
    let trim = shared_bounds(sequences.iter().flat_map(|s| &s.0), width, height).ok_or("every frame is fully clear")?;
    let [tw, th] = [trim[2], trim[3]];
    // Near square, within the largest side.
    let across = ((count as f64 * f64::from(th) / f64::from(tw)).sqrt().ceil() as u32).clamp(1, count as u32);
    let columns = across.min(MAX_SHEET_SIDE / tw).max(1);
    let rows = (count as u32).div_ceil(columns);
    if u64::from(columns) * u64::from(tw) > u64::from(MAX_SHEET_SIDE) || u64::from(rows) * u64::from(th) > u64::from(MAX_SHEET_SIDE) {
        return Err(format!("{count} frames of {tw} by {th} pixels do not fit in a sheet of {MAX_SHEET_SIDE} by {MAX_SHEET_SIDE}"));
    }
    let (sheet_w, sheet_h) = (columns * tw, rows * th);
    let has_normals = sequences.iter().any(|s| s.1.iter().any(Option::is_some));
    let mut image = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    let mut normal = has_normals.then(|| FLAT.repeat((sheet_w * sheet_h) as usize));
    let mut clips = Vec::new();
    let mut tile = 0u32;
    for (frames, normals) in sequences {
        let mut clip = Vec::new();
        for (i, frame) in frames.iter().enumerate() {
            let at = [(tile % columns) * tw, (tile / columns) * th];
            copy(&frame.rgba, width, trim, &mut image, sheet_w, at);
            if let (Some(out), Some(Some(n))) = (normal.as_mut(), normals.get(i)) {
                copy(&n.rgba, width, trim, out, sheet_w, at);
            }
            clip.push(tile);
            tile += 1;
        }
        clips.push(clip);
    }
    let made = |rgba: Vec<u8>, data: bool| Image { data, ..Image::new(0, sheet_w, sheet_h, rgba) };
    Ok(Sheet { image: made(image, false), normal: normal.map(|n| made(n, true)), tile_size: [tw, th], columns, rows, frame_size: [width, height], trim, clips })
}

/// The smallest rectangle (x, y, width, height) holding every pixel any of `frames` draws in.
fn shared_bounds<'a>(frames: impl Iterator<Item = &'a Image>, width: u32, height: u32) -> Option<[u32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for frame in frames {
        for (i, pixel) in frame.rgba.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] > 0 {
                let (x, y) = (i as u32 % width, i as u32 / width);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0 && y1 > y0 && x1 <= width && y1 <= height).then(|| [x0, y0, x1 - x0, y1 - y0])
}

/// Copies the `trim` part of a frame `width` pixels across into `out`, `out_width` across, at `at`.
fn copy(frame: &[u8], width: u32, trim: [u32; 4], out: &mut [u8], out_width: u32, at: [u32; 2]) {
    let row_bytes = (trim[2] * 4) as usize;
    for row in 0..trim[3] {
        let from = (((trim[1] + row) * width + trim[0]) * 4) as usize;
        let to = (((at[1] + row) * out_width + at[0]) * 4) as usize;
        if let (Some(source), Some(target)) = (frame.get(from..from + row_bytes), out.get_mut(to..to + row_bytes)) {
            target.copy_from_slice(source);
        }
    }
}

/// Where `pivot` (a share of the rendered frame, x from its left, y up from its bottom) is in a
/// frame trimmed to `trim`, as a share of the trimmed frame the same way.
pub fn pivot_in_tile(frame_size: [u32; 2], trim: [u32; 4], pivot: [f32; 2]) -> [f32; 2] {
    let [w, h] = frame_size.map(|s| s as f32);
    let [x, y, tw, th] = trim.map(|s| s as f32);
    let from_bottom = h - (y + th);
    [(pivot[0] * w - x) / tw, (pivot[1] * h - from_bottom) / th]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_names_give_their_sequence_number_and_whether_they_are_normals() {
        assert_eq!(numbered("walk_0001.png"), Some(("walk".to_owned(), 1, false)));
        assert_eq!(numbered("Walk-12.JPG"), Some(("Walk".to_owned(), 12, false)));
        assert_eq!(numbered("walk_normal_0003.png"), Some(("walk".to_owned(), 3, true)));
        assert_eq!(numbered("walk_0003_Normal.png"), Some(("walk".to_owned(), 3, true)));
        assert_eq!(numbered("0007.png"), Some((String::new(), 7, false)));
        assert_eq!(numbered("normal0007.png"), Some((String::new(), 7, true)));
        for not in ["walk.png", "walk_0001.txt", "walk_0001", "_normal.png", "walk_normal_0001_normal.png"] {
            assert_eq!(numbered(not), None, "{not}");
        }
    }

    fn frame(width: u32, height: u32, lit: &[(u32, u32)], color: u8) -> Image {
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for (x, y) in lit {
            let i = ((y * width + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[color, color, color, 255]);
        }
        Image::new(0, width, height, rgba)
    }

    #[test]
    fn frames_are_trimmed_alike_and_packed_in_order_with_their_normals() {
        // Two sequences of 8 by 8 frames drawing in different corners of the middle.
        let walk = vec![frame(8, 8, &[(2, 3)], 10), frame(8, 8, &[(5, 5)], 20)];
        let jump = vec![frame(8, 8, &[(3, 4)], 30)];
        let normal = frame(8, 8, &[(2, 3)], 200);
        let sheet = pack(&[(walk, vec![Some(normal), None]), (jump, vec![None])]).unwrap();
        assert_eq!(sheet.trim, [2, 3, 4, 3], "the rectangle every frame's drawing fits in");
        assert_eq!(sheet.clips, vec![vec![0, 1], vec![2]]);
        assert!(sheet.columns * sheet.rows >= 3 && sheet.image.width == sheet.columns * 4 && sheet.image.height == sheet.rows * 3);
        let pixel = |image: &Image, tile: u32, x: u32, y: u32| {
            let (tx, ty) = ((tile % sheet.columns) * 4 + x, (tile / sheet.columns) * 3 + y);
            let i = ((ty * image.width + tx) * 4) as usize;
            image.rgba[i]
        };
        assert_eq!(
            (pixel(&sheet.image, 0, 0, 0), pixel(&sheet.image, 1, 3, 2), pixel(&sheet.image, 2, 1, 1)),
            (10, 20, 30),
            "each frame in its tile, in place"
        );
        let normals = sheet.normal.as_ref().unwrap();
        assert!(normals.data);
        assert_eq!((pixel(normals, 0, 0, 0), pixel(normals, 1, 3, 2)), (200, 128), "a frame without a normal image is flat");

        let other = frame(4, 4, &[(1, 1)], 1);
        assert!(pack(&[(vec![frame(8, 8, &[(1, 1)], 1), other], vec![None, None])]).is_err(), "frames of two sizes");
        assert!(pack(&[(vec![frame(8, 8, &[], 1)], vec![None])]).is_err(), "nothing drawn");
    }

    #[test]
    fn a_pivot_in_the_rendered_frame_stays_put_in_the_trimmed_one() {
        // A 100 by 50 frame trimmed to its left half's bottom 20 rows.
        let trim = [0, 30, 50, 20];
        assert_eq!(pivot_in_tile([100, 50], trim, [0.25, 0.0]), [0.5, 0.0], "the feet: the bottom middle of what is kept");
        let centre = pivot_in_tile([100, 50], trim, [0.5, 0.5]);
        assert!(centre[0] > 0.99 && centre[1] > 1.0, "the frame's centre is past the kept part's top right: {centre:?}");
    }
}

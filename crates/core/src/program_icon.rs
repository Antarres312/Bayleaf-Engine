//! The icon a Windows program file shows in Explorer and on the taskbar, kept as a resource in the
//! program. The player is built with one of a fixed size (256 by 256 pixels, uncompressed), marked so
//! export can find it, and export writes the game's own icon over its pixels: the program's
//! structure does not change, so nothing else in it has to be moved or mended.
//!
//! The player's build script includes this file as it is, so it uses nothing outside `std`.

/// The icon's width and height, in pixels.
pub const SIZE: usize = 256;

/// Where an icon resource holds its picture: a header, the colour of each pixel (blue, green, red,
/// alpha; the bottom row first) and a mask of one bit per pixel, which alpha makes unused.
const HEADER: usize = 40;
const PIXELS: usize = SIZE * SIZE * 4;
const MASK: usize = SIZE * SIZE / 8;
/// The length of an icon resource's data.
pub const DATA_LEN: usize = HEADER + PIXELS + MASK;

/// Written where a header keeps the picture's print size, which icons do not use: "BAYL" "ICON".
const MARK: [u8; 8] = *b"BAYLICON";

/// The header of a marked icon picture.
fn header() -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    let mut put = |at: usize, bytes: &[u8]| header[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &(HEADER as u32).to_le_bytes());
    put(4, &(SIZE as i32).to_le_bytes());
    // Twice the height: the colours, then the mask.
    put(8, &(2 * SIZE as i32).to_le_bytes());
    put(12, &1u16.to_le_bytes());
    put(14, &32u16.to_le_bytes());
    put(20, &((PIXELS + MASK) as u32).to_le_bytes());
    put(24, &MARK);
    header
}

/// An icon resource's data for a picture of `width` by `height` pixels (`rgba`: red, green, blue,
/// alpha; rows top to bottom), scaled to [`SIZE`] by averaging the pixels each one covers.
pub fn icon_data(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(DATA_LEN);
    data.extend_from_slice(&header());
    let pixel = |x: usize, y: usize| -> [f32; 4] {
        let at = (y * width + x) * 4;
        match rgba.get(at..at + 4) {
            Some(p) => [f32::from(p[0]), f32::from(p[1]), f32::from(p[2]), f32::from(p[3])],
            None => [0.0; 4],
        }
    };
    let span = |target: usize, source: usize| {
        let start = target * source / SIZE;
        (start, ((target + 1) * source / SIZE).max(start + 1).min(source.max(1)))
    };
    for row in (0..SIZE).rev() {
        let (y0, y1) = span(row, height);
        for column in 0..SIZE {
            let (x0, x1) = span(column, width);
            // Colours weighed by their alpha, so transparent pixels do not darken the edges.
            let (mut sum, mut alpha, mut count) = ([0.0f32; 3], 0.0f32, 0.0f32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = pixel(x, y);
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += c * p[3];
                    }
                    alpha += p[3];
                    count += 1.0;
                }
            }
            let colour = |s: f32| if alpha > 0.0 { (s / alpha).round().clamp(0.0, 255.0) as u8 } else { 0 };
            let a = if count > 0.0 { (alpha / count).round().clamp(0.0, 255.0) as u8 } else { 0 };
            data.extend_from_slice(&[colour(sum[2]), colour(sum[1]), colour(sum[0]), a]);
        }
    }
    data.resize(DATA_LEN, 0);
    data
}

/// A compiled resource file (`.res`, which the Windows linker takes) holding `icon` (from
/// [`icon_data`]) as the program's icon.
pub fn resource_file(icon: &[u8]) -> Vec<u8> {
    // Each entry: its data's length, its header's length (32), its type and name as numbers, then
    // its version, flags (movable, pure) and language (neutral), and the data, padded to 4 bytes.
    fn entry(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes());
        out.extend_from_slice(&[0xFF, 0xFF]);
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&[0xFF, 0xFF]);
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0x1030u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let mut out = Vec::with_capacity(DATA_LEN + 128);
    // A resource file starts with an empty entry.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend_from_slice(&[0u8; 16]);
    const ICON: u16 = 3;
    const GROUP: u16 = 14;
    entry(&mut out, ICON, 1, icon);
    // The group lists the one picture: 256 is written as 0, 32 bits, 1 plane, its length, its name.
    let mut group = Vec::with_capacity(20);
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&[0, 0, 0, 0]);
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&32u16.to_le_bytes());
    group.extend_from_slice(&(icon.len() as u32).to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    entry(&mut out, GROUP, 1, &group);
    out
}

/// Writes `icon` (from [`icon_data`]) over the marked icon in a program's bytes. False when the
/// program has none (a player built before players carried one, or not for Windows).
pub fn replace(program: &mut [u8], icon: &[u8]) -> bool {
    let header = header();
    if icon.len() != DATA_LEN {
        return false;
    }
    let Some(at) = program.windows(HEADER).position(|w| w == header) else { return false };
    match program.get_mut(at..at + DATA_LEN) {
        Some(place) => {
            place.copy_from_slice(icon);
            true
        }
        None => false,
    }
}

/// Whether a program's bytes hold a marked icon that [`replace`] can write over.
pub fn holds_icon(program: &[u8]) -> bool {
    let header = header();
    program.windows(HEADER).any(|w| w == header)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of the icon's pixel at `x`, `y` (counted from the top left) as red, green, blue, alpha.
    fn at(icon: &[u8], x: usize, y: usize) -> [u8; 4] {
        let p = HEADER + ((SIZE - 1 - y) * SIZE + x) * 4;
        [icon[p + 2], icon[p + 1], icon[p], icon[p + 3]]
    }

    #[test]
    fn a_game_icon_replaces_the_players_in_place_upright() {
        // A program holding the player's icon resource, with bytes around it.
        let player = icon_data(&[0, 0, 255, 255], 1, 1);
        let mut program = [b"MZ program start".as_slice(), &resource_file(&player), b"program end"].concat();
        let length = program.len();
        assert!(holds_icon(&program));
        // The game's icon: red in its top left quarter, transparent elsewhere.
        let game = icon_data(&[255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 2, 2);
        assert!(replace(&mut program, &game));
        assert_eq!(program.len(), length, "the program keeps its size");
        let start = program.windows(HEADER).position(|w| w == header()).unwrap_or_default();
        let written = &program[start..start + DATA_LEN];
        assert_eq!(at(written, 10, 10), [255, 0, 0, 255], "red stays at the top left");
        assert_eq!(at(written, 200, 200)[3], 0, "the rest stays transparent");
        assert!(program.ends_with(b"program end") && program.starts_with(b"MZ program start"), "nothing else moves");
        assert!(holds_icon(&program), "a later export can replace it again");
        assert!(!replace(&mut b"a program without an icon".to_vec(), &game));
    }
}

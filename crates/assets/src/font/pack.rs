//! Places rectangles in an atlas page row by row: each shelf is as tall as the tallest rectangle
//! put on it, and a rectangle goes on the first shelf with room, else on a new shelf below.

/// One page's shelves. Its height may grow ([`Shelves::grow`]) up to its width.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelves {
    pub width: u32,
    pub height: u32,
    /// Each shelf: its top, its height and how far along it is filled.
    shelves: Vec<(u32, u32, u32)>,
    /// Pixels left empty round every rectangle, so neighbours do not bleed into each other.
    gap: u32,
}

impl Shelves {
    pub fn new(width: u32, height: u32, gap: u32) -> Self {
        Self { width, height, shelves: Vec::new(), gap }
    }

    /// Where a rectangle `w` by `h` goes (its top left), or `None` when the page has no room.
    pub fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (w, h) = (w + self.gap, h + self.gap);
        if w > self.width {
            return None;
        }
        // The shelf that wastes the least height.
        let best =
            self.shelves.iter().enumerate().filter(|(_, (_, height, used))| *height >= h && self.width - used >= w).min_by_key(|(_, (_, height, _))| *height);
        if let Some((i, _)) = best {
            let (top, _, used) = self.shelves[i];
            self.shelves[i].2 += w;
            return Some((used, top));
        }
        let top = self.shelves.last().map_or(0, |(top, height, _)| top + height);
        if top + h > self.height {
            return None;
        }
        self.shelves.push((top, h, w));
        Some((0, top))
    }

    /// Makes the page twice as tall, up to `most`; false when it already is that tall.
    pub fn grow(&mut self, most: u32) -> bool {
        if self.height >= most {
            return false;
        }
        self.height = (self.height * 2).clamp(1, most);
        true
    }
}

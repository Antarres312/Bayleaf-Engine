//! Heights from a picture: a PNG whose brightness is the ground's height, black the lowest and
//! white the highest. Grey pictures of 8 or 16 bits a sample are read as they are (16 bits keep
//! fine slopes from stepping); a colour picture is read by its red channel. The picture's top row
//! is the terrain's far edge (least Z) and its left column its least X; it is stretched or shrunk
//! to the map's samples, between pixels by their blend.

use bayleaf_assets::MAX_IMAGE_SIDE;

use crate::HeightMap;

/// A picture's brightness, 0 to 1, in rows from its top of `width` pixels each.
#[derive(Clone, Debug, PartialEq)]
pub struct Heights {
    pub width: u32,
    pub height: u32,
    pub values: Vec<f32>,
}

/// Reads PNG bytes as heights. Refused when they are not a PNG or the picture is larger than
/// pictures may be.
pub fn decode_png(bytes: &[u8]) -> Result<Heights, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Palettes and fewer than 8 bits become 8-bit channels; 16 bits stay 16 bits.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG image: {e}"))?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(format!("a height picture may be at most {MAX_IMAGE_SIDE} pixels on a side, not {width} x {height}"));
    }
    let size = reader.output_buffer_size().ok_or("the image is too large")?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer).map_err(|e| format!("broken PNG image: {e}"))?;
    let channels = frame.color_type.samples();
    let wide = frame.bit_depth == png::BitDepth::Sixteen;
    let bytes_a_sample = if wide { 2 } else { 1 };
    let stride = channels * bytes_a_sample;
    let pixels = &buffer[..frame.buffer_size()];
    let count = width as usize * height as usize;
    if frame.color_type == png::ColorType::Indexed || !(wide || frame.bit_depth == png::BitDepth::Eight) || pixels.len() < count * stride {
        return Err("broken PNG image: its pixels are not as its header says".to_owned());
    }
    // The first channel of each pixel: grey, or red.
    let values = (0..count)
        .map(|i| {
            let at = i * stride;
            if wide { f32::from(u16::from_be_bytes([pixels[at], pixels[at + 1]])) / 65535.0 } else { f32::from(pixels[at]) / 255.0 }
        })
        .collect();
    Ok(Heights { width, height, values })
}

impl Heights {
    /// The brightness at the point (`u`, `v`), each 0 to 1 across the picture, blended between the
    /// four pixels round it.
    fn at(&self, u: f32, v: f32) -> f32 {
        let (w, h) = (self.width as usize, self.height as usize);
        let x = u.clamp(0.0, 1.0) * (w - 1) as f32;
        let y = v.clamp(0.0, 1.0) * (h - 1) as f32;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.values[y * w + x];
        let top = p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx;
        let bottom = p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// The heights for a map of `resolution` samples a side: the picture stretched over it.
    pub fn resampled(&self, resolution: u32) -> Vec<f32> {
        let last = (resolution.max(2) - 1) as f32;
        (0..resolution).flat_map(|z| (0..resolution).map(move |x| (x, z))).map(|(x, z)| self.at(x as f32 / last, z as f32 / last).clamp(0.0, 1.0)).collect()
    }
}

/// Puts the picture's heights into `map`, keeping its resolution, layer weights and holes.
pub fn apply(map: &mut HeightMap, heights: &Heights) -> Result<(), String> {
    map.set_heights(heights.resampled(map.resolution()))
}

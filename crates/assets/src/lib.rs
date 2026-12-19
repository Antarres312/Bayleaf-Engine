//! L2: reading asset files: images (PNG) and 3D models (glTF 2.0), and the basic shapes
//! ([`shapes`]) every project holds as model files.
//!
//! Loaders turn files into plain data the renderer uploads. Each result carries an id that
//! changes when the file changes, so caches know when to load again. Limits keep a broken or
//! hostile file from using all memory. Import settings beside a file ([`import`]) say how to read
//! it, and are part of what makes its id change.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

pub mod collision;
mod data_uri;
pub mod detail;
pub mod fixtures;
pub mod font;
pub mod import;
pub mod morph;
mod neutral;
pub mod picture;
pub mod sequence;
pub mod shading;
pub mod shapes;
pub mod skeleton;

/// Largest image side, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 8192;
/// Most vertices in one model.
pub const MAX_VERTICES: usize = 2_000_000;
/// Largest model or image file, in bytes.
pub const MAX_FILE_BYTES: u64 = 256 << 20;

/// An image as 8-bit RGBA pixels, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Changes when the file changes.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Drawn with smaller copies for far away (its import settings can turn them off).
    pub mipmaps: bool,
    /// Plain numbers rather than colours (a normal map, a mask): read as stored, not as sRGB.
    pub data: bool,
    /// Shown larger than it is, its pixels stay sharp squares (pixel art).
    pub sharp: bool,
    /// The image in 4 x 4 blocks for the GPU, when its import settings ask for it: each level of
    /// [`mip_levels`] too when it has mipmaps.
    pub blocks: Option<Arc<Blocks>>,
    /// Linear light as RGBA half-precision floats (their bits), when the picture holds light brighter than 1
    /// (an OpenEXR picture): the GPU draws from these, so the light is kept, while `rgba` is the
    /// picture clipped to 8 bits for previews. [`light_levels`] gives its smaller copies.
    pub light: Option<Arc<[u16]>>,
}

/// An image block-compressed for the GPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks {
    pub compression: import::Compression,
    /// The blocks of the image, then of each smaller copy.
    pub levels: Vec<Vec<u8>>,
}

impl Image {
    /// An image of `rgba` pixels: colours, with mipmaps, kept as it is.
    pub fn new(id: u64, width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self { id, width, height, rgba, mipmaps: true, data: false, sharp: false, blocks: None, light: None }
    }
}

/// Block-compresses `image` (and its smaller copies when it has mipmaps). Its sides must be
/// multiples of 4.
pub fn compress(image: &Image, compression: import::Compression) -> Result<Blocks, String> {
    let kind = match compression {
        import::Compression::None => return Err("no compression asked for".to_owned()),
        import::Compression::Bc1 => craft_dds::DdsCompression::Bc1,
        import::Compression::Bc3 => craft_dds::DdsCompression::Bc3,
    };
    if !image.width.is_multiple_of(4) || !image.height.is_multiple_of(4) {
        return Err(format!("block compression needs sides that are multiples of 4; this image is {} x {}", image.width, image.height));
    }
    let mut sizes = vec![(image.width, image.height, image.rgba.clone())];
    if image.mipmaps {
        sizes.extend(mip_levels(image));
    }
    let options = craft_dds::DdsOptions { compression: kind, mipmaps: false };
    let block_bytes = if kind == craft_dds::DdsCompression::Bc1 { 8 } else { 16 };
    let mut levels = Vec::with_capacity(sizes.len());
    for (width, height, pixels) in sizes {
        let file = craft_dds::encode(width, height, craft_dds::Layout::Rgba, &pixels, options).map_err(|e| format!("{e:?}"))?;
        // The blocks follow the 128-byte header ("DDS " and DDS_HEADER; BC1 and BC3 need no DX10 one).
        let blocks = file.get(128..).ok_or("the compressed image came out empty")?;
        let expected = width.div_ceil(4) as usize * height.div_ceil(4) as usize * block_bytes;
        if blocks.len() != expected {
            return Err(format!("the compressed image has {} bytes, not {expected}", blocks.len()));
        }
        levels.push(blocks.to_vec());
    }
    Ok(Blocks { compression, levels })
}

/// A model's triangles, every mesh of its default scene merged, with node transforms applied.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshData {
    /// Changes when the file changes.
    pub id: u64,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// The second set of texture coordinates, one for each position; empty when no part has one.
    pub uvs2: Vec<[f32; 2]>,
    /// Vertex colours (linear RGBA), one for each position; empty when no part has them.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Smallest and largest corner of the box around every position.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The model's own material, from its first triangles that have one.
    pub material: Option<ModelMaterial>,
    /// Runs of triangles that share a material, in index order. A model with one material has one.
    pub parts: Vec<MeshPart>,
    /// What was left out or repaired while reading (an image that could not be read, for one).
    pub warnings: Vec<String>,
    /// The model's nodes and animations, when it has any: the vertices above are its rest pose.
    pub skeleton: Option<Arc<skeleton::Skeleton>>,
    /// Changes when the vertices change while the id stays (a model posed by its animation).
    pub version: u64,
    /// Its morph targets (Blender's shape keys), which move some vertices by their weights.
    pub morphs: Vec<morph::Morph>,
    /// Each morph's weight when nothing else sets it: the file's.
    pub morph_weights: Vec<f32>,
    /// A copy with its morphs mixed ([`morph::morphed`]) and a skeleton: the skeleton's bound
    /// pose moved by them, which skinning reads instead of the skeleton's own. Empty otherwise.
    pub bound_positions: Vec<[f32; 3]>,
    pub bound_normals: Vec<[f32; 3]>,
    /// Simpler copies of it for far away, the next simpler first (see [`detail`]); empty for none.
    pub levels: Vec<Arc<MeshData>>,
    /// Share of the screen's height below which the first of `levels` draws instead of it; each
    /// further one at half the size of the one before.
    pub detail_size: f32,
}

impl MeshData {
    /// The bound pose skinning moves: [`MeshData::bound_positions`] when the morphs moved it, else
    /// the skeleton's own.
    pub fn bound_pose<'a>(&'a self, skeleton: &'a skeleton::Skeleton) -> (&'a [[f32; 3]], &'a [[f32; 3]]) {
        if self.bound_positions.len() == skeleton.positions.len() && !self.bound_positions.is_empty() {
            (&self.bound_positions, &self.bound_normals)
        } else {
            (&skeleton.positions, &skeleton.normals)
        }
    }

    /// A copy without its vertices, normals and morphs, for a copy that replaces them.
    pub(crate) fn clone_without_morphs(&self) -> MeshData {
        MeshData {
            id: self.id,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: self.uvs.clone(),
            uvs2: self.uvs2.clone(),
            colors: self.colors.clone(),
            indices: self.indices.clone(),
            min: self.min,
            max: self.max,
            material: self.material.clone(),
            parts: self.parts.clone(),
            warnings: self.warnings.clone(),
            skeleton: self.skeleton.clone(),
            version: self.version,
            morphs: Vec::new(),
            morph_weights: self.morph_weights.clone(),
            bound_positions: Vec::new(),
            bound_normals: Vec::new(),
            levels: Vec::new(),
            detail_size: 0.0,
        }
    }
}

/// Triangles `indices[first..first + count]` and the material they use.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshPart {
    pub first: u32,
    pub count: u32,
    pub material: Option<ModelMaterial>,
}

/// The parts of a glTF material the engine draws: base colour (linear RGBA, times the image when
/// there is one), metallic and roughness (times their image), a normal map, light given off,
/// ambient occlusion, how its alpha is used, and whether its back faces show.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMaterial {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// The base colour image.
    pub image: Option<Arc<Image>>,
    /// Roughness in green and metallic in blue, times the numbers above.
    pub metal_roughness: Option<Arc<Image>>,
    /// A tangent-space normal map.
    pub normal: Option<Arc<Image>>,
    /// How much light from all around reaches each point, in red (1 all of it).
    pub occlusion: Option<Arc<Image>>,
    /// How much of the occlusion image applies: 0 none, 1 all.
    pub occlusion_strength: f32,
    /// Light given off (linear RGB), times its strength: it may pass 1.
    pub emissive: [f32; 3],
    /// Times the light given off.
    pub emissive_image: Option<Arc<Image>>,
    pub alpha: AlphaMode,
    /// Both sides of its triangles show; else only the front (counter-clockwise) side.
    pub double_sided: bool,
    /// Shown in its colour as it is, without light.
    pub unlit: bool,
    /// Which images read the second set of texture coordinates: a bit for each of
    /// [`ModelMaterial::IMAGE_ORDER`], in that order.
    pub second_uvs: u8,
    /// How its texture coordinates are moved, turned and scaled before images are read.
    pub uv_transform: Option<UvTransform>,
}

impl ModelMaterial {
    /// The images' order in [`ModelMaterial::second_uvs`] (and in the renderer's texture slots).
    pub const IMAGE_ORDER: [&str; 5] = ["base colour", "metallic and roughness", "normal", "occlusion", "emission"];
}

impl Default for ModelMaterial {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 1.0,
            image: None,
            metal_roughness: None,
            normal: None,
            occlusion: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_image: None,
            alpha: AlphaMode::Opaque,
            double_sided: true,
            unlit: false,
            second_uvs: 0,
            uv_transform: None,
        }
    }
}

/// How a material's alpha is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    /// Alpha is ignored: fully covering.
    Opaque,
    /// Fully covering where alpha is at least this, left out elsewhere (leaves, fences).
    Mask(f32),
    /// Blended over what is behind by its alpha (glass).
    Blend,
}

/// Texture coordinates moved, turned and scaled: offset + turn(rotation) * (scale * uv).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvTransform {
    pub offset: [f32; 2],
    /// Radians, counter-clockwise in texture space.
    pub rotation: f32,
    pub scale: [f32; 2],
    /// The set of texture coordinates it applies to (0 or 1).
    pub set: u8,
}

/// When the import settings beside `path` last changed, if it has them.
fn settings_modified(path: &Path) -> Option<SystemTime> {
    bayleaf_core::files::modified(import::settings_path(path))
}

fn file_id(path: &Path, modified: Option<SystemTime>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    modified.hash(&mut hasher);
    settings_modified(path).hash(&mut hasher);
    // 0 is kept for "no asset".
    hasher.finish() | 1
}

fn read_limited(path: &Path) -> Result<(Vec<u8>, Option<SystemTime>), String> {
    let size = bayleaf_core::files::len(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if size > MAX_FILE_BYTES {
        return Err(format!("{} is larger than {} MiB", path.display(), MAX_FILE_BYTES >> 20));
    }
    let bytes = bayleaf_core::files::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok((bytes, bayleaf_core::files::modified(path)))
}

/// File extensions of the images this crate reads.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "exr"];

/// Reads a PNG, JPEG or OpenEXR file. The kind comes from the file's first bytes, not its name.
/// Its import settings apply. A file with a stand-in (`bayleaf_core::files::stand_in`, a picture in
/// the language the game plays in) reads as the stand-in, with the stand-in's own import settings.
/// A Camera Picture (`.bpicture`, [`picture`]) reads as its stand-in of one black pixel, which the
/// renderer shows the drawn picture in place of.
pub fn load_image(path: &Path) -> Result<Image, String> {
    if picture::is_picture(path) {
        picture::PictureFile::load(path)?;
        return Ok(picture::stand_in(file_id(path, bayleaf_core::files::modified(path))));
    }
    let path = &*bayleaf_core::files::stand_in(path);
    let settings = import::ImportSettings::read_for(path)?;
    let (bytes, modified) = read_limited(path)?;
    let mut image = decode_image(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    image.id = file_id(path, modified);
    let settings = settings.and_then(|s| s.image).unwrap_or_default();
    image.mipmaps = settings.mipmaps;
    image.data = settings.color_space == import::ColorSpace::Data;
    image.sharp = settings.sharp;
    // Light brighter than 1 has no place in the compressed blocks, which hold 8 bits a channel.
    if settings.compression != import::Compression::None && image.light.is_none() {
        // asset.importSettings.set refuses sides that cannot be compressed; a file changed since
        // keeps its pixels as they are (its asset info says so).
        image.blocks = compress(&image, settings.compression).ok().map(Arc::new);
    }
    Ok(image)
}

/// One size of an image: width, height and RGBA pixels.
pub type MipLevel = (u32, u32, Vec<u8>);

/// The smaller copies of an image's light ([`Image::light`]), as [`mip_levels`] makes them: each
/// half the size of the one before, down to 1 x 1, averaged as light. Empty without light.
pub fn light_levels(image: &Image) -> Vec<(u32, u32, Vec<u16>)> {
    let Some(light) = image.light.as_deref() else { return Vec::new() };
    let mut levels = Vec::new();
    let (mut w, mut h) = (image.width.max(1), image.height.max(1));
    let mut src: Vec<f32> = light.iter().map(|v| half::f16::from_bits(*v).to_f32()).collect();
    if src.len() != (w * h * 4) as usize {
        return Vec::new();
    }
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut out = vec![0.0f32; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let at = ((y * nw + x) * 4) as usize;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    let from = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 {
                        out[at + c] += src[from + c] / 4.0;
                    }
                }
            }
        }
        levels.push((nw, nh, out.iter().map(|v| half::f16::from_f32(*v).to_bits()).collect()));
        (w, h, src) = (nw, nh, out);
    }
    levels
}

/// The smaller copies of an image, each half the size of the one before (rounded down, at least
/// 1), down to 1 x 1, not counting the image itself. Colours are averaged as light (in linear
/// space, not as sRGB numbers), so a fine black and white pattern turns light grey, not dark grey;
/// a data image's numbers are averaged as they are.
pub fn mip_levels(image: &Image) -> Vec<MipLevel> {
    let to_linear: Vec<f32> = (0..=255u8).map(|v| if image.data { f32::from(v) / 255.0 } else { srgb_to_linear(f32::from(v) / 255.0) }).collect();
    let back = |v: f32| if image.data { v.clamp(0.0, 1.0) } else { linear_to_srgb(v) };
    let mut levels = Vec::new();
    let (mut w, mut h, mut src) = (image.width.max(1), image.height.max(1), image.rgba.clone());
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    let at = ((sy * w + sx) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += to_linear[usize::from(src[at + c])];
                    }
                    sum[3] += f32::from(src[at + 3]) / 255.0;
                }
                let at = ((y * nw + x) * 4) as usize;
                for c in 0..3 {
                    out[at + c] = (back(sum[c] / 4.0) * 255.0).round() as u8;
                }
                out[at + 3] = (sum[3] / 4.0 * 255.0).round() as u8;
            }
        }
        levels.push((nw, nh, out.clone()));
        (w, h, src) = (nw, nh, out);
    }
    levels
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Decodes PNG, JPEG or OpenEXR bytes into RGBA. The id is left at 0.
pub fn decode_image(bytes: &[u8]) -> Result<Image, String> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else if bytes.starts_with(&EXR_MAGIC) {
        decode_exr(bytes)
    } else {
        decode_png(bytes)
    }
}

/// The first bytes of an OpenEXR file.
const EXR_MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];

/// Most pixels an OpenEXR picture may have (8192 × 8192).
const MAX_EXR_PIXELS: u64 = 1 << 26;

/// An OpenEXR picture's colour: the part with the most colour channels, its R, G, B and A (or Y
/// as grey). Its values are linear light, kept as 8-bit sRGB for previews (clipped at 1) and, when
/// any is brighter than 1, also as they are in [`Image::light`].
pub fn decode_exr(bytes: &[u8]) -> Result<Image, String> {
    use craft_exr::decode;
    let mut limits = decode::Limits::default();
    limits.max_pixels = MAX_EXR_PIXELS;
    limits.max_bytes = MAX_EXR_PIXELS * 20;
    let parts = decode::parts(bytes, &limits).map_err(|e| e.to_string())?;
    let index = decode::pick_part(&parts).ok_or("the picture has no colour channels")?;
    let part_name = parts.iter().find(|p| p.index == index).and_then(|p| p.name.clone());
    let named = |channel: &str| craft_exr::channels::part_channel_name(part_name.as_deref(), channel);
    let wanted = ["R", "G", "B", "A", "Y"].map(named);
    let keep = |name: &str| wanted.iter().any(|w| w == name);
    let fill = |name: &str| if name == wanted[3] { 1.0 } else { 0.0 };
    let part = decode::decode_display_part(bytes, index, &keep, &fill, &limits).map_err(|e| e.to_string())?;
    let (width, height) = (part.info.display_window.width, part.info.display_window.height);
    let pixels = width as usize * height as usize;
    let channel = |name: &str| part.channels.iter().find(|c| c.name == name).map(|c| c.samples.as_slice()).filter(|s| s.len() == pixels);
    let grey = channel(&wanted[4]);
    let [r, g, b] = [0, 1, 2].map(|i| channel(&wanted[i]).or(grey));
    let (Some(r), Some(g), Some(b)) = (r, g, b) else { return Err("the picture has no R, G and B (or Y) channels".to_owned()) };
    let alpha = channel(&wanted[3]);
    let to_byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    // Light is kept up to the largest half-precision number; below 0 is no light.
    let finite = |v: f32| if v.is_finite() { v.clamp(0.0, f32::from(half::f16::MAX)) } else { 0.0 };
    let mut rgba = Vec::with_capacity(pixels * 4);
    for i in 0..pixels {
        rgba.extend([r[i], g[i], b[i]].map(|v| to_byte(linear_to_srgb(finite(v).clamp(0.0, 1.0)))));
        rgba.push(alpha.map_or(255, |a| to_byte(finite(a[i]))));
    }
    let bright = (0..pixels).any(|i| [r[i], g[i], b[i]].iter().any(|v| finite(*v) > 1.0));
    let light = bright.then(|| {
        (0..pixels)
            .flat_map(|i| [finite(r[i]), finite(g[i]), finite(b[i]), alpha.map_or(1.0, |a| finite(a[i]).min(1.0))])
            .map(|v| half::f16::from_f32(v).to_bits())
            .collect()
    });
    Ok(Image { light, ..Image::new(0, width, height, rgba) })
}

/// Decodes JPEG bytes into RGBA (JPEG has no transparency, so alpha is 255). The id is left at 0.
pub fn decode_jpeg(bytes: &[u8]) -> Result<Image, String> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let side = MAX_IMAGE_SIDE as usize;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA).set_max_width(side).set_max_height(side);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| format!("not a JPEG image: {e:?}"))?;
    let (width, height) = decoder.dimensions().ok_or("not a JPEG image")?;
    if width == 0 || height == 0 || width > side || height > side {
        return Err(format!("images may be at most {MAX_IMAGE_SIDE} pixels on a side, not {width} x {height}"));
    }
    let rgba = decoder.decode().map_err(|e| format!("broken JPEG image: {e:?}"))?;
    if rgba.len() != width * height * 4 {
        return Err("broken JPEG image: wrong number of pixels".to_owned());
    }
    Ok(Image::new(0, width as u32, height as u32, rgba))
}

/// Encodes RGBA pixels, `width` by `height`, as PNG bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Decodes PNG bytes into RGBA. The id is left at 0.
pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Palettes and low bit depths become 8-bit channels; 16-bit channels become 8-bit.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG image: {e}"))?;
    let info = reader.info();
    if info.width == 0 || info.height == 0 || info.width > MAX_IMAGE_SIDE || info.height > MAX_IMAGE_SIDE {
        return Err(format!("images may be at most {MAX_IMAGE_SIDE} pixels on a side, not {} x {}", info.width, info.height));
    }
    let size = reader.output_buffer_size().ok_or("the image is too large")?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer).map_err(|e| format!("broken PNG image: {e}"))?;
    let pixels = &buffer[..frame.buffer_size()];
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => pixels.to_vec(),
        png::ColorType::Rgb => pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => pixels.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => pixels.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return Err("unexpected palette image after expansion".to_owned()),
    };
    Ok(Image::new(0, frame.width, frame.height, rgba))
}

/// The files a model names beside it (glTF buffers and images, OBJ material libraries and
/// images), relative to its folder, each once, in the order the model names them. A `.glb` with
/// everything inside names none.
pub fn model_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if neutral::reads(&extension_of(path)) {
        return neutral::model_files(path);
    }
    let (bytes, _) = read_limited(path)?;
    let gltf = read_gltf(path, &bytes)?;
    let mut uris: Vec<&str> = Vec::new();
    for buffer in gltf.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            uris.push(uri);
        }
    }
    for image in gltf.images() {
        if let gltf::image::Source::Uri { uri, .. } = image.source() {
            uris.push(uri);
        }
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for uri in uris.into_iter().filter(|u| !u.starts_with("data:")) {
        let file = buffer_path(Path::new(""), uri).ok_or_else(|| format!("{}: {uri} must be a file next to the model", path.display()))?;
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(files)
}

/// File extensions of the models this crate reads.
pub const MODEL_EXTENSIONS: &[&str] = &["glb", "gltf", "obj", "fbx"];

fn extension_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Reads a model: glTF 2.0 (a `.glb` file, or a `.gltf` file with its buffers in files beside it),
/// or Wavefront OBJ with its material libraries. Its import settings apply: the scale, and
/// turning a Z-up model to Y up.
pub fn load_model(path: &Path) -> Result<MeshData, String> {
    if neutral::reads(&extension_of(path)) {
        return neutral::load_model(path);
    }
    load_gltf(path, None)
}

/// One node of a glTF model's default scene, as placing the model as objects makes it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelNode {
    /// Its name, unique in the file: a node without one is "Node <index>", a repeated name gets
    /// " 2", " 3"... (Blender's object names are unique already).
    pub name: String,
    /// Its parent, among the nodes before it; `None` at the top.
    pub parent: Option<usize>,
    pub translation: [f32; 3],
    /// A quaternion: x, y, z, w.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    /// It has triangles, which [`load_model_node`] reads.
    pub mesh: bool,
    /// The light on it, shining along its −Z axis.
    pub light: Option<ModelLight>,
    /// The camera on it, looking along its −Z axis.
    pub camera: Option<ModelCamera>,
    /// Its custom properties (glTF `extras`, Blender's object custom properties) when they are an
    /// object of values; empty otherwise.
    pub properties: serde_json::Map<String, serde_json::Value>,
}

/// Lumens per watt of light at the eye's most sensitive colour: a glTF light's photometric
/// intensity divided by it gives the engine's, which is radiometric (watts per steradian for point
/// and spot lights, watts per square metre for sun lights), as Blender's light strengths are.
pub const LUMENS_PER_WATT: f32 = 683.0;

/// A light of a model's node (glTF `KHR_lights_punctual`), in the engine's units.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelLight {
    pub kind: ModelLightKind,
    /// Linear RGB, each 0 to 1.
    pub color: [f32; 3],
    /// The file's candela (point and spot) or lux (sun) divided by [`LUMENS_PER_WATT`].
    pub intensity: f32,
    /// Where it fades out: the file's range (scaled as the model is), or else where it has fallen
    /// to a hundredth of a unit's light. Always positive and at most 100000; 0 for a sun.
    pub range: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelLightKind {
    /// Parallel light from far away.
    Sun,
    Point,
    /// A cone: its full width in degrees, and how much of its edge fades (0 to 1).
    Spot {
        angle: f32,
        softness: f32,
    },
}

/// A camera of a model's node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelCamera {
    /// Vertical field of view in degrees; far is `None` for no end.
    Perspective { fov: f32, near: f32, far: Option<f32> },
    /// Half the visible height.
    Orthographic { size: f32, near: f32, far: f32 },
}

/// A node's light in the engine's units, its range scaled as the model is; `None` for a value no
/// light can have.
fn model_light(light: &gltf::khr_lights_punctual::Light<'_>, scale: f32) -> Option<ModelLight> {
    use gltf::khr_lights_punctual::Kind;
    let color = light.color().map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 });
    let intensity = light.intensity() / LUMENS_PER_WATT;
    if !intensity.is_finite() || intensity < 0.0 {
        return None;
    }
    let kind = match light.kind() {
        Kind::Directional => ModelLightKind::Sun,
        Kind::Point => ModelLightKind::Point,
        Kind::Spot { inner_cone_angle, outer_cone_angle } => {
            let outer = outer_cone_angle.clamp(1e-3, std::f32::consts::FRAC_PI_2);
            let inner = inner_cone_angle.clamp(0.0, outer);
            ModelLightKind::Spot { angle: (outer * 2.0).to_degrees().min(179.0), softness: 1.0 - inner / outer }
        }
    };
    // Brightest colour times intensity is the light a unit away; it reaches a hundredth of that
    // unit's light at the square root of a hundred times it.
    let peak = intensity * color.iter().copied().fold(0.0, f32::max);
    let range = match kind {
        ModelLightKind::Sun => 0.0,
        _ => light.range().map(|r| r * scale).filter(|r| r.is_finite() && *r > 0.0).unwrap_or_else(|| (peak * 100.0).sqrt()).clamp(0.1, 100_000.0),
    };
    Some(ModelLight { kind, color, intensity, range })
}

/// A node's camera, its distances scaled as the model is; `None` for one with values no camera can
/// have.
fn model_camera(camera: &gltf::Camera<'_>, scale: f32) -> Option<ModelCamera> {
    let fine = |v: f32| v.is_finite() && v > 0.0;
    let camera = match camera.projection() {
        gltf::camera::Projection::Perspective(p) => {
            let fov = p.yfov().to_degrees();
            (fine(fov) && fov < 180.0 && fine(p.znear())).then(|| ModelCamera::Perspective {
                fov,
                near: p.znear(),
                far: p.zfar().filter(|f| fine(*f) && *f > p.znear()),
            })
        }
        gltf::camera::Projection::Orthographic(o) => (fine(o.ymag()) && o.znear().is_finite() && o.znear() >= 0.0 && fine(o.zfar()) && o.zfar() > o.znear())
            .then(|| ModelCamera::Orthographic { size: o.ymag(), near: o.znear(), far: o.zfar() }),
    }?;
    Some(match camera {
        ModelCamera::Perspective { fov, near, far } => ModelCamera::Perspective { fov, near: near * scale, far: far.map(|f| f * scale) },
        ModelCamera::Orthographic { size, near, far } => ModelCamera::Orthographic { size: size * scale, near: near * scale, far: far * scale },
    })
}

/// Most objects one model is placed as.
pub const MAX_MODEL_NODES: usize = 10_000;

/// The nodes of a glTF model's default scene, each parent before its children, as objects of the
/// engine: the top ones with the import settings' scale and up axis. A node's simpler levels of
/// detail are not objects: its own mesh brings them. A model whose animations or
/// skins move its nodes together is refused: it is placed as one object.
pub fn model_nodes(path: &Path) -> Result<Vec<ModelNode>, String> {
    if neutral::reads(&extension_of(path)) {
        return Err(format!("{}: only glTF models (.glb, .gltf) are placed as objects", path.display()));
    }
    let settings = import::ImportSettings::read_for(path)?.and_then(|s| s.model).unwrap_or_default();
    let (bytes, _) = read_limited(path)?;
    let gltf = read_gltf(path, &bytes)?;
    if gltf.animations().len() > 0 || gltf.skins().len() > 0 {
        return Err(format!("{}: its animations or skins move its parts together, so it is placed as one object", path.display()));
    }
    let scene = gltf.default_scene().or_else(|| gltf.scenes().next()).ok_or_else(|| format!("{}: the model has no scene", path.display()))?;
    let names = node_names(&gltf);
    let root = glam::Mat4::from_scale(glam::Vec3::splat(settings.scale)) * up_axis(settings.up_axis);
    let mut nodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // A node's simpler levels of detail come with it, not as objects of their own.
    let simpler = detail::left_out(&names, 0);
    // Depth first, so each parent comes before its children.
    let mut stack: Vec<(gltf::Node<'_>, Option<usize>, usize)> = scene.nodes().collect::<Vec<_>>().into_iter().rev().map(|n| (n, None, 0)).collect();
    while let Some((node, parent, depth)) = stack.pop() {
        if depth > 64 {
            return Err(format!("{}: the node tree is too deep", path.display()));
        }
        if !seen.insert(node.index()) {
            return Err(format!("{}: node {} is in the tree twice", path.display(), names[node.index()]));
        }
        if simpler.contains(&node.index()) {
            continue;
        }
        if nodes.len() >= MAX_MODEL_NODES {
            return Err(format!("{}: models are placed as at most {MAX_MODEL_NODES} objects", path.display()));
        }
        let own = glam::Mat4::from_cols_array_2d(&node.transform().matrix());
        let (scale, rotation, translation) = if parent.is_none() {
            (root * own).to_scale_rotation_translation()
        } else {
            let (t, r, s) = node.transform().decomposed();
            (glam::Vec3::from(s), glam::Quat::from_array(r).normalize(), glam::Vec3::from(t))
        };
        let finite = translation.is_finite() && rotation.is_finite() && scale.is_finite();
        let at = nodes.len();
        nodes.push(ModelNode {
            name: names[node.index()].clone(),
            parent,
            translation: if finite { translation.to_array() } else { [0.0; 3] },
            rotation: if finite { rotation.to_array() } else { [0.0, 0.0, 0.0, 1.0] },
            scale: if finite { scale.to_array() } else { [1.0; 3] },
            mesh: node.mesh().is_some_and(|m| m.primitives().any(|p| p.mode() == gltf::mesh::Mode::Triangles)),
            light: node.light().as_ref().and_then(|l| model_light(l, settings.scale)),
            camera: node.camera().as_ref().and_then(|c| model_camera(c, settings.scale)),
            properties: node.extras().as_ref().and_then(|raw| serde_json::from_str(raw.get()).ok()).unwrap_or_default(),
        });
        stack.extend(node.children().collect::<Vec<_>>().into_iter().rev().map(|c| (c, Some(at), depth + 1)));
    }
    Ok(nodes)
}

/// The triangles of node `node` (named as [`model_nodes`] names it) of a glTF model, in the node's
/// own space: placed as objects, the object's transform puts them where they go.
pub fn load_model_node(path: &Path, node: &str) -> Result<MeshData, String> {
    if neutral::reads(&extension_of(path)) {
        return Err(format!("{}: only glTF models (.glb, .gltf) are placed as objects", path.display()));
    }
    load_gltf(path, Some(node))
}

/// Every node's name, unique in the file (see [`ModelNode::name`]), by node index.
fn node_names(gltf: &gltf::Gltf) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    gltf.nodes()
        .map(|node| {
            let base = node.name().map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| format!("Node {}", node.index()), str::to_owned);
            let mut name = base.clone();
            let mut count = 2;
            while !taken.insert(name.clone()) {
                name = format!("{base} {count}");
                count += 1;
            }
            name
        })
        .collect()
}

/// How the model's axes turn to the engine's (Y up).
fn up_axis(axis: import::UpAxis) -> glam::Mat4 {
    match axis {
        import::UpAxis::Y => glam::Mat4::IDENTITY,
        // Z up, Y forward becomes Y up, Z toward the viewer.
        import::UpAxis::Z => glam::Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    }
}

/// A glTF model: all of it, or only node `only`'s triangles in its own space; with its simpler
/// levels of detail (see [`detail`]) when its nodes are named for them.
fn load_gltf(path: &Path, only: Option<&str>) -> Result<MeshData, String> {
    let settings = import::ImportSettings::read_for(path)?.and_then(|s| s.model).unwrap_or_default();
    let (bytes, modified) = read_limited(path)?;
    let gltf = read_gltf(path, &bytes)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut buffers: Vec<Vec<u8>> = Vec::new();
    for buffer in gltf.buffers() {
        let data = match buffer.source() {
            gltf::buffer::Source::Bin => gltf.blob.clone().ok_or_else(|| format!("{}: the binary chunk is missing", path.display()))?,
            gltf::buffer::Source::Uri(uri) if uri.starts_with("data:") => {
                data_uri::decode(uri).map_err(|e| format!("{}: buffer {}: {e}", path.display(), buffer.index()))?
            }
            gltf::buffer::Source::Uri(uri) => {
                let file = buffer_path(folder, uri).ok_or_else(|| format!("{}: buffer {uri} must be a file next to the model", path.display()))?;
                read_limited(&file)?.0
            }
        };
        if data.len() < buffer.length() {
            return Err(format!("{}: buffer {} is shorter than it says", path.display(), buffer.index()));
        }
        buffers.push(data);
    }
    let names = node_names(&gltf);
    // Each level of a node or of the whole model is a mesh of its own.
    let id = |level: u32| {
        let key = only.map_or_else(|| path.to_path_buf(), |node| path.join(node));
        file_id(&if level == 0 { key } else { key.join(format!("level {level}")) }, modified)
    };
    let read = Read { path, gltf: &gltf, buffers: &buffers, folder, settings: &settings };
    let mut mesh = match only {
        None => {
            let mut mesh = gather(&read, None, &detail::left_out(&names, 0), id(0))?;
            // An animated model's levels each have the whole skeleton, its nodes in the same order,
            // so one pose moves any of them.
            for level in 1..detail::level_count(&names) {
                mesh.levels.push(Arc::new(gather(&read, None, &detail::left_out(&names, level), id(level))?));
            }
            mesh
        }
        Some(name) => {
            let index = names.iter().position(|n| n == name).ok_or_else(|| format!("{}: it has no node named {name}", path.display()))?;
            let mut mesh = gather(&read, Some(index), &HashSet::new(), id(0))?;
            // A node named for a level brings the simpler levels of its name.
            if let Some((base, own)) = detail::tagged(name) {
                let mut simpler: Vec<(u32, usize)> =
                    names.iter().enumerate().filter_map(|(i, n)| detail::tagged(n).filter(|(b, l)| *b == base && *l > own).map(|(_, l)| (l, i))).collect();
                simpler.sort_unstable();
                for (level, index) in simpler {
                    mesh.levels.push(Arc::new(gather(&read, Some(index), &HashSet::new(), id(level))?));
                }
            }
            mesh
        }
    };
    if !mesh.levels.is_empty() {
        mesh.detail_size = settings.detail_size();
    }
    Ok(mesh)
}

/// A glTF file as read, for gathering its meshes.
struct Read<'a> {
    path: &'a Path,
    gltf: &'a gltf::Gltf,
    buffers: &'a [Vec<u8>],
    folder: &'a Path,
    settings: &'a import::ModelImport,
}

/// The triangles of a glTF file's default scene, but for the nodes in `skip` (and what is under
/// them), or only node `only`'s in its own space, as mesh `id`.
fn gather(read: &Read<'_>, only: Option<usize>, skip: &HashSet<usize>, id: u64) -> Result<MeshData, String> {
    let Read { path, gltf, buffers, folder, settings } = *read;
    let mut mesh = MeshData {
        id,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        uvs2: Vec::new(),
        colors: Vec::new(),
        indices: Vec::new(),
        min: [0.0; 3],
        max: [0.0; 3],
        material: None,
        parts: Vec::new(),
        warnings: Vec::new(),
        skeleton: None,
        version: 0,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    };
    let scene = gltf.default_scene().or_else(|| gltf.scenes().next()).ok_or_else(|| format!("{}: the model has no scene", path.display()))?;
    // Runs of indices and the glTF material each uses.
    let mut runs: Vec<(u32, u32, Option<usize>)> = Vec::new();
    let root = glam::Mat4::from_scale(glam::Vec3::splat(settings.scale)) * up_axis(settings.up_axis);
    let mut rig = Rig::default();
    match only {
        None => {
            for node in scene.nodes() {
                let mut gathered = Gathered { buffers, root, mesh: &mut mesh, runs: &mut runs, rig: &mut rig, alone: false, skip };
                add_node(&node, glam::Mat4::IDENTITY, &mut gathered, 0).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Some(index) => {
            let node = gltf.nodes().nth(index).ok_or_else(|| format!("{}: it has no node {index}", path.display()))?;
            let mut gathered = Gathered { buffers, root: glam::Mat4::IDENTITY, mesh: &mut mesh, runs: &mut runs, rig: &mut rig, alone: true, skip };
            add_node(&node, glam::Mat4::IDENTITY, &mut gathered, 0).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    if only.is_none() && (gltf.animations().len() > 0 || gltf.skins().len() > 0) {
        let skeleton = rig_skeleton(gltf, &scene, buffers, rig, root, &mut mesh).map_err(|e| format!("{}: {e}", path.display()))?;
        // Skinned parts stand as their joints hold them.
        let rest = skeleton.posed(&mesh, None, 0.0, false, mesh.id, 0);
        mesh.positions = rest.positions;
        mesh.normals = rest.normals;
        // The morphs move the parts as they stand: their bound movements, skinned at rest.
        let matrices = skeleton.skin_matrices(&skeleton.pose(None, 0.0));
        for morph in &mut mesh.morphs {
            for (k, v) in morph.vertices.iter().enumerate() {
                let m = skeleton.vertex_matrix(*v as usize, &matrices);
                let (turn, normals) = (glam::Mat3::from_mat4(m), glam::Mat3::from_mat4(m).inverse().transpose());
                morph.positions[k] = (turn * glam::Vec3::from(morph.bound_positions[k])).to_array();
                morph.normals[k] = (normals * glam::Vec3::from(morph.bound_normals[k])).to_array();
            }
        }
        mesh.skeleton = Some(Arc::new(skeleton));
    } else {
        for morph in &mut mesh.morphs {
            morph.bound_positions = Vec::new();
            morph.bound_normals = Vec::new();
        }
    }
    let mut materials: HashMap<usize, ModelMaterial> = HashMap::new();
    for (first, count, index) in runs {
        let material = match index.and_then(|i| gltf.materials().nth(i).map(|m| (i, m))) {
            Some((i, m)) => {
                if let std::collections::hash_map::Entry::Vacant(slot) = materials.entry(i) {
                    slot.insert(model_material(&m, buffers, folder, mesh.id, &mut mesh.warnings).map_err(|e| format!("{}: {e}", path.display()))?);
                }
                materials.get(&i).cloned()
            }
            None => None,
        };
        mesh.parts.push(MeshPart { first, count, material });
    }
    mesh.material = mesh.parts.iter().find_map(|p| p.material.clone());
    if mesh.indices.is_empty() {
        return Err(format!("{}: the model has no triangles", path.display()));
    }
    let (mut min, mut max) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
    for p in &mesh.positions {
        min = min.min(glam::Vec3::from(*p));
        max = max.max(glam::Vec3::from(*p));
    }
    mesh.min = min.to_array();
    mesh.max = max.to_array();
    Ok(mesh)
}

/// Extensions a glTF file may require that no reader on the licence list decodes, with how to
/// export without them.
const COMPRESSED: [(&str, &str); 2] = [
    (
        "KHR_draco_mesh_compression",
        "its meshes are compressed with Draco, which Bayleaf does not read; export it again with Compression turned off (Blender's glTF exporter: Data > Compression)",
    ),
    (
        "EXT_meshopt_compression",
        "its meshes are compressed with meshopt, which Bayleaf does not read; export it again without meshopt compression (gltfpack and similar tools add it with their -c option)",
    ),
];

/// A glTF file's document, read and checked. A file that needs a compression extension Bayleaf
/// does not read says how to export it instead (the check alone would only name the extension).
fn read_gltf(path: &Path, bytes: &[u8]) -> Result<gltf::Gltf, String> {
    let unchecked = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| format!("{}: not a glTF 2.0 model: {e}", path.display()))?;
    for required in unchecked.extensions_required() {
        if let Some((_, why)) = COMPRESSED.iter().find(|(name, _)| *name == required) {
            return Err(format!("{}: {why}", path.display()));
        }
    }
    gltf::Gltf::from_slice(bytes).map_err(|e| format!("{}: not a glTF 2.0 model: {e}", path.display()))
}

/// A buffer file named by `uri`, only directly beside the model or below it.
fn buffer_path(folder: &Path, uri: &str) -> Option<PathBuf> {
    let relative = Path::new(uri);
    if relative.is_absolute() || relative.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    Some(folder.join(relative))
}

/// The base colour, metallic, roughness, images, emission, alpha and sides of a glTF material.
fn model_material(
    material: &gltf::Material<'_>,
    buffers: &[Vec<u8>],
    folder: &Path,
    model_id: u64,
    warnings: &mut Vec<String>,
) -> Result<ModelMaterial, String> {
    let pbr = material.pbr_metallic_roughness();
    let name = material.name().unwrap_or("unnamed");
    let mut second_uvs = 0u8;
    let mut transforms: Vec<UvTransform> = Vec::new();
    // Each image with the set of texture coordinates it reads (its transform may name another).
    let mut read = |slot: usize, found: Option<(gltf::Texture<'_>, u32, Option<gltf::texture::TextureTransform<'_>>)>| -> Result<Option<Arc<Image>>, String> {
        let Some((texture, tex_coord, transform)) = found else { return Ok(None) };
        let what = ModelMaterial::IMAGE_ORDER[slot];
        let set = transform.as_ref().and_then(|t| t.tex_coord()).unwrap_or(tex_coord);
        match set {
            0 => {}
            1 => second_uvs |= 1 << slot,
            _ => warnings
                .push(format!("material {name}: the {what} image reads texture coordinates {set}; only the first two sets are read, so it reads the first")),
        }
        if let Some(t) = transform {
            transforms.push(UvTransform { offset: t.offset(), rotation: t.rotation(), scale: t.scale(), set: u8::from(set == 1) });
        }
        texture_image(&texture, buffers, folder, model_id).map(Some).map_err(|e| format!("{what} image: {e}"))
    };
    let image = read(0, pbr.base_color_texture().map(|i| (i.texture(), i.tex_coord(), i.texture_transform())))?;
    let metal_roughness = read(1, pbr.metallic_roughness_texture().map(|i| (i.texture(), i.tex_coord(), i.texture_transform())))?.map(as_data);
    let normal = read(2, material.normal_texture().map(|i| (i.texture(), i.tex_coord(), None)))?.map(as_data);
    let occlusion_texture = material.occlusion_texture();
    let occlusion_strength = occlusion_texture.as_ref().map_or(1.0, |o| o.strength());
    let occlusion = read(3, occlusion_texture.map(|i| (i.texture(), i.tex_coord(), None)))?.map(as_data);
    let emissive_image = read(4, material.emissive_texture().map(|i| (i.texture(), i.tex_coord(), i.texture_transform())))?;
    // One transform for the material: the first image's. Others that differ are named.
    let uv_transform = transforms.first().copied().filter(|t| t.offset.iter().chain(&t.scale).chain([&t.rotation]).all(|v| v.is_finite()));
    if transforms.iter().any(|t| Some(*t) != uv_transform) {
        warnings.push(format!("material {name}: its images move their texture coordinates differently; all of them use the base colour image's"));
    }
    let finite = |v: f32, fallback: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { fallback };
    let strength = material.emissive_strength().filter(|s| s.is_finite() && *s >= 0.0).unwrap_or(1.0);
    let alpha = match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Mask => AlphaMode::Mask(finite(material.alpha_cutoff().unwrap_or(0.5), 0.5)),
        gltf::material::AlphaMode::Blend => AlphaMode::Blend,
    };
    Ok(ModelMaterial {
        base_color: pbr.base_color_factor().map(|c| finite(c, 1.0)),
        metallic: finite(pbr.metallic_factor(), 1.0),
        roughness: finite(pbr.roughness_factor(), 1.0),
        image,
        metal_roughness,
        normal,
        occlusion,
        occlusion_strength: finite(occlusion_strength, 1.0),
        emissive: material.emissive_factor().map(|c| finite(c, 0.0) * strength),
        emissive_image,
        alpha,
        double_sided: material.double_sided(),
        unlit: material.unlit(),
        second_uvs,
        uv_transform,
    })
}

/// The same image read as plain numbers (a model's normal or metallic and roughness image).
fn as_data(image: Arc<Image>) -> Arc<Image> {
    if image.data {
        return image;
    }
    // Its own id: the same file may also be shown as a colour.
    Arc::new(Image { data: true, id: image.id ^ 0x2, ..(*image).clone() })
}

/// The image a glTF texture shows: inside the binary buffer, or a file beside the model.
fn texture_image(texture: &gltf::Texture<'_>, buffers: &[Vec<u8>], folder: &Path, model_id: u64) -> Result<Arc<Image>, String> {
    let source = texture.source();
    let bytes = match source.source() {
        gltf::image::Source::View { view, .. } => {
            let buffer = buffers.get(view.buffer().index()).ok_or("its buffer is missing")?;
            let end = view.offset().checked_add(view.length()).ok_or("it lies outside its buffer")?;
            buffer.get(view.offset()..end).ok_or("it lies outside its buffer")?.to_vec()
        }
        gltf::image::Source::Uri { uri, .. } if uri.starts_with("data:") => data_uri::decode(uri)?,
        gltf::image::Source::Uri { uri, .. } => {
            let file = buffer_path(folder, uri).ok_or_else(|| format!("{uri} must be a file next to the model"))?;
            read_limited(&file)?.0
        }
    };
    let mut image = decode_image(&bytes)?;
    // Distinct from the model's id and from its other images.
    image.id = (model_id ^ (source.index() as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1;
    Ok(Arc::new(image))
}
/// What a model's vertices are bound to, gathered as its parts are read.
#[derive(Default)]
struct Rig {
    bindings: Vec<skeleton::Binding>,
    /// Binding index by skin and joint, or (no skin) by node.
    binding_of: HashMap<(Option<usize>, usize), u16>,
    /// Each skin's inverse bind matrices.
    skins: HashMap<usize, Vec<glam::Mat4>>,
    vertex_bindings: Vec<[u16; 4]>,
    vertex_weights: Vec<[f32; 4]>,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
}

impl Rig {
    fn bind(&mut self, key: (Option<usize>, usize), binding: impl FnOnce() -> Result<skeleton::Binding, String>) -> Result<u16, String> {
        if let Some(index) = self.binding_of.get(&key) {
            return Ok(*index);
        }
        let index = u16::try_from(self.bindings.len()).map_err(|_| "the model has more than 65535 joints and parts".to_owned())?;
        self.bindings.push(binding()?);
        self.binding_of.insert(key, index);
        Ok(index)
    }
}

/// A skinned part's skin, and its vertices' joints and weights.
type Skinned<'a, 'b> = (&'a gltf::Skin<'b>, &'a [[u16; 4]], &'a [[f32; 4]]);

/// A part's vertices as read, and its node's matrix into the model's space.
#[derive(Clone, Copy)]
struct Part<'a> {
    positions: &'a [[f32; 3]],
    normals: &'a [[f32; 3]],
    local: glam::Mat4,
    local_normals: glam::Mat3,
}

/// Where a model's parts are gathered.
struct Gathered<'a> {
    buffers: &'a [Vec<u8>],
    root: glam::Mat4,
    mesh: &'a mut MeshData,
    runs: &'a mut Vec<(u32, u32, Option<usize>)>,
    rig: &'a mut Rig,
    /// Only this node's own triangles, in its own space: no transform, no children.
    alone: bool,
    /// Nodes left out, with what is under them (other levels of detail).
    skip: &'a HashSet<usize>,
}

/// The skeleton of a glTF model: its nodes at rest, the bindings its parts gathered, and its
/// animations.
fn rig_skeleton(
    gltf: &gltf::Gltf,
    scene: &gltf::Scene<'_>,
    buffers: &[Vec<u8>],
    rig: Rig,
    root: glam::Mat4,
    mesh: &mut MeshData,
) -> Result<skeleton::Skeleton, String> {
    let morphs: Vec<String> = mesh.morphs.iter().map(|m| m.name.clone()).collect();
    let warnings = &mut mesh.warnings;
    let mut nodes: Vec<skeleton::Node> = gltf
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            skeleton::Node { parent: None, translation: glam::Vec3::from(t), rotation: glam::Quat::from_array(r).normalize(), scale: glam::Vec3::from(s) }
        })
        .collect();
    for node in gltf.nodes() {
        for child in node.children() {
            if let Some(slot) = nodes.get_mut(child.index()) {
                slot.parent = Some(node.index());
            }
        }
    }
    // Parents before children: down from the scene's roots, then any node left over.
    let mut order = Vec::with_capacity(nodes.len());
    let mut seen = vec![false; nodes.len()];
    let mut stack: Vec<usize> = scene.nodes().map(|n| n.index()).collect();
    stack.extend((0..nodes.len()).filter(|i| nodes[*i].parent.is_none()));
    stack.reverse();
    while let Some(i) = stack.pop() {
        if seen.get(i).copied().unwrap_or(true) {
            continue;
        }
        seen[i] = true;
        order.push(i);
        if let Some(node) = gltf.nodes().nth(i) {
            stack.extend(node.children().map(|c| c.index()).collect::<Vec<_>>().into_iter().rev());
        }
    }
    let mut animations = Vec::new();
    let mut keys = 0usize;
    for animation in gltf.animations() {
        let name = animation.name().map_or_else(|| format!("Animation {}", animation.index() + 1), str::to_owned);
        let mut channels = Vec::new();
        let mut weight_channels = Vec::new();
        let mut duration = 0.0f32;
        for channel in animation.channels() {
            let reader = channel.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let property = match channel.target().property() {
                gltf::animation::Property::Translation => skeleton::Property::Translation,
                gltf::animation::Property::Rotation => skeleton::Property::Rotation,
                gltf::animation::Property::Scale => skeleton::Property::Scale,
                gltf::animation::Property::MorphTargetWeights => {
                    match weight_channel(&channel, &reader, &morphs, &name) {
                        Ok(Some(weights)) => {
                            keys += weights.values.len();
                            if keys > skeleton::MAX_KEYS {
                                return Err(format!("the animations have more than {} keys", skeleton::MAX_KEYS));
                            }
                            duration = duration.max(weights.times.last().copied().unwrap_or(0.0));
                            weight_channels.push(weights);
                        }
                        Ok(None) => {}
                        Err(e) => warnings.push(e),
                    }
                    continue;
                }
            };
            let times: Vec<f32> = reader.read_inputs().ok_or_else(|| format!("{name}: a channel has no key times"))?.collect();
            let mut values: Vec<[f32; 4]> = match reader.read_outputs() {
                Some(gltf::animation::util::ReadOutputs::Translations(v)) | Some(gltf::animation::util::ReadOutputs::Scales(v)) => {
                    v.map(|[x, y, z]| [x, y, z, 0.0]).collect()
                }
                Some(gltf::animation::util::ReadOutputs::Rotations(v)) => v.into_f32().collect(),
                _ => return Err(format!("{name}: a channel has no key values")),
            };
            let interpolation = channel.sampler().interpolation();
            if interpolation == gltf::animation::Interpolation::CubicSpline {
                // In-tangent, value, out-tangent for each key: the values.
                values = values.chunks(3).filter_map(|c| c.get(1).copied()).collect();
            }
            keys += times.len();
            if keys > skeleton::MAX_KEYS {
                return Err(format!("the animations have more than {} keys", skeleton::MAX_KEYS));
            }
            if values.len() != times.len() || times.windows(2).any(|w| w[0] > w[1]) || times.iter().any(|t| !t.is_finite()) {
                warnings.push(format!("{name}: a channel with keys out of order or unmatched is left out"));
                continue;
            }
            duration = duration.max(times.last().copied().unwrap_or(0.0));
            let step = interpolation == gltf::animation::Interpolation::Step;
            channels.push(skeleton::Channel { node: channel.target().node().index(), property, step, times, values });
        }
        animations.push(skeleton::Animation { name, duration, channels, weights: weight_channels });
    }
    let names = gltf.nodes().map(|n| n.name().map_or_else(|| format!("Node {}", n.index() + 1), str::to_owned)).collect();
    let mut skeleton = skeleton::Skeleton {
        nodes,
        order,
        bindings: rig.bindings,
        vertex_bindings: rig.vertex_bindings,
        vertex_weights: rig.vertex_weights,
        positions: rig.positions,
        normals: rig.normals,
        root,
        animations,
        names,
        binding_bounds: Vec::new(),
        morph_weights: mesh.morph_weights.clone(),
    };
    skeleton.binding_bounds = skeleton.bounds_of_bindings();
    Ok(skeleton)
}

/// An animation channel of morph weights: the model's morph each of the node's mesh's targets is,
/// and each key's weights. `None` for a node without morphs; an error says why it is left out.
fn weight_channel<'a, 's, F>(
    channel: &gltf::animation::Channel<'a>,
    reader: &gltf::animation::Reader<'a, 's, F>,
    morphs: &[String],
    animation: &str,
) -> Result<Option<skeleton::WeightChannel>, String>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let node = channel.target().node();
    let Some(mesh) = node.mesh() else { return Ok(None) };
    let count = mesh.primitives().map(|p| p.morph_targets().len()).max().unwrap_or(0);
    if count == 0 {
        return Ok(None);
    }
    let names = morph::target_names(&mesh, count);
    let targets: Vec<usize> = names.iter().map(|n| morphs.iter().position(|m| m == n).unwrap_or(usize::MAX)).collect();
    let times: Vec<f32> = reader.read_inputs().ok_or_else(|| format!("{animation}: a channel has no key times"))?.collect();
    let mut values: Vec<f32> = match reader.read_outputs() {
        Some(gltf::animation::util::ReadOutputs::MorphTargetWeights(w)) => w.into_f32().collect(),
        _ => return Err(format!("{animation}: a channel of morph weights has no values")),
    };
    if channel.sampler().interpolation() == gltf::animation::Interpolation::CubicSpline {
        // In-tangents, values, out-tangents for each key: the values.
        values = values.chunks(count * 3).flat_map(|c| c.get(count..count * 2).unwrap_or_default().to_vec()).collect();
    }
    if values.len() != times.len() * count || times.windows(2).any(|w| w[0] > w[1]) || times.iter().any(|t| !t.is_finite()) {
        return Err(format!("{animation}: a channel of morph weights with keys out of order or unmatched is left out"));
    }
    let step = channel.sampler().interpolation() == gltf::animation::Interpolation::Step;
    Ok(Some(skeleton::WeightChannel { morphs: targets, step, times, values }))
}

fn add_node(node: &gltf::Node<'_>, parent: glam::Mat4, gathered: &mut Gathered<'_>, depth: usize) -> Result<(), String> {
    if depth > 64 {
        return Err("the node tree is too deep".to_owned());
    }
    if gathered.skip.contains(&node.index()) {
        return Ok(());
    }
    let (buffers, root) = (gathered.buffers, gathered.root);
    let local = if gathered.alone { glam::Mat4::IDENTITY } else { parent * glam::Mat4::from_cols_array_2d(&node.transform().matrix()) };
    let world = root * local;
    let normal_matrix = glam::Mat3::from_mat4(world).inverse().transpose();
    let local_normals = glam::Mat3::from_mat4(local).inverse().transpose();
    if let Some(gltf_mesh) = node.mesh() {
        for primitive in gltf_mesh.primitives() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<[f32; 3]> = positions.collect();
            let mesh = &mut *gathered.mesh;
            if mesh.positions.len() + positions.len() > MAX_VERTICES {
                return Err(format!("models may have at most {MAX_VERTICES} vertices"));
            }
            let base = mesh.positions.len() as u32;
            let count = positions.len();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(indices) => indices.into_u32().collect(),
                None => (0..count as u32).collect(),
            };
            if indices.iter().any(|i| *i as usize >= count) {
                return Err("a triangle uses a vertex that does not exist".to_owned());
            }
            let normals: Vec<[f32; 3]> = match reader.read_normals() {
                Some(normals) => normals.collect(),
                None => flat_normals(&positions, &indices),
            };
            let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                Some(uvs) => uvs.into_f32().collect(),
                None => vec![[0.0, 0.0]; count],
            };
            let uvs2: Option<Vec<[f32; 2]>> = reader.read_tex_coords(1).map(|uvs| uvs.into_f32().collect());
            let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|colors| colors.into_rgba_f32().collect());
            if normals.len() != count
                || uvs.len() != count
                || uvs2.as_ref().is_some_and(|u| u.len() != count)
                || colors.as_ref().is_some_and(|c| c.len() != count)
            {
                return Err("a mesh part has a different number of normals, texture coordinates or colours than positions".to_owned());
            }
            mesh.positions.extend(positions.iter().map(|p| world.transform_point3(glam::Vec3::from(*p)).to_array()));
            mesh.normals.extend(normals.iter().map(|n| (normal_matrix * glam::Vec3::from(*n)).normalize_or_zero().to_array()));
            // Parts without a second set read the first; parts without colours are white.
            if uvs2.is_some() || !mesh.uvs2.is_empty() {
                let pad = mesh.uvs[mesh.uvs2.len()..].to_vec();
                mesh.uvs2.extend(pad);
                mesh.uvs2.extend(uvs2.unwrap_or_else(|| uvs.clone()));
            }
            mesh.uvs.extend(uvs);
            if colors.is_some() || !mesh.colors.is_empty() {
                mesh.colors.resize(base as usize, [1.0; 4]);
                mesh.colors.extend(colors.unwrap_or_else(|| vec![[1.0; 4]; count]));
            }
            let (first, index_count) = (mesh.indices.len() as u32, indices.len() as u32);
            // A mirrored node turns its triangles inside out; their corners go the other way round
            // so their front stays their front.
            let mirrored = world.determinant() < 0.0;
            mesh.indices.extend(indices.chunks(3).flat_map(|t| match *t {
                [a, b, c] if mirrored => vec![base + a, base + c, base + b],
                _ => t.iter().map(|i| base + i).collect(),
            }));
            // Neighbouring parts with the same material draw as one.
            let material = primitive.material().index();
            match gathered.runs.last_mut() {
                Some(last) if last.2 == material && last.0 + last.1 == first => last.1 += index_count,
                _ => gathered.runs.push((first, index_count, material)),
            }
            let skin = node.skin().and_then(|skin| {
                let joints: Vec<[u16; 4]> = reader.read_joints(0)?.into_u16().collect();
                let weights: Vec<[f32; 4]> = reader.read_weights(0)?.into_f32().collect();
                Some((skin, joints, weights))
            });
            // Its morph targets, by the mesh's names for them; a skinned part's are in its skin's
            // space, as its vertices are.
            let names = morph::target_names(&gltf_mesh, primitive.morph_targets().len());
            let targets: Vec<morph::Target> = reader
                .read_morph_targets()
                .zip(&names)
                .map(|((p, n, _), name)| morph::Target {
                    name: name.clone(),
                    positions: p.map(Iterator::collect).unwrap_or_default(),
                    normals: n.map(Iterator::collect).unwrap_or_default(),
                })
                .collect();
            if targets.iter().any(|t| t.positions.len() != count && !t.positions.is_empty() || t.normals.len() != count && !t.normals.is_empty()) {
                return Err("a morph target moves a different number of vertices than its part has".to_owned());
            }
            if !targets.is_empty() {
                let to_bound = if skin.is_some() { glam::Mat4::IDENTITY } else { local };
                morph::add_targets(gathered.mesh, base, targets, world, to_bound)?;
                // The file's weights: the node's, else the mesh's.
                if let Some(defaults) = node.weights().or_else(|| gltf_mesh.weights()) {
                    for (name, weight) in names.iter().zip(defaults) {
                        if let Some(i) = gathered.mesh.morphs.iter().position(|m| &m.name == name) {
                            gathered.mesh.morph_weights[i] = if weight.is_finite() { *weight } else { 0.0 };
                        }
                    }
                }
            }
            let part = Part { positions: &positions, normals: &normals, local, local_normals };
            bind_part(node.index(), skin.as_ref().map(|(s, j, w)| (s, j.as_slice(), w.as_slice())), &part, gathered)?;
        }
    }
    if !gathered.alone {
        for child in node.children() {
            add_node(&child, local, gathered, depth + 1)?;
        }
    }
    Ok(())
}

/// What a part's vertices follow when the model moves: its skin's joints by their weights, or
/// else its own node.
fn bind_part(node: usize, skinned: Option<Skinned<'_, '_>>, part: &Part<'_>, gathered: &mut Gathered<'_>) -> Result<(), String> {
    let buffers = gathered.buffers;
    let rig = &mut *gathered.rig;
    let Part { positions, normals, local, local_normals } = *part;
    let count = positions.len();
    if let Some((skin, joints, weights)) = skinned {
        if joints.len() != count || weights.len() != count {
            return Err("a skinned part has a different number of joints or weights than positions".to_owned());
        }
        rig.skins.entry(skin.index()).or_insert_with(|| {
            skin.reader(|b| buffers.get(b.index()).map(Vec::as_slice))
                .read_inverse_bind_matrices()
                .map(|m| m.map(|c| glam::Mat4::from_cols_array_2d(&c)).collect())
                .unwrap_or_default()
        });
        for (joint_set, weight_set) in joints.iter().zip(weights) {
            let mut bound = [0u16; 4];
            for (slot, joint) in bound.iter_mut().zip(joint_set) {
                let joint = usize::from(*joint);
                let inverse = rig.skins.get(&skin.index()).and_then(|m| m.get(joint)).copied().unwrap_or(glam::Mat4::IDENTITY);
                let node = skin.joints().nth(joint).map(|n| n.index()).ok_or("a vertex names a joint its skin does not have")?;
                *slot = rig.bind((Some(skin.index()), joint), || Ok(skeleton::Binding { node, inverse_bind: inverse }))?;
            }
            let total: f32 = weight_set.iter().filter(|w| w.is_finite() && **w > 0.0).sum();
            let weights = if total > 0.0 { weight_set.map(|w| if w.is_finite() && w > 0.0 { w / total } else { 0.0 }) } else { [1.0, 0.0, 0.0, 0.0] };
            rig.vertex_bindings.push(bound);
            rig.vertex_weights.push(weights);
        }
        // A skinned part's vertices are in its skin's space: its own node does not move them.
        rig.positions.extend_from_slice(positions);
        rig.normals.extend_from_slice(normals);
    } else {
        let inverse = local.inverse();
        let bound = rig.bind((None, node), || Ok(skeleton::Binding { node, inverse_bind: inverse }))?;
        rig.vertex_bindings.extend(std::iter::repeat_n([bound, 0, 0, 0], count));
        rig.vertex_weights.extend(std::iter::repeat_n([1.0, 0.0, 0.0, 0.0], count));
        rig.positions.extend(positions.iter().map(|p| local.transform_point3(glam::Vec3::from(*p)).to_array()));
        rig.normals.extend(normals.iter().map(|n| (local_normals * glam::Vec3::from(*n)).normalize_or_zero().to_array()));
    }
    Ok(())
}

/// Each vertex gets the normal of the last triangle that uses it; for models without normals.
fn flat_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| glam::Vec3::from(positions[i as usize]));
        let n = (b - a).cross(c - a).normalize_or(glam::Vec3::Y).to_array();
        for i in tri {
            normals[*i as usize] = n;
        }
    }
    normals
}

/// The file read for a path (itself, or its stand-in), and when it and its import settings last changed.
type Seen = (PathBuf, Option<SystemTime>, Option<SystemTime>);

/// Each file's result, by the file read and when it and its import settings last changed.
type Cached<T> = HashMap<PathBuf, (Seen, Result<T, String>)>;

/// Loaded images and models, read again when their file changes.
#[derive(Default)]
pub struct AssetCache {
    images: Cached<Arc<Image>>,
    /// Camera Pictures' sizes, by the file.
    pictures: Cached<picture::PictureFile>,
    models: Cached<Arc<MeshData>>,
    /// Single nodes' triangles, by the file and the node.
    nodes: HashMap<String, Cached<Arc<MeshData>>>,
    /// Meshes with their normals made again, by the mesh's id and how; each with the version of
    /// the mesh it was made from.
    shaded: HashMap<(u64, shading::Normals), (u64, Arc<MeshData>)>,
    /// Meshes with their morphs mixed, by the copy's id (one for each object), with its version.
    morphed: HashMap<u64, (u64, Arc<MeshData>)>,
    /// Fonts' faces, each with its atlas, by the font file.
    fonts: Cached<SharedFace>,
    /// Each font page's picture, by face and page, with the page's version.
    font_pages: HashMap<(u64, usize), (u64, Arc<Image>)>,
    /// The face text draws in when nothing names one: the program's own (see
    /// [`AssetCache::set_fallback_font`]).
    fallback: Option<SharedFace>,
    /// A fallback face was asked for (and baked, or found not to bake): it is not tried again.
    fallback_tried: bool,
    /// When each image and model file was last asked for, in frames ([`AssetCache::next_frame`]).
    used: HashMap<PathBuf, u64>,
    frame: u64,
}

/// What the cache keeps of one file: an image or a model, and its bytes in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFile {
    pub path: PathBuf,
    /// `image` or `model`.
    pub kind: &'static str,
    pub bytes: u64,
}

/// A font's face, shared by what draws with it; its glyphs grow as text needs them.
pub type SharedFace = Arc<std::sync::Mutex<font::FontFace>>;

impl AssetCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn image(&mut self, path: &Path) -> Result<Arc<Image>, String> {
        self.used_now(path);
        cached(&mut self.images, path, |p| load_image(p).map(Arc::new))
    }

    fn used_now(&mut self, path: &Path) {
        match self.used.get_mut(path) {
            Some(frame) => *frame = self.frame,
            None => {
                self.used.insert(path.to_path_buf(), self.frame);
            }
        }
    }

    /// Counts a frame, for which files were asked for last ([`AssetCache::trim`]).
    pub fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// The frames counted so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The images and models kept, each with its bytes in memory.
    pub fn kept(&self) -> Vec<KeptFile> {
        let images = self.images.iter().filter_map(|(path, (_, image))| image.as_ref().ok().map(|i| (path, "image", image_bytes(i))));
        let models =
            self.models.iter().chain(self.nodes.values().flatten()).filter_map(|(path, (_, mesh))| mesh.as_ref().ok().map(|m| (path, "model", mesh_bytes(m))));
        images.chain(models).map(|(path, kind, bytes)| KeptFile { path: path.clone(), kind, bytes }).collect()
    }

    /// Lets go of the images and models nothing else holds now: those whose file is gone (as when
    /// its pack is unloaded) whatever their size, then, least recently asked for first, until those
    /// kept fit `images` and `models` bytes (0: no limit). One asked for in this frame stays.
    /// Returns how many went.
    pub fn trim(&mut self, images: u64, models: u64) -> usize {
        let frame = self.frame;
        let used = &self.used;
        let mut gone = trim_map(&mut self.images, images, |path| used.get(path).copied().unwrap_or(0), frame, image_bytes);
        let mut model_maps: Vec<&mut Cached<Arc<MeshData>>> = std::iter::once(&mut self.models).chain(self.nodes.values_mut()).collect();
        gone += trim_maps(&mut model_maps, models, |path| used.get(path).copied().unwrap_or(0), frame, mesh_bytes);
        let images = &self.images;
        let models = &self.models;
        let nodes = &self.nodes;
        self.used.retain(|path, _| images.contains_key(path) || models.contains_key(path) || nodes.values().any(|n| n.contains_key(path)));
        gone
    }

    /// The Camera Picture at `path`: its size.
    pub fn picture(&mut self, path: &Path) -> Result<picture::PictureFile, String> {
        cached(&mut self.pictures, path, picture::PictureFile::load)
    }

    /// The face of the font at `path`, with its atlas: kept beside it, else in `base`'s
    /// [`font::CACHE_FOLDER`], else baked now and kept there (see [`font::atlas_for`]).
    pub fn font(&mut self, path: &Path, base: &Path) -> Result<SharedFace, String> {
        let cache = base.join(font::CACHE_FOLDER);
        cached(&mut self.fonts, path, |p| font::load_face(p, base, Some(&cache)).map(|face| Arc::new(std::sync::Mutex::new(face))))
    }

    /// Whether the program's own face was given (see [`AssetCache::set_fallback_font`]).
    pub fn fallback_tried(&self) -> bool {
        self.fallback_tried
    }

    /// The program's own face, for text that names no font: `bytes` (a `.ttf` or `.otf`) baked
    /// with the default settings; only the first time, as it does not change while the program runs.
    pub fn set_fallback_font(&mut self, bytes: &[u8]) -> Result<(), String> {
        if std::mem::replace(&mut self.fallback_tried, true) {
            return Ok(());
        }
        let atlas = font::bake(bytes, &import::FontImport::default())?;
        self.fallback = Some(Arc::new(std::sync::Mutex::new(font::FontFace::new(Arc::new(bytes.to_vec()), atlas)?)));
        Ok(())
    }

    /// The program's own face, already baked (as [`AssetCache::set_fallback_font`] would).
    pub fn set_fallback_face(&mut self, face: SharedFace) {
        self.fallback_tried = true;
        self.fallback = Some(face);
    }

    /// The program's own face, when it gave one.
    pub fn fallback_font(&self) -> Option<SharedFace> {
        self.fallback.clone()
    }

    /// Page `page` of `face` as an image, made again only when glyphs were added to it.
    pub fn font_page(&mut self, face: &font::FontFace, page: usize) -> Option<Arc<Image>> {
        let version = face.pages().get(page)?.version;
        if let Some((seen, image)) = self.font_pages.get(&(face.id, page))
            && *seen == version
        {
            return Some(image.clone());
        }
        let image = Arc::new(face.page_image(page)?);
        self.font_pages.insert((face.id, page), (version, image.clone()));
        Some(image)
    }

    pub fn model(&mut self, path: &Path) -> Result<Arc<MeshData>, String> {
        self.used_now(path);
        cached(&mut self.models, path, |p| load_model(p).map(Arc::new))
    }

    /// Node `node`'s triangles of the model at `path` (see [`load_model_node`]); the whole model
    /// when `node` is empty.
    pub fn model_node(&mut self, path: &Path, node: &str) -> Result<Arc<MeshData>, String> {
        if node.is_empty() {
            return self.model(path);
        }
        self.used_now(path);
        let by_file = self.nodes.entry(node.to_owned()).or_default();
        cached(by_file, path, |p| load_model_node(p, node).map(Arc::new))
    }

    /// `mesh` with its normals made again (see [`shading::shaded`]), made once for each version of
    /// the mesh.
    pub fn shaded(&mut self, mesh: &Arc<MeshData>, normals: shading::Normals) -> Arc<MeshData> {
        let key = (mesh.id, normals);
        if let Some((version, made)) = self.shaded.get(&key)
            && *version == mesh.version
        {
            return made.clone();
        }
        // Meshes that are no longer drawn are let go now and then, not kept for good.
        if self.shaded.len() >= MAX_SHADED {
            self.shaded.clear();
        }
        let made = Arc::new(shading::shaded(mesh, normals));
        self.shaded.insert(key, (mesh.version, made.clone()));
        made
    }

    /// `mesh` with its morphs mixed by `weights` for one object (`object`, see
    /// [`morph::morphed_id`]), made again only when the weights change.
    pub fn morphed(&mut self, mesh: &Arc<MeshData>, object: u64, weights: &[f32]) -> Arc<MeshData> {
        let (id, version) = morph::morphed_id(mesh, object, weights);
        if let Some((known, made)) = self.morphed.get(&id)
            && *known == version
        {
            return made.clone();
        }
        if self.morphed.len() >= MAX_SHADED {
            self.morphed.clear();
        }
        let made = Arc::new(morph::morphed(mesh, weights, id, version));
        self.morphed.insert(id, (version, made.clone()));
        made
    }
}

/// How many meshes with their normals made again the cache keeps.
const MAX_SHADED: usize = 512;

/// An image's bytes in memory: its pixels, and its blocks when it has them.
fn image_bytes(image: &Image) -> u64 {
    let blocks: usize = image.blocks.as_ref().map_or(0, |b| b.levels.iter().map(Vec::len).sum());
    (image.rgba.len() + blocks) as u64
}

/// A mesh's bytes in memory: its vertices' parts and its indices.
fn mesh_bytes(mesh: &MeshData) -> u64 {
    let three = (mesh.positions.len() + mesh.normals.len() + mesh.bound_positions.len()) * 12;
    let two = (mesh.uvs.len() + mesh.uvs2.len()) * 8;
    (three + two + mesh.colors.len() * 16 + mesh.indices.len() * 4) as u64
}

fn trim_map<T>(map: &mut Cached<Arc<T>>, budget: u64, used: impl Fn(&Path) -> u64, frame: u64, bytes: impl Fn(&T) -> u64) -> usize {
    trim_maps(&mut [map], budget, used, frame, bytes)
}

/// [`AssetCache::trim`] over maps that share one budget.
fn trim_maps<T>(maps: &mut [&mut Cached<Arc<T>>], budget: u64, used: impl Fn(&Path) -> u64, frame: u64, bytes: impl Fn(&T) -> u64) -> usize {
    let mut gone = 0;
    // Only the cache holds it, and it was not asked for in this frame.
    let free = |value: &Result<Arc<T>, String>, path: &Path| value.as_ref().is_ok_and(|v| Arc::strong_count(v) == 1) && used(path) < frame;
    for map in maps.iter_mut() {
        let before = map.len();
        map.retain(|path, (_, value)| !(free(value, path) && !bayleaf_core::files::is_file(path)));
        gone += before - map.len();
    }
    if budget == 0 {
        return gone;
    }
    let mut total: u64 = maps.iter().flat_map(|m| m.values()).filter_map(|(_, v)| v.as_ref().ok()).map(|v| bytes(v)).sum();
    if total <= budget {
        return gone;
    }
    let mut oldest: Vec<(u64, usize, PathBuf, u64)> = maps
        .iter()
        .enumerate()
        .flat_map(|(n, m)| m.iter().filter(|(path, (_, v))| free(v, path)).map(move |(path, (_, v))| (n, path, v)))
        .filter_map(|(n, path, v)| v.as_ref().ok().map(|v| (used(path), n, path.clone(), bytes(v))))
        .collect();
    oldest.sort_by_key(|(when, ..)| *when);
    for (_, n, path, size) in oldest {
        if total <= budget {
            break;
        }
        maps[n].remove(&path);
        total = total.saturating_sub(size);
        gone += 1;
    }
    gone
}

fn cached<T: Clone>(map: &mut Cached<T>, path: &Path, load: impl Fn(&Path) -> Result<T, String>) -> Result<T, String> {
    // The file read (a stand-in when the game's language gives it one) and its import settings:
    // any of them changing loads it again.
    let read = bayleaf_core::files::stand_in(path);
    let modified = (bayleaf_core::files::modified(&read), settings_modified(&read));
    if let Some(((seen_read, seen_file, seen_settings), result)) = map.get(path)
        && *seen_read == *read
        && (*seen_file, *seen_settings) == modified
        // A file of a pack has no time and never changes while it is there.
        && (modified.0.is_some() || bayleaf_core::files::is_file(&*read))
    {
        return result.clone();
    }
    let seen = (read.into_owned(), modified.0, modified.1);
    let result = load(path);
    map.insert(path.to_path_buf(), (seen, result.clone()));
    result
}

#[cfg(test)]
mod shared_files;
#[cfg(test)]
mod tests;

//! Rendering without a window: a scene to RGBA pixels or a PNG file.

use std::path::Path;

use crate::RenderError;
use crate::extract::Frame;
use crate::gpu::{RenderTarget, Renderer};

/// An RGBA8 image, rows top to bottom.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let start = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels.get(start..start + 4).and_then(|p| p.try_into().ok())
    }

    pub fn write_png(&self, path: &Path) -> Result<(), RenderError> {
        let file = std::fs::File::create(path).map_err(|e| RenderError::Io(format!("cannot create {}: {e}", path.display())))?;
        self.encode_png(std::io::BufWriter::new(file))
    }

    /// The image as PNG file bytes.
    pub fn png_bytes(&self) -> Result<Vec<u8>, RenderError> {
        let mut bytes = Vec::new();
        self.encode_png(&mut bytes)?;
        Ok(bytes)
    }

    fn encode_png(&self, out: impl std::io::Write) -> Result<(), RenderError> {
        let mut encoder = png::Encoder::new(out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = encoder.write_header().map_err(|e| RenderError::Io(e.to_string()))?;
        writer.write_image_data(&self.pixels).map_err(|e| RenderError::Io(e.to_string()))
    }
}

/// What [`HeadlessGpu::render_all`] read back.
pub struct Rendered {
    pub image: Image,
    /// Each Camera Picture the frame drew: its file as the camera names it, and its pixels.
    pub pictures: Vec<(String, Image)>,
    pub depth: Option<crate::DepthPicture>,
    pub stats: crate::RenderStats,
}

/// A device for rendering without a window.
pub struct HeadlessGpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The drawing paths its pictures are drawn with: none until [`Self::with_paths`].
    paths: Vec<crate::path::PathMaker>,
    /// The sample counts it can draw with ([`crate::supported_samples`]).
    samples: Vec<u32>,
}

/// The one graphics backend a process looks for GPUs on: what `WGPU_BACKEND` names, else the
/// first of Vulkan, DirectX 12 and Metal that has an adapter, and OpenGL only without them. One
/// backend for the whole process, as some drivers (seen on a laptop with two GPUs) crash when
/// Vulkan starts beside OpenGL, or Vulkan and DirectX 12 devices draw in one process.
pub fn native_backends() -> wgpu::Backends {
    if let Some(backends) = wgpu::Backends::from_env() {
        return backends;
    }
    static CHOSEN: std::sync::OnceLock<wgpu::Backends> = std::sync::OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let primary = wgpu::Backends::PRIMARY;
        let probe = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: primary, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let found: Vec<wgpu::Backend> = pollster::block_on(probe.enumerate_adapters(primary)).iter().map(|a| a.get_info().backend).collect();
        [(wgpu::Backend::Vulkan, wgpu::Backends::VULKAN), (wgpu::Backend::Dx12, wgpu::Backends::DX12), (wgpu::Backend::Metal, wgpu::Backends::METAL)]
            .into_iter()
            .find(|(backend, _)| found.contains(backend))
            .map_or(wgpu::Backends::GL, |(_, backends)| backends)
    })
}

impl HeadlessGpu {
    /// Picks a GPU (on [`native_backends`]), falling back to a software adapter when there is
    /// none. `WGPU_BACKEND` and `WGPU_POWER_PREF` choose another, as they do for the editor's window.
    pub fn new() -> Result<Self, RenderError> {
        Self::on(native_backends())
    }

    /// Picks a GPU through OpenGL only, to check what OpenGL draws, and with it WebGL in browsers,
    /// which shares its limits (such as 16 pictures a pipeline). Refuses where there is no OpenGL.
    pub fn opengl() -> Result<Self, RenderError> {
        let gpu = Self::on(wgpu::Backends::GL)?;
        let backend = gpu.device.adapter_info().backend;
        if backend == wgpu::Backend::Gl { Ok(gpu) } else { Err(RenderError::NoGpu(format!("no OpenGL adapter, only {backend:?}"))) }
    }

    fn on(backends: wgpu::Backends) -> Result<Self, RenderError> {
        let descriptor = wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() };
        let instance = wgpu::Instance::new(descriptor);
        let chosen = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::from_env().unwrap_or_default(), ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&chosen))
            .or_else(|_| pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: true, ..Default::default() })))
            .map_err(|e| RenderError::NoGpu(e.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bayleaf headless"),
            // GPU time for the profiler, block-compressed images and the adapter's own sample counts
            // (2 and 8 as well as 4), where the adapter has them.
            required_features: adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TEXTURE_COMPRESSION_BC | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| RenderError::NoGpu(e.to_string()))?;
        let samples = crate::supported_samples(&adapter, &device);
        Ok(Self { device, queue, paths: Vec::new(), samples })
    }

    /// Draws its pictures with the paths `paths` make.
    pub fn with_paths(mut self, paths: &[crate::path::PathMaker]) -> Self {
        self.paths = paths.to_vec();
        self
    }

    /// The sample counts it can draw with, fewest first.
    pub fn supported_samples(&self) -> &[u32] {
        &self.samples
    }

    /// The paths its pictures are drawn with.
    pub fn paths(&self) -> &[crate::path::PathMaker] {
        &self.paths
    }

    /// Renders `frame` at `width` × `height` and reads the pixels back.
    pub fn render(&self, frame: &Frame, width: u32, height: u32) -> Result<Image, RenderError> {
        self.render_with_samples(frame, width, height, crate::gpu::DEFAULT_SAMPLES)
    }

    /// [`Self::render`] with `samples` per pixel: 1 without multisampling. A count the GPU lacks
    /// draws with the most it has below it ([`crate::usable_samples`]).
    pub fn render_with_samples(&self, frame: &Frame, width: u32, height: u32, samples: u32) -> Result<Image, RenderError> {
        self.render_counted(frame, width, height, samples).map(|(image, _)| image)
    }

    /// [`Self::render_with_samples`], with what drawing it took (draw calls and triangles).
    pub fn render_counted(&self, frame: &Frame, width: u32, height: u32, samples: u32) -> Result<(Image, crate::RenderStats), RenderError> {
        let samples = crate::usable_samples(samples, &self.samples);
        let mut renderer = Renderer::with_samples(&self.device, samples, &self.paths);
        let target = RenderTarget::with_samples(&self.device, width, height, samples);
        renderer.render(&self.device, &self.queue, &target, frame);
        if let Some(error) = renderer.material_error() {
            return Err(RenderError::Gpu(format!("a material shader was refused: {error}")));
        }
        Ok((self.read_back(&target)?, renderer.stats()))
    }

    /// [`Self::render_with_samples`], with the depth it drew at the picture's full size: what
    /// covers what, for lines drawn over it ([`crate::overlay::draw_lines`]).
    pub fn render_with_depth(&self, frame: &Frame, width: u32, height: u32, samples: u32) -> Result<(Image, crate::DepthPicture), RenderError> {
        let drawn = self.render_all(frame, width, height, samples, true)?;
        let depth = drawn.depth.ok_or_else(|| RenderError::Gpu("the depth could not be read".to_owned()))?;
        Ok((drawn.image, depth))
    }

    /// Renders `frame` at `width` × `height` with `samples` per pixel and reads back the picture,
    /// each Camera Picture the frame drew (its file as named, and its pixels), and with `depth`
    /// the depth too.
    pub fn render_all(&self, frame: &Frame, width: u32, height: u32, samples: u32, depth: bool) -> Result<Rendered, RenderError> {
        let samples = crate::usable_samples(samples, &self.samples);
        let mut renderer = Renderer::with_samples(&self.device, samples, &self.paths);
        let target = RenderTarget::with_samples(&self.device, width, height, samples);
        renderer.render(&self.device, &self.queue, &target, frame);
        if let Some(error) = renderer.material_error() {
            return Err(RenderError::Gpu(format!("a material shader was refused: {error}")));
        }
        let image = self.read_back(&target)?;
        let mut pictures = Vec::new();
        for picture in &frame.pictures {
            if let Some(drawn) = renderer.picture(picture.image) {
                pictures.push((picture.path.clone(), self.read_back(drawn)?));
            }
        }
        let depth = if depth { Some(self.read_depth(&target, frame, samples)?) } else { None };
        Ok(Rendered { image, pictures, depth, stats: renderer.stats() })
    }

    /// The depth `target` holds of `frame`, at its full size.
    fn read_depth(&self, target: &RenderTarget, frame: &Frame, samples: u32) -> Result<crate::DepthPicture, RenderError> {
        let (width, height) = target.size();
        let mut reader = crate::DepthReader::new(&self.device, samples);
        let key = crate::depth_picture::frame_key(frame);
        if !reader.request(&self.device, &self.queue, target, &frame.camera, key, width.max(height)) {
            return Err(RenderError::Gpu("the depth could not be read".to_owned()));
        }
        reader.wait(&self.device)?;
        let depth = reader.latest().ok_or_else(|| RenderError::Gpu("the depth could not be read".to_owned()))?;
        Ok(std::sync::Arc::unwrap_or_clone(depth))
    }

    /// Reads what was last drawn into `target` back as pixels.
    pub fn read_back(&self, target: &RenderTarget) -> Result<Image, RenderError> {
        let (width, height) = target.size();
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf readback") });
        encoder.copy_texture_to_buffer(
            target.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| RenderError::Gpu(e.to_string()))?;
        receiver.recv().map_err(|e| RenderError::Gpu(e.to_string()))?.map_err(|e| RenderError::Gpu(e.to_string()))?;
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        {
            let data = slice.get_mapped_range().map_err(|e| RenderError::Gpu(e.to_string()))?;
            for row in data.chunks(padded as usize).take(height as usize) {
                pixels.extend_from_slice(row.get(..unpadded as usize).unwrap_or(row));
            }
        }
        buffer.unmap();
        Ok(Image { width, height, pixels })
    }
}

//! L3: the base of the wgpu renderer for scenes: the frame, picking, the editor ground grid,
//! post-processing and headless images. Drawing paths draw on it ([`path`]): the 3D path
//! (`bayleaf-render3d`) and the 2D path (`bayleaf-render2d`).
//!
//! [`extract`] turns a scene into a GPU-independent [`Frame`]; [`Renderer`] draws a frame into a
//! [`RenderTarget`]. The editor shows the target's texture; [`HeadlessGpu`] reads it back as pixels.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod bake;
pub mod clusters;
pub mod decal;
pub mod depth_picture;
mod draw_mode;
mod extract;
mod gpu;
mod headless;
pub mod image_stream;
pub mod light_map;
pub mod material;
pub mod merge;
pub mod mirrors;
pub mod occlusion;
pub mod overlay;
pub mod particle_system;
pub mod path;
pub mod pictures;
mod post;
mod pyramid;
mod reflections;
pub use reflections::{
    DEFAULT_OBJECT_REFLECTION_SIZE, DEFAULT_SCENE_REFLECTION_SIZE, LARGEST_OBJECT_REFLECTION, LeftOut, MAX_OBJECT_REFLECTIONS, OBJECT_KEEP_FRAMES,
    OBJECT_REFLECTION_HOLD, OBJECT_REFLECTION_SIZES, ObjectPick, SCENE_REFLECTION_SETTLE, SCENE_REFLECTION_SIZES, SHINY_ROUGHNESS, choose_objects,
    choose_objects_held, is_shiny,
};
pub mod sky_light;
pub mod splat;
pub mod surface;
pub mod text;
mod timing;
mod wire;
pub use post::PostSettings;
mod mesh;

pub use bayleaf_assets as assets;
pub use depth_picture::{DepthPicture, DepthReader, frame_key};
pub use draw_mode::DrawMode;
pub use extract::{
    AssetSource, BakedLightItem, CameraView, DrawItem, Effects, EffectsAllowed, FileAssets, Frame, FrameOptions, GivenMesh, Light2dItem, LightItem, LightKind,
    Look, MAX_BAKED_AREAS, MAX_LIGHTS, MAX_LIGHTS_2D, MAX_REFLECTION_VOLUMES, MAX_SHADOW_EDGES_2D, NoAssets, Ray, ReflectionVolumeItem, ShadowSettings, Skin,
    Sky, SkyImage, SpriteOrder, Viewport, WHOLE_IMAGE, at_detail, at_detail_fading, bounds, camera_object, detail_fade, extract, extract_with, followed_worlds,
    game_camera, is_hidden, joint_matrix, material_images, material_images_from, material_preview, nearest_hit, object_bounds, object_camera, pick,
    post_settings, push_parts, scene_camera, skeleton_lines, skin_for,
};
pub use gpu::{COLOR_FORMAT, DEFAULT_SAMPLES, RenderStats, RenderTarget, Renderer, SAMPLE_COUNTS, supported_samples, usable_samples};
pub use headless::{HeadlessGpu, Image, Rendered, native_backends};
pub use material::{CompiledMaterial, MaterialLibrary};
pub use wgpu;

/// Errors from rendering. Messages are shown to the user.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("no usable graphics adapter: {0}")]
    NoGpu(String),
    #[error("graphics error: {0}")]
    Gpu(String),
    #[error("{0}")]
    Io(String),
}

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;

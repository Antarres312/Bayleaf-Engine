//! Flat Mirrors (`bayleaf_scene::components::FlatMirror`): before the frame is drawn, the scene is
//! drawn again for each mirror the camera sees (up to [`MAX_FLAT_MIRRORS`]), from the camera
//! mirrored in the mirror's plane, into a layer of one texture the shapes read (`bl_mirrored` in
//! `shaders/common.wgsl`).
//!
//! The mirrored camera is turned the other way round left to right as well, which makes it an
//! ordinary camera again, so every shape keeps its front faces; the picture it draws is the mirror
//! image flipped left to right, and the mirror reads it through the same camera, which flips it
//! back. Its near plane is the mirror's plane (an oblique near plane, as in Lengyel 2005, "Oblique
//! View Frustum Depth Projection and Clipping"), so nothing behind the mirror shows in it; only the
//! depth row of its projection changes, so the picture's place and the lights' clusters stay as an
//! ordinary camera has them. The mirror's own picture shows no mirror: mirrors are not drawn again
//! inside each other.

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat4, Vec3, Vec4};

use crate::extract::{CameraView, DrawItem, Frame};
use crate::gpu::{HDR_FORMAT, RenderTarget};

pub use bayleaf_scene::components::MAX_FLAT_MIRRORS;

/// A Flat Mirror the frame draws: where its flat side is and how it reflects.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatMirrorItem {
    /// The object the mirror is on; its own shapes are left out of its picture.
    pub object: StableId,
    /// The middle of its shape's box, in the frame's space.
    pub center: Vec3,
    /// Across its thinnest side (one way or the other), in the frame's space.
    pub normal: Vec3,
    /// Half the box's thickness along `normal`, in world units: the mirror lies this far from
    /// `center`, on the side the camera is.
    pub half: f32,
    /// The picture's size as a share of the view's along each side.
    pub resolution_scale: f32,
    pub intensity: f32,
    /// How far the shapes' own normals bend the reflection.
    pub distortion: f32,
}

impl FlatMirrorItem {
    /// The mirror's plane as seen from `eye` (xyz its normal toward the eye, w so that a point `p`
    /// on it has `normal · p + w = 0`); `None` when the eye is inside the shape's box or on the
    /// plane, where there is no side to mirror.
    pub fn plane(&self, eye: Vec3) -> Option<Vec4> {
        let side = self.normal.dot(eye - self.center);
        if !side.is_finite() || side.abs() <= self.half + 1e-4 {
            return None;
        }
        let n = self.normal * side.signum();
        let point = self.center + n * self.half;
        Some(n.extend(-n.dot(point)))
    }
}

/// The mirror of the object on `id` with `mirror`'s settings, from its first 3D shape among
/// `items` (its box across its thinnest side).
pub(crate) fn mirror_of(id: StableId, mirror: &bayleaf_scene::components::FlatMirror, items: &[DrawItem]) -> Option<FlatMirrorItem> {
    let item = items.iter().find(|i| i.object == id && i.sprite.is_none() && i.text.is_none())?;
    let (lo, hi) = item.local_bounds();
    let axes = [item.model.x_axis.truncate(), item.model.y_axis.truncate(), item.model.z_axis.truncate()];
    let sides: Vec<f32> = axes.iter().zip((hi - lo).to_array()).map(|(axis, side)| axis.length() * side).collect();
    let thinnest = (0..3).min_by(|a, b| sides[*a].total_cmp(&sides[*b]))?;
    let normal = axes[thinnest].normalize_or_zero();
    if normal == Vec3::ZERO || !sides.iter().all(|s| s.is_finite()) {
        return None;
    }
    Some(FlatMirrorItem {
        object: id,
        center: item.model.transform_point3((lo + hi) * 0.5),
        normal,
        half: sides[thinnest] * 0.5,
        resolution_scale: mirror.resolution_scale.clamp(0.1, 1.0),
        intensity: mirror.intensity,
        distortion: mirror.distortion,
    })
}

/// The Flat Mirrors of `scene` whose objects have shapes among `items` (a hidden object has none),
/// placed as [`place`] does.
pub(crate) fn of_scene(scene: &bayleaf_scene::Scene, items: &mut [DrawItem], camera: &CameraView) -> Vec<FlatMirrorItem> {
    let mut seen = std::collections::HashSet::new();
    let objects: Vec<StableId> = items.iter().map(|i| i.object).filter(|id| seen.insert(*id)).collect();
    let mirrors =
        objects.into_iter().filter_map(|id| scene.get::<bayleaf_scene::components::FlatMirror>(id).and_then(|mirror| mirror_of(id, mirror, items))).collect();
    place(mirrors, items, camera)
}

/// Of `mirrors`, those the camera sees from one side, nearest it first, up to [`MAX_FLAT_MIRRORS`];
/// their shapes among `items` are marked as reading their picture.
pub(crate) fn place(mut mirrors: Vec<FlatMirrorItem>, items: &mut [DrawItem], camera: &CameraView) -> Vec<FlatMirrorItem> {
    let view_proj = camera.view_proj();
    let eye = camera.position;
    mirrors.retain(|m| m.plane(eye).is_some() && items.iter().any(|i| i.object == m.object && in_view(i, view_proj)));
    mirrors.sort_by(|a, b| a.center.distance_squared(eye).total_cmp(&b.center.distance_squared(eye)));
    mirrors.truncate(MAX_FLAT_MIRRORS);
    for item in items.iter_mut().filter(|i| i.sprite.is_none() && i.text.is_none()) {
        item.look.mirror = mirrors.iter().position(|m| m.object == item.object).map(|slot| slot as u8);
    }
    mirrors
}

/// Whether any of `item`'s box is inside the view `view_proj` sees (none of its sides has all eight
/// corners past it).
fn in_view(item: &DrawItem, view_proj: Mat4) -> bool {
    let (lo, hi) = item.local_bounds();
    let mut outside = [true; 6];
    for i in 0..8 {
        let local = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        let c = view_proj * (item.model * local.extend(1.0));
        for (out, side) in outside.iter_mut().zip([c.x < -c.w, c.x > c.w, c.y < -c.w, c.y > c.w, c.z < 0.0, c.z > c.w]) {
            *out &= side;
        }
    }
    !outside.contains(&true)
}

/// Whether all of `item`'s box lies behind `plane` (on the side away from its normal).
fn behind(item: &DrawItem, plane: Vec4) -> bool {
    let (lo, hi) = item.local_bounds();
    (0..8).all(|i| {
        let local = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        plane.dot(item.model.transform_point3(local).extend(1.0)) < 0.0
    })
}

/// The matrix that mirrors points in `plane` (see [`FlatMirrorItem::plane`]).
pub fn mirror_matrix(plane: Vec4) -> Mat4 {
    let n = plane.truncate();
    let d = plane.w;
    Mat4::from_cols(
        (Vec3::X - 2.0 * n.x * n).extend(0.0),
        (Vec3::Y - 2.0 * n.y * n).extend(0.0),
        (Vec3::Z - 2.0 * n.z * n).extend(0.0),
        (-2.0 * d * n).extend(1.0),
    )
}

/// The camera a mirror in `plane` draws its picture with: `camera` mirrored in the plane, and turned
/// round left to right, so it is an ordinary camera again.
pub fn mirrored_camera(camera: &CameraView, plane: Vec4) -> CameraView {
    let mirror = mirror_matrix(plane);
    CameraView {
        view: Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)) * camera.view * mirror,
        proj: camera.proj,
        position: mirror.transform_point3(camera.position),
        origin: camera.origin,
    }
}

/// `proj` with its near plane moved onto `plane` (in the frame's space, seen by `view`), so that
/// only what lies on the plane's front side is drawn: the depth row becomes the plane, scaled so
/// the far plane passes through the far corner of the view on the plane's side (Lengyel 2005,
/// for depths from 0 to 1). `proj` as it is when the plane does not cut the view that way.
pub fn oblique(proj: Mat4, view: Mat4, plane: Vec4) -> Mat4 {
    let c = view.inverse().transpose() * plane;
    // The eye must be behind the plane for its near plane to be the plane.
    if c.w >= 0.0 || c.w.is_nan() {
        return proj;
    }
    let corner = proj.inverse() * Vec4::new(c.x.signum(), c.y.signum(), 1.0, 1.0);
    let along = c.dot(corner);
    if along <= 1e-12 || along.is_nan() {
        return proj;
    }
    let row = c / along;
    let mut made = proj;
    made.x_axis.z = row.x;
    made.y_axis.z = row.y;
    made.z_axis.z = row.z;
    made.w_axis.z = row.w;
    if made.is_finite() { made } else { proj }
}

/// The frame a mirror draws its picture of: `frame`'s scene seen by the mirrored camera, cut off at
/// the mirror's plane (`Frame::clip_plane`), without the mirror's own object, shapes wholly behind
/// it, other mirrors, the editor's selection and grid, or post-processing. `None` when the camera is
/// inside the mirror's box.
pub(crate) fn mirror_frame(frame: &Frame, mirror: &FlatMirrorItem) -> Option<Frame> {
    let plane = mirror.plane(frame.camera.position)?;
    let items = frame
        .items
        .iter()
        .filter(|i| i.object != mirror.object && !behind(i, plane))
        .map(|i| {
            let mut item = i.clone();
            item.look.mirror = None;
            item
        })
        .collect();
    Some(Frame {
        camera: mirrored_camera(&frame.camera, plane),
        items,
        lights: frame.lights.clone(),
        ambient2d: frame.ambient2d,
        lights2d: frame.lights2d.clone(),
        shadow_edges2d: frame.shadow_edges2d.clone(),
        shadow_opacity2d: frame.shadow_opacity2d.clone(),
        ambient: frame.ambient,
        ambient_ground: frame.ambient_ground,
        clear_color: frame.clear_color,
        sky: frame.sky,
        sky_image: frame.sky_image.clone(),
        baked_lights: frame.baked_lights.clone(),
        reflection_volumes: frame.reflection_volumes.clone(),
        scene_reflections: frame.scene_reflections,
        scene_reflection_size: frame.scene_reflection_size,
        scene_version: frame.scene_version,
        mirrors: Vec::new(),
        clip_plane: Some(plane),
        particle_systems: frame.particle_systems.clone(),
        still: frame.still.clone(),
        hide_covered: false,
        background: true,
        fog: frame.fog,
        show_grid: false,
        selected: None,
        shadows: frame.shadows,
        post: crate::PostSettings::default(),
        highlighted: Vec::new(),
        time: frame.time,
        mode: frame.mode,
    })
}

/// The size of a mirror's picture for a view of `width` × `height` at `scale` of it.
pub(crate) fn picture_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let scaled = |side: u32| ((side as f32 * scale.clamp(0.1, 1.0)).round() as u32).clamp(16.min(side.max(1)), side.max(1));
    (scaled(width), scaled(height))
}

/// Most levels of a mirror's picture's blurred copies.
const LEVELS: u32 = 6;

/// The mirrors' pictures on the GPU, one layer a mirror, and what draws them.
pub(crate) struct Mirrors {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
    /// Each slot's target, kept for the next frame.
    targets: Vec<Option<RenderTarget>>,
    pyramid: Option<crate::pyramid::Pyramid>,
    /// What each slot holds this frame: the camera it was drawn with (the frame's space to its clip
    /// space), the mirror's plane, and the share of the layer it fills.
    drawn: [Option<(Mat4, Vec4, [f32; 2])>; MAX_FLAT_MIRRORS],
}

impl Mirrors {
    /// Pictures of `size`; a black stand-in of one texel until a frame has mirrors.
    pub(crate) fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let (width, height) = (size.0.max(1), size.1.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf mirror pictures"),
            // Never one layer nor a multiple of six, which OpenGL would take for a single picture or
            // a cube.
            size: wgpu::Extent3d { width, height, depth_or_array_layers: MAX_FLAT_MIRRORS.max(2) as u32 },
            mip_level_count: crate::pyramid::levels(width, height, LEVELS),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        Self { texture, view, size: (width, height), targets: (0..MAX_FLAT_MIRRORS).map(|_| None).collect(), pyramid: None, drawn: [None; MAX_FLAT_MIRRORS] }
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The level of the pictures' smallest copy.
    pub(crate) fn top_level(&self) -> f32 {
        self.texture.mip_level_count().saturating_sub(1) as f32
    }

    /// Forgets what the slots held: each frame draws its mirrors anew.
    pub(crate) fn clear(&mut self) {
        self.drawn = [None; MAX_FLAT_MIRRORS];
    }

    /// What slot `slot` holds this frame (see [`Mirrors::drawn`]).
    pub(crate) fn drawn(&self, slot: usize) -> Option<(Mat4, Vec4, [f32; 2])> {
        self.drawn.get(slot).copied().flatten()
    }

    /// Makes the pictures `size` when they are not; returns whether they were made anew.
    pub(crate) fn fit(&mut self, device: &wgpu::Device, size: (u32, u32)) -> bool {
        if self.size == size {
            return false;
        }
        let mut made = Self::new(device, size);
        made.pyramid = self.pyramid.take();
        *self = made;
        true
    }

    /// The target slot `slot` draws its scene into, `size` at `samples` per pixel; give it back with
    /// [`Self::put_target`].
    pub(crate) fn take_target(&mut self, device: &wgpu::Device, slot: usize, size: (u32, u32), samples: u32) -> RenderTarget {
        match self.targets.get_mut(slot).and_then(Option::take) {
            Some(target) if target.size() == size && target.samples() == samples => target,
            _ => RenderTarget::with_samples(device, size.0, size.1, samples),
        }
    }

    pub(crate) fn put_target(&mut self, slot: usize, target: RenderTarget) {
        if let Some(kept) = self.targets.get_mut(slot) {
            *kept = Some(target);
        }
    }

    /// Copies what `target` holds (the scene drawn by `camera`'s view and projection, before
    /// post-processing) into slot `slot`'s layer, makes its blurred copies, and marks the slot as
    /// holding the mirror in `plane`.
    pub(crate) fn store(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &RenderTarget, slot: usize, camera: Mat4, plane: Vec4) {
        let (width, height) = target.size();
        if slot >= MAX_FLAT_MIRRORS || width > self.size.0 || height > self.size.1 {
            return;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf mirror picture") });
        encoder.copy_texture_to_texture(
            target.hdr_texture().as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: slot as u32 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let pyramid = self.pyramid.get_or_insert_with(|| crate::pyramid::Pyramid::new(device));
        pyramid.blur(device, &mut encoder, &crate::pyramid::level_views(&self.texture, slot as u32));
        queue.submit([encoder.finish()]);
        let share = [width as f32 / self.size.0 as f32, height as f32 / self.size.1 as f32];
        self.drawn[slot] = Some((camera, plane, share));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mirrored_camera_sees_a_point_where_the_camera_sees_its_mirror_image_and_keeps_the_eye_on_its_side() {
        let camera = CameraView::look_at(Vec3::new(1.0, 3.0, 6.0), Vec3::new(0.0, 0.0, 0.0), 50.0, 1.5);
        // A floor at height 0.5, seen from above.
        let plane = Vec4::new(0.0, 1.0, 0.0, -0.5);
        let mirrored = mirrored_camera(&camera, plane);
        assert!(mirrored.position.y < 0.5, "the mirrored eye is below the floor: {:?}", mirrored.position);
        let point = Vec3::new(-0.7, 2.0, 0.4);
        let image = mirror_matrix(plane).transform_point3(point);
        let (seen, through) = (camera.view_proj().project_point3(image), mirrored.view_proj().project_point3(point));
        // The picture is turned round left to right, and the mirror reads it turned back.
        assert!((seen.x + through.x).abs() < 1e-4 && (seen.y - through.y).abs() < 1e-4, "{seen:?} {through:?}");
        assert!(mirrored.view.determinant() > 0.0, "an ordinary camera, keeping front faces");
    }

    #[test]
    fn the_oblique_near_plane_lets_through_only_what_is_in_front_of_the_mirror() {
        let camera = CameraView::look_at(Vec3::new(0.0, 3.0, 6.0), Vec3::ZERO, 50.0, 1.0);
        let plane = Vec4::new(0.0, 1.0, 0.0, 0.0);
        let mirrored = mirrored_camera(&camera, plane);
        let clip = oblique(mirrored.proj, mirrored.view, plane) * mirrored.view;
        let depth = |p: Vec3| {
            let c = clip * p.extend(1.0);
            c.z / c.w
        };
        // Straight ahead of the mirrored eye, above the floor (seen) and below it (between the
        // mirrored eye and the floor: cut off).
        assert!((0.0..=1.0).contains(&depth(Vec3::new(0.0, 1.0, 0.0))), "above the floor is drawn: {}", depth(Vec3::new(0.0, 1.0, 0.0)));
        assert!(depth(Vec3::new(0.0, -1.0, 2.0)) < 0.0, "below it is cut off: {}", depth(Vec3::new(0.0, -1.0, 2.0)));
        let plain = mirrored.view_proj() * Vec3::new(0.3, 1.0, -0.2).extend(1.0);
        let cut = clip * Vec3::new(0.3, 1.0, -0.2).extend(1.0);
        assert!((plain.x / plain.w - cut.x / cut.w).abs() < 1e-5, "the picture's place stays as the camera has it");
    }
}

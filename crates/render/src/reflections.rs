//! Reflection Volumes on the GPU. A volume draws the scene from its box's centre six times, once
//! along each axis, into the faces of a cube of pictures; the faces get their smaller copies; then
//! the frame's reflection maps (`shaders/reflections.wgsl`) get the volume's layer: an octahedral
//! map, every level of it blurred over a wider cone than the one before, for rougher surfaces. The
//! shapes read it in `bl_reflected` (`shaders/common.wgsl`).
//!
//! The faces are drawn by ordinary cameras, each turned so that the six together hold the scene
//! upside down as a cube map reads it: no camera mirrors the picture, so every shape keeps its
//! front faces. Reading the faces turns the direction back (`in_cube`).
//!
//! Nothing here runs for a frame without volumes. A volume whose update is Once is drawn again
//! only when its [`ReflectionVolumeItem::version`] changes.
//!
//! Scene Reflections are one more such volume, made by the renderer rather than placed: a box
//! around all of the frame's shapes, drawn from a point among them ([`ScenePlace`]), behind every
//! placed volume (it is last, so a placed one covers it where they overlap). It is drawn again
//! only when the scene changes ([`crate::Frame::scene_version`]) and has kept still for
//! [`SCENE_REFLECTION_SETTLE`], at [`crate::Frame::scene_reflection_size`].
//!
//! Object Reflections: Scene Reflections' one picture is box-projected onto the bounds of the whole
//! scene, so a shape standing near a mirror shows in it enlarged, stretched and out of place. So
//! each shiny shape the camera sees best ([`choose_objects`]) gets pictures of its own, drawn from
//! its own middle with it left out, the sky in them. Their alpha keeps how far from that middle
//! the nearest surface each texel shows lies (the maps are half floats; the sky is
//! [`SKY_DISTANCE`]), with in its lowest three bits how much of the texel that surface covers, so
//! the shapes need no other texture: `bl_object_reflected` (`shaders/common.wgsl`) walks the
//! reflected ray from the surface's point through those distances to where it meets what the
//! pictures hold, and reads the colour there (as Szirmay-Kalos et al. 2005, "Approximate
//! Ray-Tracing on the GPU with Distance Impostors", describe).
//!
//! Where one surface stands in front of another's outline, distances and colours are never blended
//! across it: the distance pass keeps the distance of the surface most of a pixel's samples show,
//! nearest first, with its share (`reflection_distance.wgsl`); the map's sharpest level reads the
//! faces a texel at a time (`fs_texels`), and the shapes read the map a texel at a time
//! (`bl_object_seen`), each blending only the texels of the surface that owns the point. The
//! shares put an outline between texels, so a reflected edge runs straight rather than in texel
//! steps. A blended distance would be a skin between near and far that a ray meets, drawing
//! outlines as combs and dotted lines. They are drawn again as Scene Reflections are: when the scene
//! changed and has kept still. Shapes not chosen (past [`MAX_OBJECT_REFLECTIONS`], larger than
//! [`LARGEST_OBJECT_REFLECTION`], or inside a Reflection Volume) reflect what they did before.

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Mat4, Vec3};

use crate::extract::{CameraView, Frame, ReflectionVolumeItem};
use crate::gpu::{HDR_FORMAT, RenderTarget};

/// Each face's direction and the camera's up for it, in the cube's order (+X, -X, +Y, -Y, +Z, -Z):
/// every face upside down, so the +Y face holds what lies below and the -Y face what lies above.
const FACES: [(Vec3, Vec3); 6] =
    [(Vec3::X, Vec3::NEG_Y), (Vec3::NEG_X, Vec3::NEG_Y), (Vec3::NEG_Y, Vec3::NEG_Z), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::NEG_Y), (Vec3::NEG_Z, Vec3::NEG_Y)];
/// Under this id Scene Reflections keep their layer of the maps; no object has it.
pub const SCENE_ID: StableId = StableId::from_u128(u128::MAX);
/// The sizes Scene Reflections may draw their six pictures at, in pixels a side (Project Settings >
/// Graphics), and the size unless the project says otherwise: sharp enough for a mirror (its maps
/// are twice as large, 1024 texels a side: about 11 MB a layer with their smaller copies).
pub const SCENE_REFLECTION_SIZES: [u32; 4] = [128, 256, 512, 1024];
pub const DEFAULT_SCENE_REFLECTION_SIZE: u32 = 512;
/// How long the scene keeps still, after a change, before Scene Reflections are drawn again (the
/// first time they are drawn at once): while an object is dragged the views stay smooth, and the
/// reflection follows when it stops.
pub const SCENE_REFLECTION_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
/// How high above the bottom of the shapes' bounds Scene Reflections draw the scene from, at
/// most (about a person's eye), and how much room the box leaves around the shapes.
const SCENE_EYE: f64 = 1.5;
const SCENE_ROOM: f64 = 0.05;
/// The least height of Scene Reflections' box, so a flat scene (a floor alone) is still seen
/// from above it.
const SCENE_LEAST_HEIGHT: f64 = 2.0;
/// How far from the shapes standing in the scene Scene Reflections try to draw it from, and how
/// many steps across the box (each way) they look for such a point in.
const SCENE_CLEARANCE: f64 = 1.5;
const SCENE_TRIES: u32 = 12;

/// Where Scene Reflections stand, in the world (so the camera moving changes nothing): a box
/// around the frame's shapes when they were drawn, and the point they were drawn from (up to
/// [`SCENE_EYE`] above the box's bottom, clear of the shapes standing in it and near their
/// middle; see [`ScenePlace::around`]). The scene's version they show is kept
/// with them, so the renderer draws them again only when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScenePlace {
    pub(crate) version: u64,
    lo: DVec3,
    hi: DVec3,
    at: DVec3,
}

impl ScenePlace {
    /// Around `frame`'s shapes (not its sprites or text); `None` when it has none.
    pub(crate) fn around(frame: &Frame) -> Option<Self> {
        let boxes: Vec<(Vec3, Vec3)> = frame
            .items
            .iter()
            .filter(|i| i.sprite.is_none() && i.text.is_none())
            .filter_map(|item| {
                let (a, b) = item.local_bounds();
                let middle = item.model.transform_point3((a + b) * 0.5);
                let half = (b - a) * 0.5;
                let reach =
                    item.model.x_axis.truncate().abs() * half.x + item.model.y_axis.truncate().abs() * half.y + item.model.z_axis.truncate().abs() * half.z;
                (middle.is_finite() && reach.is_finite()).then_some((middle - reach, middle + reach))
            })
            .collect();
        let (lo, hi) = boxes.iter().fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(lo, hi), (a, b)| (lo.min(*a), hi.max(*b)));
        if !(lo.is_finite() && hi.is_finite()) {
            return None;
        }
        let origin = frame.camera.origin;
        let room = DVec3::splat(SCENE_ROOM);
        let lo = lo.as_dvec3() + origin - room;
        let mut hi = hi.as_dvec3() + origin + room;
        hi.y = hi.y.max(lo.y + SCENE_LEAST_HEIGHT);
        let middle = (lo + hi) * 0.5;
        let height = lo.y + ((hi.y - lo.y) * 0.5).min(SCENE_EYE);
        // The shapes narrower than half the scene, which the point keeps clear of: a wider one (the
        // ground, a room) is what the pictures should show around them.
        let across = (hi - lo) * 0.5;
        let standing: Vec<(DVec3, DVec3)> =
            boxes.iter().map(|(a, b)| (a.as_dvec3() + origin, b.as_dvec3() + origin)).filter(|(a, b)| b.x - a.x < across.x && b.z - a.z < across.z).collect();
        let (near_lo, near_hi) = standing.iter().fold((hi, lo), |(l, h), (a, b)| (l.min(*a), h.max(*b)));
        let aim = if standing.is_empty() { middle } else { (near_lo + near_hi) * 0.5 };
        // Of points across the box at that height, the one furthest from those shapes, up to
        // [`SCENE_CLEARANCE`] (so none stands inside a shape or close against one, which would
        // fill its pictures), and of those the nearest the shapes' middle.
        let clearance = |p: DVec3| standing.iter().map(|(a, b)| (*a - p).max(p - *b).max(DVec3::ZERO).length()).fold(f64::INFINITY, f64::min);
        let mut at = DVec3::new(aim.x, height, aim.z);
        let mut best = (clearance(at).min(SCENE_CLEARANCE), 0.0);
        for i in 0..=SCENE_TRIES {
            for j in 0..=SCENE_TRIES {
                let share = |k: u32| 0.05 + 0.9 * f64::from(k) / f64::from(SCENE_TRIES);
                let p = DVec3::new(lo.x + (hi.x - lo.x) * share(i), height, lo.z + (hi.z - lo.z) * share(j));
                let score = (clearance(p).min(SCENE_CLEARANCE), -(p - aim).length());
                if score.0 > best.0 || (score.0 == best.0 && score.1 > best.1) {
                    (at, best) = (p, score);
                }
            }
        }
        Some(Self { version: frame.scene_version, lo, hi, at })
    }

    /// As a volume of a frame measured from `origin`, drawn `size` pixels a side (one of
    /// [`SCENE_REFLECTION_SIZES`], else the nearest below); a new size draws it again.
    pub(crate) fn volume(&self, origin: DVec3, size: u32) -> ReflectionVolumeItem {
        let resolution = SCENE_REFLECTION_SIZES.iter().copied().filter(|s| *s <= size).max().unwrap_or(SCENE_REFLECTION_SIZES[0]);
        let lo = (self.lo - origin).as_vec3();
        let extent = (self.hi - self.lo).as_vec3().max(Vec3::splat(1e-3));
        ReflectionVolumeItem {
            object: SCENE_ID,
            to_box: Mat4::from_scale(extent.recip()) * Mat4::from_translation(-lo),
            capture: (self.at - origin).as_vec3(),
            extent,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution,
            every_frame: false,
            version: self.version ^ u64::from(resolution).rotate_left(40),
        }
    }
}

/// The sizes Object Reflections may draw each object's six pictures at, in pixels a side (Project
/// Settings > Graphics), and the size unless the project says otherwise.
pub const OBJECT_REFLECTION_SIZES: [u32; 3] = [128, 256, 512];
pub const DEFAULT_OBJECT_REFLECTION_SIZE: u32 = 512;
/// Most objects that reflect pictures of their own in one frame: those the camera sees largest.
pub const MAX_OBJECT_REFLECTIONS: usize = 8;
/// Shapes as smooth as this or smoother are shiny enough to reflect pictures of their own: a
/// rougher one's reflection is blurred past where showing things at their true place matters.
pub const SHINY_ROUGHNESS: f32 = 0.3;
/// Shapes reaching further than this from their middle (half their box's diagonal, in world units)
/// keep Scene Reflections: from one point in the middle of a shiny floor, most of what its far
/// parts reflect is seen from too far off.
pub const LARGEST_OBJECT_REFLECTION: f32 = 3.0;
/// What an object's pictures keep as the distance of the sky (and of anything past the faces'
/// cameras' far end): no ray meets it.
pub const SKY_DISTANCE: f32 = 60000.0;

/// Why a shiny object reflects Scene Reflections rather than pictures of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// Larger than [`LARGEST_OBJECT_REFLECTION`].
    TooLarge,
    /// The camera sees [`MAX_OBJECT_REFLECTIONS`] others better.
    TooMany,
    /// A Reflection Volume holds it, whose pictures it reflects.
    InVolume,
}

impl LeftOut {
    /// Why, in a few words for the console.
    pub fn reason(self) -> &'static str {
        match self {
            Self::TooLarge => "it is too large to be pictured from its middle",
            Self::TooMany => "the camera sees enough other shiny objects better",
            Self::InVolume => "a Reflection Volume holds it",
        }
    }
}

/// A shiny object that reflects pictures of its own: where its middle is in the frame's space, and
/// how far its shapes reach from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectPick {
    pub object: StableId,
    pub middle: Vec3,
    pub reach: f32,
}

/// Whether `item` is shiny enough for Object Reflections: a lit, solid 3D shape as smooth as
/// [`SHINY_ROUGHNESS`] (a material graph's own Roughness when it sets one as a plain number; one
/// that works it out per pixel, or lights itself, is not), and not a Flat Mirror's.
pub fn is_shiny(item: &crate::DrawItem) -> bool {
    let roughness = match &item.material {
        Some(material) => material.roughness,
        None => Some(item.roughness),
    };
    item.sprite.is_none()
        && item.text.is_none()
        && !item.unlit
        && !item.additive
        && item.look.mirror.is_none()
        && !item.is_transparent()
        && roughness.is_some_and(|r| r <= SHINY_ROUGHNESS)
}

/// How many times larger than one already reflecting pictures of its own (as the camera sees
/// them) a shiny object must look to take its place when there are more than
/// [`MAX_OBJECT_REFLECTIONS`]: so two seen about as large do not take turns as the camera moves,
/// each turn drawing the newcomer's six pictures and switching both reflections.
pub const OBJECT_REFLECTION_HOLD: f32 = 1.25;

/// How many frames a renderer keeps an object's pictures after the last that showed them, so the
/// object does not draw them again if it comes back that soon, and two views drawn by turns (the
/// editor's camera preview after its Scene view) keep both their objects' pictures: at most
/// [`MAX_OBJECT_REFLECTIONS`] a frame that many frames back, in the layers the reflection maps have
/// (20 at most).
pub const OBJECT_KEEP_FRAMES: u64 = 3;

/// The shiny objects of `frame` that reflect pictures of their own (Object Reflections), those the
/// camera sees largest first, up to `most`; and the shiny objects left out, with why. None when the
/// frame has Object Reflections off or shows no effects. For a single picture; a renderer drawing
/// frame after frame keeps those it chose ([`choose_objects_held`]).
pub fn choose_objects(frame: &Frame, most: usize) -> (Vec<ObjectPick>, Vec<(StableId, LeftOut)>) {
    choose_objects_held(frame, most, &[])
}

/// [`choose_objects`] for a frame after one whose objects `kept` reflected pictures of their own:
/// each of those counts as seen [`OBJECT_REFLECTION_HOLD`] times larger than it is, so another
/// takes its place only once the camera sees it clearly larger.
pub fn choose_objects_held(frame: &Frame, most: usize, kept: &[StableId]) -> (Vec<ObjectPick>, Vec<(StableId, LeftOut)>) {
    if !frame.object_reflections || !frame.mode.shows_effects() {
        return (Vec::new(), Vec::new());
    }
    // Each shiny object's box, around all of its shapes.
    let mut boxes: Vec<(StableId, Vec3, Vec3)> = Vec::new();
    let shiny: std::collections::HashSet<StableId> = frame.items.iter().filter(|i| is_shiny(i)).map(|i| i.object).collect();
    for item in frame.items.iter().filter(|i| shiny.contains(&i.object) && i.sprite.is_none() && i.text.is_none()) {
        let (a, b) = item.local_bounds();
        let middle = item.model.transform_point3((a + b) * 0.5);
        let half = (b - a) * 0.5;
        let reach = item.model.x_axis.truncate().abs() * half.x + item.model.y_axis.truncate().abs() * half.y + item.model.z_axis.truncate().abs() * half.z;
        if !(middle.is_finite() && reach.is_finite()) {
            continue;
        }
        match boxes.iter_mut().find(|(o, _, _)| *o == item.object) {
            Some((_, lo, hi)) => {
                *lo = lo.min(middle - reach);
                *hi = hi.max(middle + reach);
            }
            None => boxes.push((item.object, middle - reach, middle + reach)),
        }
    }
    let mut left = Vec::new();
    let mut seen: Vec<(f32, ObjectPick)> = Vec::new();
    for (object, lo, hi) in boxes {
        let middle = (lo + hi) * 0.5;
        let reach = ((hi - lo) * 0.5).length().max(1e-3);
        if reach > LARGEST_OBJECT_REFLECTION {
            left.push((object, LeftOut::TooLarge));
            continue;
        }
        let held = frame.reflection_volumes.iter().any(|v| {
            let at = v.to_box.transform_point3(middle);
            at.cmpge(Vec3::ZERO).all() && at.cmple(Vec3::ONE).all()
        });
        if held {
            left.push((object, LeftOut::InVolume));
            continue;
        }
        // How large the camera sees it: its reach over its distance in front of the eye; one wholly
        // behind the eye counts least.
        let depth = -frame.camera.view.transform_point3(middle).z;
        let score = if depth + reach < 0.0 { -1.0 } else { reach / depth.max(reach) };
        let score = if kept.contains(&object) { score * OBJECT_REFLECTION_HOLD + 1e-6 } else { score };
        seen.push((score, ObjectPick { object, middle, reach }));
    }
    seen.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.object.cmp(&b.1.object)));
    for (_, pick) in seen.iter().skip(most) {
        left.push((pick.object, LeftOut::TooMany));
    }
    (seen.into_iter().take(most).map(|(_, pick)| pick).collect(), left)
}

/// Where an object's pictures were drawn from, in the world (so the camera moving changes nothing),
/// and the scene's version they show: like [`ScenePlace`], drawn again only when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ObjectPlace {
    pub(crate) object: StableId,
    pub(crate) version: u64,
    pub(crate) at: DVec3,
    pub(crate) reach: f32,
}

impl ObjectPlace {
    pub(crate) fn of(pick: &ObjectPick, frame: &Frame) -> Self {
        Self { object: pick.object, version: frame.scene_version, at: pick.middle.as_dvec3() + frame.camera.origin, reach: pick.reach }
    }

    /// As a volume of a frame measured from `origin`, drawn `size` pixels a side (one of
    /// [`OBJECT_REFLECTION_SIZES`], else the nearest below); a new size draws it again.
    pub(crate) fn volume(&self, origin: DVec3, size: u32) -> ReflectionVolumeItem {
        let resolution = OBJECT_REFLECTION_SIZES.iter().copied().filter(|s| *s <= size).max().unwrap_or(OBJECT_REFLECTION_SIZES[0]);
        let at = (self.at - origin).as_vec3();
        let extent = Vec3::splat(self.reach * 2.0);
        ReflectionVolumeItem {
            object: self.object,
            to_box: Mat4::from_scale(extent.recip()) * Mat4::from_translation(-(at - extent * 0.5)),
            capture: at,
            extent,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution,
            every_frame: false,
            version: self.version ^ u64::from(resolution).rotate_left(40) ^ 0x0b1e_c700,
        }
    }
}

/// How near and far the faces' cameras see.
const NEAR: f32 = 0.05;
const FAR: f32 = 5000.0;

/// Texels along each side of the reflection maps for a volume of `resolution` pixels a face: about
/// as many directions as the six faces hold, as a power of two.
pub(crate) fn map_size(resolution: u32) -> u32 {
    resolution.saturating_mul(2).next_power_of_two().clamp(32, 2048)
}

/// Levels of a reflection map `size` texels a side: down to 8 texels.
fn map_levels(size: u32) -> u32 {
    size.max(1).ilog2().saturating_sub(2).max(1)
}

/// Layers for `count` volumes (Reflection Volumes, Scene Reflections and Object Reflections): 2, 4,
/// 8, 10, 16 or 20, never 1 or a multiple of 6, which OpenGL would take for a single picture or a
/// cube.
fn layers_for(count: usize) -> u32 {
    [2, 4, 8, 10, 16, 20].into_iter().find(|n| *n as usize >= count).unwrap_or(20)
}

/// [`Probes::place`] over the layers' `slots`; layers no volume of the frame holds are let go,
/// but for those of objects in `keep`, most wanted first, which a new volume takes only when no
/// other layer is free (the least wanted first).
fn place_in(slots: &mut [Option<(StableId, u64)>], volumes: &[ReflectionVolumeItem], keep: &[StableId]) -> Vec<(u32, bool)> {
    let mut placed: Vec<Option<(u32, bool)>> = volumes
        .iter()
        .map(|v| {
            let layer = slots.iter().position(|s| s.is_some_and(|(object, _)| object == v.object))?;
            let stale = v.every_frame || slots[layer].is_none_or(|(_, version)| version != v.version);
            Some((layer as u32, stale))
        })
        .collect();
    let held: Vec<u32> = placed.iter().flatten().map(|(layer, _)| *layer).collect();
    // Free layers first, then those kept for other objects, the least wanted first.
    let kept_by = |layer: u32| slots[layer as usize].and_then(|(object, _)| keep.iter().position(|k| *k == object));
    let (mut free, mut kept): (Vec<u32>, Vec<u32>) = (0..slots.len() as u32).filter(|layer| !held.contains(layer)).partition(|layer| kept_by(*layer).is_none());
    kept.sort_by_key(|layer| std::cmp::Reverse(kept_by(*layer)));
    free.extend(kept);
    let mut free = free.into_iter();
    let mut fresh = Vec::new();
    for spot in placed.iter_mut().filter(|p| p.is_none()) {
        *spot = free.next().map(|layer| (layer, true));
        fresh.extend(spot.map(|(layer, _)| layer));
    }
    let keeps: Vec<bool> = (0..slots.len() as u32).map(|layer| kept_by(layer).is_some()).collect();
    for (layer, slot) in slots.iter_mut().enumerate() {
        // A layer a new volume took holds nothing until it is drawn.
        if fresh.contains(&(layer as u32)) || !(held.contains(&(layer as u32)) || keeps[layer]) {
            *slot = None;
        }
    }
    placed.into_iter().map(|p| p.unwrap_or((0, false))).collect()
}

/// The frame a volume draws one face of: `frame`'s scene seen from the volume's centre, without
/// the volume's own object, shapes too small to cover a texel, the editor's selection and grid,
/// post-processing or other volumes (shapes in its pictures reflect the sky).
pub(crate) fn capture_frame(frame: &Frame, volume: &ReflectionVolumeItem) -> Frame {
    let seen = |item: &&crate::DrawItem| {
        if item.object == volume.object {
            return false;
        }
        let (lo, hi) = item.local_bounds();
        let scale = item.model.x_axis.truncate().length().max(item.model.y_axis.truncate().length()).max(item.model.z_axis.truncate().length());
        let radius = (hi - lo).length() * 0.5 * scale;
        let away = item.model.transform_point3((lo + hi) * 0.5).distance(volume.capture);
        radius * volume.resolution as f32 >= away
    };
    let items = frame
        .items
        .iter()
        .filter(seen)
        .map(|item| {
            let mut item = item.clone();
            // Scene Reflections see only the shapes' fronts: one whose box holds the point they
            // are drawn from shows nothing of itself from inside (a room's walls, facing in,
            // still show).
            item.look.double_sided &= volume.object != SCENE_ID;
            item
        })
        .collect();
    Frame {
        reflection_volumes: Vec::new(),
        scene_reflections: false,
        object_reflections: false,
        // Scene Reflections leave the sky out, so it is reflected in the ray's own direction.
        background: volume.object != SCENE_ID,
        mode: crate::DrawMode::Lit,
        ..frame.seen_by(face_camera(frame, volume, 0), items)
    }
}

/// The camera that draws face `face` of `volume`, measured from `frame`'s origin.
pub(crate) fn face_camera(frame: &Frame, volume: &ReflectionVolumeItem, face: usize) -> CameraView {
    let (dir, up) = FACES[face.min(5)];
    CameraView {
        view: Mat4::look_at_rh(volume.capture, volume.capture + dir, up),
        proj: Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, NEAR, FAR),
        position: volume.capture,
        origin: frame.camera.origin,
    }
}

/// The frame's reflection maps, one layer a volume, and what makes them.
pub(crate) struct Probes {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    size: u32,
    levels: u32,
    /// Each layer's volume and the version it holds; `None` for a layer not drawn.
    slots: Vec<Option<(StableId, u64)>>,
    /// The faces a volume is drawn into, kept for the next.
    capture: Option<Capture>,
    filter: Option<Filter>,
    /// What stores an object's face with its distances, for faces drawn with that many samples a
    /// pixel.
    distance: Option<(u32, Distance)>,
}

/// The pipeline that stores an object's reflection face with how far each pixel's surface is
/// (`shaders/reflection_distance.wgsl`).
struct Distance {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl Distance {
    fn new(device: &wgpu::Device, samples: u32) -> Self {
        let multisampled = samples > 1;
        let source = include_str!("shaders/reflection_distance.wgsl")
            .replace("@near", &format!("{NEAR:?}"))
            .replace("@far", &format!("{FAR:?}"))
            .replace("@sky", &format!("{SKY_DISTANCE:?}"))
            .replace("@samples", &format!("{}u", samples.max(1)));
        let source = if multisampled { source } else { source.replace("texture_multisampled_2d<f32>", "texture_2d<f32>") };
        let texture = |binding, filterable, multisampled| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf reflection distance layout"),
            entries: &[texture(0, false, false), texture(1, false, multisampled)],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf reflection distance shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf reflection distance pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bayleaf reflection distance"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_full"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_store"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { layout, pipeline }
    }
}

/// Where one volume's scene is drawn: a target of the faces' size, and the cube of faces with their
/// smaller copies.
pub(crate) struct Capture {
    resolution: u32,
    pub(crate) target: RenderTarget,
    cube: wgpu::Texture,
    levels: u32,
}

/// The pipelines that make a volume's pictures ready.
struct Filter {
    layout: wgpu::BindGroupLayout,
    down: wgpu::RenderPipeline,
    convert: wgpu::RenderPipeline,
    /// An object's sharpest level, with its distances.
    texels_pass: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    texels: wgpu::Sampler,
    /// Each pass's numbers, at its own offset.
    steps: wgpu::Buffer,
    stride: u64,
}

/// Most passes one volume's pictures take: the faces' smaller copies (six a level, up to eleven
/// levels) and the map's levels.
const MOST_PASSES: u64 = 6 * 11 + 12;

impl Probes {
    /// Maps of `size` texels a side and `layers` layers (a black stand-in: one texel a side).
    pub(crate) fn new(device: &wgpu::Device, size: u32, layers: u32) -> Self {
        let levels = if size > 1 { map_levels(size) } else { 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayleaf reflection maps"),
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf reflection sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self { texture, view, sampler, size, levels, slots: vec![None; layers as usize], capture: None, filter: None, distance: None }
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    /// The level of the maps' smallest copy.
    pub(crate) fn top_level(&self) -> f32 {
        self.levels.saturating_sub(1) as f32
    }

    /// Makes the maps fit `volumes` (as large as the sharpest one asks, a layer for each) and
    /// `spare` more (pictures kept for objects the frame does not show), anew when they do not;
    /// returns whether they were made anew (and so every volume must be drawn again).
    pub(crate) fn fit(&mut self, device: &wgpu::Device, volumes: &[ReflectionVolumeItem], spare: usize) -> bool {
        let size = map_size(volumes.iter().map(|v| v.resolution).max().unwrap_or(16));
        if self.size == size && self.slots.len() >= (volumes.len() + spare).min(layers_for(usize::MAX) as usize) {
            return false;
        }
        let mut made = Self::new(device, size, layers_for(volumes.len() + spare));
        made.capture = self.capture.take();
        made.filter = self.filter.take();
        made.distance = self.distance.take();
        *self = made;
        true
    }

    /// Gives each of `volumes` a layer: the one it had, else one no volume of the frame holds,
    /// keeping those of the objects in `keep` (most wanted first) while others are free.
    /// Returns each one's layer and whether it must be drawn now.
    pub(crate) fn place(&mut self, volumes: &[ReflectionVolumeItem], keep: &[StableId]) -> Vec<(u32, bool)> {
        place_in(&mut self.slots, volumes, keep)
    }

    /// The layer holding `object`'s pictures, once they are drawn.
    pub(crate) fn layer_of(&self, object: StableId) -> Option<u32> {
        self.slots.iter().position(|s| s.is_some_and(|(o, _)| o == object)).map(|layer| layer as u32)
    }

    /// The faces to draw a volume of `resolution` pixels a face into, at `samples` per pixel; give
    /// them back with [`Self::put_capture`].
    pub(crate) fn take_capture(&mut self, device: &wgpu::Device, resolution: u32, samples: u32) -> Capture {
        match self.capture.take() {
            Some(capture) if capture.resolution == resolution && capture.target.samples() == samples => capture,
            _ => {
                let levels = resolution.max(1).ilog2() + 1;
                let cube = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("bayleaf reflection faces"),
                    size: wgpu::Extent3d { width: resolution, height: resolution, depth_or_array_layers: 6 },
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                Capture { resolution, target: RenderTarget::with_samples(device, resolution, resolution, samples), cube, levels }
            }
        }
    }

    pub(crate) fn put_capture(&mut self, capture: Capture) {
        self.capture = Some(capture);
    }

    /// Copies what `capture`'s target holds (the scene drawn, before post-processing) into face
    /// `face` of its cube.
    pub(crate) fn store_face(device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture, face: usize) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf reflection face") });
        encoder.copy_texture_to_texture(
            capture.target.hdr_texture().as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                texture: &capture.cube,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: face as u32 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d { width: capture.resolution, height: capture.resolution, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
    }

    /// Stores what `capture`'s target holds into face `face` of its cube as [`Self::store_face`]
    /// does, with how far from the face's camera each pixel's surface lies in alpha (Object
    /// Reflections), from the depth the face drew.
    pub(crate) fn store_face_distances(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture, face: usize) {
        let samples = capture.target.samples();
        if self.distance.as_ref().is_none_or(|(s, _)| *s != samples) {
            self.distance = Some((samples, Distance::new(device, samples)));
        }
        let Some((_, distance)) = &self.distance else { return };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf reflection distance group"),
            layout: &distance.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(capture.target.hdr_view()) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(capture.target.depth_view()) },
            ],
        });
        let into = capture.cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: face as u32,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf reflection face with distances") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bayleaf reflection distance pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &into,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&distance.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }

    /// Makes `capture`'s faces' smaller copies, then fills layer `layer` of the maps from them, and
    /// marks the layer as holding `volume`'s pictures. With `distances` (Object Reflections) the
    /// map's sharpest level keeps the faces' own distances in alpha, unblurred.
    pub(crate) fn finish(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture, layer: u32, volume: &ReflectionVolumeItem, distances: bool) {
        let filter = self.filter.get_or_insert_with(|| Filter::new(device));
        // Each pass's numbers first, one write, then every pass in one go.
        let mut steps: Vec<[f32; 4]> = Vec::new();
        for _ in 1..capture.levels {
            for face in 0..6 {
                steps.push([face as f32, 0.0, 0.0, 0.0]);
            }
        }
        let face_texel = std::f32::consts::FRAC_PI_2 / capture.resolution.max(1) as f32;
        for level in 0..self.levels {
            let size = (self.size >> level).max(1) as f32;
            let rough = if self.levels > 1 { level as f32 / (self.levels - 1) as f32 } else { 0.0 };
            let spread = rough * rough * 1.2;
            // The faces' level whose texels are about as far apart as the map's or the taps'.
            let apart = (3.54 / size).max(spread / 3.0);
            let read = (apart / face_texel).log2().clamp(0.0, capture.levels.saturating_sub(1) as f32);
            steps.push([0.0, spread, read, 0.0]);
        }
        let stride = filter.stride as usize / std::mem::size_of::<[f32; 4]>();
        let mut data = vec![[0.0f32; 4]; steps.len() * stride];
        for (i, step) in steps.iter().enumerate() {
            data[i * stride] = *step;
        }
        if steps.len() as u64 > MOST_PASSES {
            return;
        }
        queue.write_buffer(&filter.steps, 0, bytemuck::cast_slice(&data));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf reflection maps") });
        let mut at = 0u64;
        for level in 1..capture.levels {
            let source = capture.cube.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::Cube),
                base_mip_level: level - 1,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let group = filter.group(device, &source);
            for face in 0..6 {
                let into = capture.cube.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    base_array_layer: face,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                Filter::pass(&mut encoder, &into, &filter.down, &group, (at * filter.stride) as u32);
                at += 1;
            }
        }
        let whole = capture.cube.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
        let group = filter.group(device, &whole);
        for level in 0..self.levels {
            let into = self.texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            let pipeline = if distances && level == 0 { &filter.texels_pass } else { &filter.convert };
            Filter::pass(&mut encoder, &into, pipeline, &group, (at * filter.stride) as u32);
            at += 1;
        }
        queue.submit([encoder.finish()]);
        if let Some(slot) = self.slots.get_mut(layer as usize) {
            *slot = Some((volume.object, volume.version));
        }
    }
}

impl Filter {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bayleaf reflection filter layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bayleaf reflection filter shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/reflections.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bayleaf reflection filter pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_full"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bayleaf reflection filter sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // An object's distances are read a texel at a time.
        let texels = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("bayleaf reflection filter texels"), ..Default::default() });
        let stride = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let steps = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bayleaf reflection filter steps"),
            size: stride * MOST_PASSES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { down: make("fs_down"), convert: make("fs_convert"), texels_pass: make("fs_texels"), layout, sampler, texels, steps, stride }
    }

    fn group(&self, device: &wgpu::Device, source: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bayleaf reflection filter group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.steps, offset: 0, size: wgpu::BufferSize::new(16) }),
                },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.texels) },
            ],
        })
    }

    fn pass(encoder: &mut wgpu::CommandEncoder, into: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, offset: u32) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf reflection filter pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: into,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[offset]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_volume_keeps_its_layer_and_is_drawn_again_only_when_it_changes() {
        let volume = |object: u128, version: u64| ReflectionVolumeItem {
            object: StableId::from_u128(object),
            to_box: Mat4::IDENTITY,
            capture: Vec3::splat(0.5),
            extent: Vec3::ONE,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution: 64,
            every_frame: false,
            version,
        };
        let mut slots = vec![None; 2];
        let mut place = |volumes: &[ReflectionVolumeItem]| {
            let placed = place_in(&mut slots, volumes, &[]);
            // Drawn: each placed layer now holds its volume.
            for ((layer, _), v) in placed.iter().zip(volumes) {
                slots[*layer as usize] = Some((v.object, v.version));
            }
            placed
        };
        let first = place(&[volume(1, 7), volume(2, 7)]);
        assert!(first.iter().all(|(_, stale)| *stale), "new volumes are drawn");
        assert_ne!(first[0].0, first[1].0, "each volume has its own layer");
        let again = place(&[volume(2, 7), volume(1, 7)]);
        assert!(again.iter().all(|(_, stale)| !stale), "unchanged volumes are not drawn again");
        assert_eq!((again[0].0, again[1].0), (first[1].0, first[0].0), "each keeps its layer");
        let changed = place(&[volume(1, 8), volume(2, 7)]);
        assert!(changed[0].1 && !changed[1].1, "only the changed one is drawn again");
    }

    #[test]
    fn a_kept_object_s_layer_outlasts_its_frame_and_is_given_up_last() {
        let volume = |object: u128| ReflectionVolumeItem {
            object: StableId::from_u128(object),
            to_box: Mat4::IDENTITY,
            capture: Vec3::splat(0.5),
            extent: Vec3::ONE,
            blend_distance: 0.0,
            intensity: 1.0,
            resolution: 64,
            every_frame: false,
            version: 7,
        };
        let id = StableId::from_u128;
        let mut slots = vec![None; 4];
        let mut place = |volumes: &[ReflectionVolumeItem], keep: &[StableId]| {
            let placed = place_in(&mut slots, volumes, keep);
            for ((layer, _), v) in placed.iter().zip(volumes) {
                slots[*layer as usize] = Some((v.object, v.version));
            }
            placed
        };
        let first = place(&[volume(1), volume(2)], &[]);
        // Another view's frame: 1 and 2 kept, 1 the more wanted.
        place(&[volume(3), volume(4)], &[id(1), id(2)]);
        let back = place(&[volume(1), volume(2)], &[id(3), id(4)]);
        let layers = |placed: &[(u32, bool)]| placed.iter().map(|(layer, _)| *layer).collect::<Vec<_>>();
        assert!(back.iter().all(|(_, stale)| !stale) && layers(&back) == layers(&first), "kept pictures are not drawn again, in their layers: {back:?}");
        // With no layer free, a newcomer takes the least wanted kept one.
        let new = place(&[volume(5), volume(1), volume(2)], &[id(3), id(4)]);
        assert!(new[0].1 && !new[1].1 && !new[2].1, "{new:?}");
        let after = place(&[volume(3), volume(4)], &[]);
        assert!(!after[0].1 && after[1].1, "the more wanted kept its pictures, the least wanted is drawn again: {after:?}");
    }
}

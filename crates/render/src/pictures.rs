//! Camera Pictures (`bayleaf_scene::components::CameraPicture`): before the frame is drawn, the
//! scene is drawn again from each camera that draws into a picture (up to
//! [`MAX_CAMERA_PICTURES`], in hierarchy order), at the picture's size and with the camera's own
//! post-processing, into a texture of its own. Whatever shows the picture's file (a material's Image
//! node, a sprite, an interface image) reads that texture in place of the file's stand-in of one
//! black pixel.
//!
//! Each picture keeps its texture from frame to frame, so a picture drawn only every few frames or
//! when asked keeps showing what it last drew. A picture never shows itself as it is being drawn:
//! inside its own picture (a monitor the camera sees), and inside pictures drawn before it, it shows
//! as it was the last time it was drawn, black the first time. The picture's view is any
//! [`CameraView`] in the frame's space, so a view worked out from another (a portal's) draws the same
//! way.

use std::collections::{HashMap, HashSet};

use bayleaf_core::StableId;
use bayleaf_core::math::DVec3;
use bayleaf_scene::components::{Camera, CameraPicture, PictureRefresh};

use crate::extract::{AssetSource, CameraView, Frame, Viewport};
use crate::gpu::RenderTarget;

pub use bayleaf_scene::components::MAX_CAMERA_PICTURES;

/// A camera that draws into a picture this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureItem {
    /// The camera's object.
    pub object: StableId,
    /// The Camera Picture file, as the component names it.
    pub path: String,
    /// The id of the image the file reads as: items showing the picture have it among their textures.
    pub image: u64,
    /// The picture's width and height, in pixels.
    pub size: (u32, u32),
    /// The camera's view, measured from the frame's origin.
    pub camera: CameraView,
    /// What post-processing makes of the picture: the camera's own asset, else the scene's.
    pub post: crate::PostSettings,
    pub refresh: PictureRefresh,
    /// Frames apart, with `refresh` Every Few Frames.
    pub every: u32,
    /// Which drawing it should show when drawn when asked ([`bayleaf_scene::Scene::picture_refreshes`]).
    pub asked: (u64, u64),
}

impl PictureItem {
    /// Whether it is drawn again now, `since` frames after it was last drawn (`None`: never, or its
    /// texture was made anew), when that drawing showed what `asked` asked for.
    pub fn due(&self, since: Option<u64>, asked: (u64, u64)) -> bool {
        match (self.refresh, since) {
            (_, None) | (PictureRefresh::EveryFrame, _) => true,
            (PictureRefresh::EveryFewFrames, Some(since)) => since >= u64::from(self.every.max(1)),
            (PictureRefresh::WhenAsked, Some(_)) => asked != self.asked,
        }
    }
}

/// A camera that would draw into a picture, found while the frame's objects are gathered.
pub(crate) struct Candidate {
    pub object: StableId,
    pub world: bayleaf_core::math::DMat4,
    pub camera: Camera,
    pub picture: CameraPicture,
}

impl Candidate {
    /// The candidate on object `id`, placed by `world`: a camera whose Camera Picture is on and
    /// names a file.
    pub(crate) fn of(scene: &bayleaf_scene::Scene, id: StableId, world: bayleaf_core::math::DMat4) -> Option<Self> {
        let picture = scene.get::<CameraPicture>(id).filter(|p| p.on && !p.picture.is_empty())?;
        let camera = scene.get::<Camera>(id)?;
        Some(Self { object: id, world, camera: camera.clone(), picture: picture.clone() })
    }
}

/// The pictures `candidates` (in hierarchy order) draw this frame, seen from the frame's `origin`:
/// the first camera for each file, up to [`MAX_CAMERA_PICTURES`]; and a sentence for each camera
/// left out, also said through `assets` as files that do not read are. `post` gives a camera's
/// post-processing.
pub(crate) fn place(
    candidates: Vec<Candidate>,
    origin: DVec3,
    scene: &bayleaf_scene::Scene,
    assets: &mut dyn AssetSource,
    mut post: impl FnMut(StableId, DVec3, &mut dyn AssetSource) -> crate::PostSettings,
) -> (Vec<PictureItem>, Vec<String>) {
    let mut items: Vec<PictureItem> = Vec::new();
    let mut left_out = Vec::new();
    let mut seen = HashSet::new();
    let mut leave_out = |assets: &mut dyn AssetSource, why: String| {
        assets.warn(why.clone());
        left_out.push(why);
    };
    for candidate in candidates {
        let path = candidate.picture.picture.replace('\\', "/");
        if !seen.insert(path.clone()) {
            leave_out(assets, format!("{path}: another camera already draws this Camera Picture, so camera {} is left out", candidate.object));
            continue;
        }
        if items.len() >= MAX_CAMERA_PICTURES {
            leave_out(
                assets,
                format!(
                    "camera {} is left out: at most {MAX_CAMERA_PICTURES} Camera Pictures are drawn a frame, the first in hierarchy order",
                    candidate.object
                ),
            );
            continue;
        }
        let (Some(file), Some(image)) = (assets.picture(&path), assets.image(&path)) else { continue };
        let viewport = Viewport::new(file.width as f32, file.height as f32);
        let camera = CameraView::from_camera(candidate.world, &candidate.camera, viewport).measured_from(origin);
        let post = post(candidate.object, camera.eye(), assets);
        items.push(PictureItem {
            object: candidate.object,
            path,
            image: image.id,
            size: (file.width, file.height),
            camera,
            post,
            refresh: candidate.picture.refresh,
            every: candidate.picture.every,
            asked: scene.picture_refreshes(candidate.object),
        });
    }
    (items, left_out)
}

/// The frame a picture draws: `frame`'s scene seen by its camera, with its post-processing, lit,
/// without the frame's Flat Mirrors (their shapes show their usual reflection) or the editor's
/// selection and grid.
pub(crate) fn picture_frame(frame: &Frame, picture: &PictureItem) -> Frame {
    let items = frame
        .items
        .iter()
        .map(|i| {
            let mut item = i.clone();
            item.look.mirror = None;
            item
        })
        .collect();
    Frame { post: picture.post.clone(), mode: crate::DrawMode::Lit, ..frame.seen_by(picture.camera, items) }
}

/// A picture's texture, kept from frame to frame.
pub(crate) struct Kept {
    pub target: RenderTarget,
    /// The frame it was last drawn at; `None` until it is.
    pub drawn_at: Option<u64>,
    /// What `asked` was when it was last drawn.
    pub asked: (u64, u64),
}

/// The pictures' textures on the GPU, by the image id that shows them.
#[derive(Default)]
pub(crate) struct Pictures {
    kept: HashMap<u64, Kept>,
    /// Frames drawn so far.
    frame: u64,
}

impl Pictures {
    /// Counts another frame; returns its number.
    pub(crate) fn next_frame(&mut self) -> u64 {
        self.frame += 1;
        self.frame
    }

    /// Lets go of the textures of pictures not in `wanted`; returns their image ids.
    pub(crate) fn keep_only(&mut self, wanted: &HashSet<u64>) -> Vec<u64> {
        let gone: Vec<u64> = self.kept.keys().filter(|id| !wanted.contains(id)).copied().collect();
        for id in &gone {
            self.kept.remove(id);
        }
        gone
    }

    /// Picture `image`'s texture, `size` at `samples` per pixel, and whether it was made anew (it was
    /// not kept, or at another size); give it back with [`Self::put`].
    pub(crate) fn take(&mut self, device: &wgpu::Device, image: u64, size: (u32, u32), samples: u32) -> (Kept, bool) {
        let kept = self.kept.remove(&image);
        let (asked, drawn_at) = kept.as_ref().map_or(((0, 0), None), |k| (k.asked, k.drawn_at));
        let (target, made) = RenderTarget::reused(kept.map(|k| k.target), device, size, samples);
        (Kept { target, drawn_at: if made { None } else { drawn_at }, asked }, made)
    }

    pub(crate) fn put(&mut self, image: u64, kept: Kept) {
        self.kept.insert(image, kept);
    }

    /// The texture picture `image` was last drawn into.
    pub(crate) fn target(&self, image: u64) -> Option<&RenderTarget> {
        self.kept.get(&image).map(|k| &k.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(refresh: PictureRefresh) -> PictureItem {
        PictureItem {
            object: StableId::from_u128(7),
            path: "monitor.bpicture".to_owned(),
            image: 3,
            size: (64, 64),
            camera: CameraView::look_at(bayleaf_core::math::Vec3::Z, bayleaf_core::math::Vec3::ZERO, 60.0, 1.0),
            post: crate::PostSettings::default(),
            refresh,
            every: 3,
            asked: (1, 0),
        }
    }

    #[test]
    fn a_picture_is_drawn_when_its_refresh_says_and_always_the_first_time() {
        let every = item(PictureRefresh::EveryFrame);
        assert!(every.due(Some(1), (1, 0)), "every frame");
        let few = item(PictureRefresh::EveryFewFrames);
        assert!(few.due(None, (0, 0)), "the first time");
        assert!(!few.due(Some(1), (1, 0)) && few.due(Some(3), (1, 0)), "every third frame");
        let asked = item(PictureRefresh::WhenAsked);
        assert!(asked.due(None, (0, 0)), "the first time");
        assert!(!asked.due(Some(50), (1, 0)), "not again until asked");
        assert!(asked.due(Some(1), (0, 0)), "when asked again");
    }
}

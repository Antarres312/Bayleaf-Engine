//! CPU side of a frame: what to draw, from where, and which object a screen point hits.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, Mat4, Vec2, Vec3, Vec4};
use bayleaf_scene::Scene;
use std::collections::BTreeSet;
use std::sync::Arc;

use bayleaf_scene::components::{
    BakedLightArea, Camera, Collider2d, Decal, DirectionalLight, Environment, FollowJoint, Light2d, LightKind2d, Mesh, PointLight, Projection, Shading,
    ShadowCaster2d, Shadows2d, Shape, SpotLight, Sprite, SpriteAnimation, TileMap, Transform,
};

use bayleaf_assets::shading::Normals;
use bayleaf_assets::{Image, MeshData};
use bayleaf_scene::lighting::Lighting;

use crate::material::CompiledMaterial;

/// Where a frame gets the files its scene names: materials, images and models, by the path
/// written in the scene. `None` draws the object without it.
pub trait AssetSource {
    fn material(&mut self, path: &str) -> Option<Arc<CompiledMaterial>>;
    /// The material at `path` for a sprite: `None` also when the 2D path cannot draw it
    /// ([`CompiledMaterial::in_2d`]), so the sprite draws without it. A source that keeps
    /// warnings says why.
    fn sprite_material(&mut self, path: &str) -> Option<Arc<CompiledMaterial>> {
        self.material(path).filter(|m| m.in_2d().is_ok())
    }
    fn image(&mut self, path: &str) -> Option<Arc<Image>>;
    /// `material` reading other `values` (one object's own): the same shader and images. A source
    /// with a cache keeps what it made while they stay; this one makes it each time.
    fn with_values(&mut self, material: &Arc<CompiledMaterial>, values: Vec<[f32; 4]>) -> Arc<CompiledMaterial> {
        Arc::new(material.with_slot_values(values))
    }
    /// The Camera Picture (`.bpicture`) at `path`: its size. Its pixels come from the camera that
    /// draws it; [`AssetSource::image`] gives its stand-in.
    fn picture(&mut self, _path: &str) -> Option<bayleaf_assets::picture::PictureFile> {
        None
    }
    fn model(&mut self, path: &str) -> Option<Arc<MeshData>>;
    /// Node `node`'s triangles of the model at `path`, in the node's own space (a model placed as
    /// objects); the whole model when `node` is empty.
    fn model_node(&mut self, path: &str, node: &str) -> Option<Arc<MeshData>>;
    /// `mesh` with its normals made again, smooth or flat. A source with a cache keeps what it
    /// made; this one makes it each time.
    fn shaded(&mut self, mesh: &Arc<MeshData>, normals: Normals) -> Arc<MeshData> {
        Arc::new(bayleaf_assets::shading::shaded(mesh, normals))
    }
    /// `mesh` with its morphs mixed by `weights` for `object`. A source with a cache keeps what it
    /// made while the weights stay; this one makes it each time.
    fn morphed(&mut self, mesh: &Arc<MeshData>, object: StableId, weights: &[f32]) -> Arc<MeshData> {
        let (id, version) = bayleaf_assets::morph::morphed_id(mesh, object_key(object), weights);
        Arc::new(bayleaf_assets::morph::morphed(mesh, weights, id, version))
    }
    /// Each morph's weight of `object`'s model now, when something animates it (as for
    /// [`AssetSource::pose`]). `None` leaves them to the object's Model Animation at the frame's
    /// time, else the file's.
    fn morph_weights(&mut self, _object: StableId) -> Option<Arc<Vec<f32>>> {
        None
    }
    /// A lighting asset (`.blight`) the scene's settings name.
    fn lighting(&mut self, _path: &str) -> Option<Arc<Lighting>> {
        None
    }
    /// The lighting the game gave the scene while it plays, in place of its settings' asset.
    fn lighting_now(&mut self) -> Option<Arc<Lighting>> {
        None
    }
    /// A post-processing asset (`.bpost`) the scene's settings or a camera name.
    fn post(&mut self, _path: &str) -> Option<Arc<bayleaf_scene::post::PostProcessing>> {
        None
    }
    /// The light baked for a Baked Light Area (`.bbake`).
    fn baked_light(&mut self, _path: &str) -> Option<Arc<bayleaf_scene::baked::BakedLight>> {
        None
    }
    /// `mesh` of `object` with its place in `area`'s light map (its shape `index` there) as its
    /// second texture coordinates (see [`crate::light_map::copy_for`]). A source with a cache
    /// keeps what it made; this one makes it each time.
    fn light_mapped(&mut self, mesh: &Arc<MeshData>, object: StableId, area: &Arc<bayleaf_scene::baked::BakedLight>, index: usize) -> Option<Arc<MeshData>> {
        let shape = area.light_map.as_ref()?.objects.get(index)?;
        crate::light_map::copy_for(mesh, object, shape).map(Arc::new)
    }
    /// A tile set (`.btileset`) a Tile Map names.
    fn tile_set(&mut self, _path: &str) -> Option<Arc<bayleaf_scene::tiles::TileSet>> {
        None
    }
    /// Where the nodes of `object`'s model are now, each its matrix in the model (before the
    /// import scale and axes, as [`bayleaf_assets::skeleton::Skeleton::world`] gives them), when
    /// something animates it: the engine's animation states, clips scripts play, or a preview.
    /// `None` leaves it to the object's Model Animation at the frame's time.
    fn pose(&mut self, _object: StableId) -> Option<Arc<Vec<Mat4>>> {
        None
    }
    /// The tile of its sheet `object`'s Sprite Animation shows now, when an animation player
    /// plays it (play mode, a preview). `None` leaves it to the component's own clip at the
    /// frame's time.
    fn sprite_frame(&mut self, _object: StableId) -> Option<u32> {
        None
    }
    /// What a module draws for `object`, which has a Terrain, a Scatter, a Spread Along Spline or
    /// a Bend Along Spline: the terrain's chunks, the things scattered over it, the copies spread
    /// along a spline and the model bent along one,
    /// placed by `world` (the object in the frame's coordinates) and seen by `camera`. Without the
    /// terrain or splines module (the engine's features of those names), nothing.
    fn module_items(&mut self, _scene: &Scene, _object: StableId, _world: Mat4, _camera: &CameraView, _items: &mut Vec<DrawItem>) {}
    /// Meshes made for `object` from data elsewhere than its components (a plugin's, made from its
    /// component and files), in the object's own space; drawn like a model's. None by default.
    fn given_meshes(&mut self, _object: StableId) -> Vec<Arc<GivenMesh>> {
        Vec::new()
    }
    /// The face of the font file at `path` (`.ttf`, `.otf`), with its atlas.
    fn font(&mut self, _path: &str) -> Option<bayleaf_assets::SharedFace> {
        None
    }
    /// The program's own face, for text that names no font when the game has none either.
    fn fallback_font(&mut self) -> Option<bayleaf_assets::SharedFace> {
        None
    }
    /// Page `page` of `face`'s atlas as an image. A source with a cache keeps it while the page
    /// stays the same; this one makes it each time.
    fn font_page(&mut self, face: &bayleaf_assets::font::FontFace, page: usize) -> Option<Arc<Image>> {
        face.page_image(page).map(Arc::new)
    }
    /// The font file the game's text draws in now (Project Settings > Game Text, for the language
    /// it plays in); `None` for the program's own.
    fn game_font(&mut self) -> Option<String> {
        None
    }
    /// What a Text Label of `object` shows now: its game text key's text in the language the game
    /// plays in, with `{name}` filled in from the game's values. This one shows its text as
    /// written (its key when it has no text).
    fn label_text(&mut self, _object: StableId, label: &bayleaf_scene::components::TextLabel) -> String {
        if label.text.is_empty() { label.key.clone() } else { label.text.clone() }
    }
    /// Something the frame could not draw as asked. A source that keeps warnings keeps it.
    fn warn(&mut self, _message: String) {}
}

/// A mesh made for an object from data elsewhere ([`AssetSource::given_meshes`]): its vertices in the
/// object's own space, and how it looks.
#[derive(Clone, Debug)]
pub struct GivenMesh {
    pub mesh: Arc<MeshData>,
    /// A material asset (`.bmaterial`, from the project folder); `color`, `metallic` and
    /// `roughness` when `None`.
    pub material: Option<String>,
    pub color: Vec4,
    pub metallic: f32,
    pub roughness: f32,
}

/// Reads materials, images and models from files, relative to `base`, through caches that
/// notice when a file changes. Every path passes `allow` first (the automation folders).
/// Problems are kept in `warnings`, once each. Make one for each frame: a file many objects use
/// is looked up once while it lasts (its path checked, its time on disk read), not once an object.
pub struct FileAssets<'a> {
    pub base: std::path::PathBuf,
    pub materials: &'a mut crate::MaterialLibrary,
    pub cache: &'a mut bayleaf_assets::AssetCache,
    pub allow: &'a dyn Fn(&std::path::Path) -> Result<std::path::PathBuf, String>,
    pub warnings: Vec<String>,
    asked: Asked,
}

/// What a [`FileAssets`] was already asked for, by the path as the scene names it.
#[derive(Default)]
struct Asked {
    materials: std::collections::HashMap<String, Option<Arc<CompiledMaterial>>>,
    images: std::collections::HashMap<String, Option<Arc<Image>>>,
    models: std::collections::HashMap<String, Option<Arc<MeshData>>>,
    nodes: std::collections::HashMap<(String, String), Option<Arc<MeshData>>>,
}

impl<'a> FileAssets<'a> {
    pub fn new(
        base: std::path::PathBuf,
        materials: &'a mut crate::MaterialLibrary,
        cache: &'a mut bayleaf_assets::AssetCache,
        allow: &'a dyn Fn(&std::path::Path) -> Result<std::path::PathBuf, String>,
    ) -> Self {
        Self { base, materials, cache, allow, warnings: Vec::new(), asked: Asked::default() }
    }
}

impl FileAssets<'_> {
    fn load<T>(&mut self, path: &str, load: impl FnOnce(&mut Self, &std::path::Path) -> Result<T, String>) -> Option<T> {
        // A path an older editor wrote with doubled separators (`C:/\/Folder/…`) reads as the plain one.
        let result = (self.allow)(&self.base.join(bayleaf_core::files::tidy_named(path))).and_then(|full| load(self, &full));
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                // A basic shape's file the project lacks still draws: the engine's own copy.
                let message = match Shape::of_model(path) {
                    Some(shape) => format!("{path}: {error}; the engine's own {} is drawn in its place", shape.label().to_lowercase()),
                    None => format!("{path}: {error}"),
                };
                if !self.warnings.contains(&message) {
                    self.warnings.push(message);
                }
                None
            }
        }
    }
}

impl AssetSource for FileAssets<'_> {
    fn material(&mut self, path: &str) -> Option<Arc<CompiledMaterial>> {
        if let Some(known) = self.asked.materials.get(path) {
            return known.clone();
        }
        let base = self.base.clone();
        let found = self.load(path, |s, full| s.materials.get_in(full, &base));
        self.asked.materials.insert(path.to_owned(), found.clone());
        found
    }
    fn with_values(&mut self, material: &Arc<CompiledMaterial>, values: Vec<[f32; 4]>) -> Arc<CompiledMaterial> {
        self.materials.with_values(material, values)
    }
    fn sprite_material(&mut self, path: &str) -> Option<Arc<CompiledMaterial>> {
        let material = self.material(path)?;
        match material.in_2d() {
            Ok(()) => Some(material),
            Err(why) => {
                let message = format!("{path}: {why}; the sprite is drawn without it");
                if !self.warnings.contains(&message) {
                    self.warnings.push(message);
                }
                None
            }
        }
    }
    fn image(&mut self, path: &str) -> Option<Arc<Image>> {
        if let Some(known) = self.asked.images.get(path) {
            return known.clone();
        }
        let found = self.load(path, |s, full| s.cache.image(full));
        self.asked.images.insert(path.to_owned(), found.clone());
        found
    }
    fn picture(&mut self, path: &str) -> Option<bayleaf_assets::picture::PictureFile> {
        self.load(path, |s, full| s.cache.picture(full))
    }
    fn model(&mut self, path: &str) -> Option<Arc<MeshData>> {
        if let Some(known) = self.asked.models.get(path) {
            return known.clone();
        }
        let found = self.load(path, |s, full| s.cache.model(full));
        self.asked.models.insert(path.to_owned(), found.clone());
        found
    }
    fn model_node(&mut self, path: &str, node: &str) -> Option<Arc<MeshData>> {
        let key = (path.to_owned(), node.to_owned());
        if let Some(known) = self.asked.nodes.get(&key) {
            return known.clone();
        }
        let found = self.load(path, |s, full| s.cache.model_node(full, node));
        self.asked.nodes.insert(key, found.clone());
        found
    }
    fn shaded(&mut self, mesh: &Arc<MeshData>, normals: Normals) -> Arc<MeshData> {
        self.cache.shaded(mesh, normals)
    }
    fn morphed(&mut self, mesh: &Arc<MeshData>, object: StableId, weights: &[f32]) -> Arc<MeshData> {
        self.cache.morphed(mesh, object_key(object), weights)
    }
    fn lighting(&mut self, path: &str) -> Option<Arc<Lighting>> {
        self.load(path, |s, full| s.materials.lighting(full))
    }
    fn post(&mut self, path: &str) -> Option<Arc<bayleaf_scene::post::PostProcessing>> {
        self.load(path, |s, full| s.materials.post(full))
    }
    fn baked_light(&mut self, path: &str) -> Option<Arc<bayleaf_scene::baked::BakedLight>> {
        self.load(path, |s, full| s.materials.baked_light(full))
    }
    fn light_mapped(&mut self, mesh: &Arc<MeshData>, object: StableId, area: &Arc<bayleaf_scene::baked::BakedLight>, index: usize) -> Option<Arc<MeshData>> {
        self.materials.light_mapped(mesh, object, area, index)
    }
    fn tile_set(&mut self, path: &str) -> Option<Arc<bayleaf_scene::tiles::TileSet>> {
        self.load(path, |s, full| s.materials.tile_set(full))
    }
    fn font(&mut self, path: &str) -> Option<bayleaf_assets::SharedFace> {
        let base = self.base.clone();
        self.load(path, |s, full| s.cache.font(full, &base))
    }
    fn fallback_font(&mut self) -> Option<bayleaf_assets::SharedFace> {
        self.cache.fallback_font()
    }
    fn font_page(&mut self, face: &bayleaf_assets::font::FontFace, page: usize) -> Option<Arc<Image>> {
        self.cache.font_page(face, page)
    }
    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }
}

/// Draws every object without its files.
pub struct NoAssets;

impl AssetSource for NoAssets {
    fn material(&mut self, _: &str) -> Option<Arc<CompiledMaterial>> {
        None
    }
    fn image(&mut self, _: &str) -> Option<Arc<Image>> {
        None
    }
    fn model(&mut self, _: &str) -> Option<Arc<MeshData>> {
        None
    }
    fn model_node(&mut self, _: &str, _: &str) -> Option<Arc<MeshData>> {
        None
    }
}

/// Lights that light every point (and may cast shadows): sun-like lights first, then those nearest
/// the camera. Point and spot lights past them light only what they reach, sorted into clusters
/// ([`crate::clusters`]), up to [`crate::clusters::MAX_EXTRA_LIGHTS`] more.
pub const MAX_LIGHTS: usize = 8;
/// Most point and spot 2D lights a frame lights sprites with: those nearest the camera.
pub const MAX_LIGHTS_2D: usize = 32;
/// Most edges of Shadow Casters 2D a frame's 2D lights are stopped by: those nearest the camera.
pub const MAX_SHADOW_EDGES_2D: usize = 128;
/// Most Baked Light Areas a frame lights with: those nearest the camera. Where their boxes meet or
/// overlap, their light is blended.
pub const MAX_BAKED_AREAS: usize = 4;
/// Most Reflection Volumes a frame reflects with: those nearest the camera.
pub const MAX_REFLECTION_VOLUMES: usize = 8;

/// The size of the picture a camera fills, in pixels; a height of 0 when only its shape is known
/// (then a camera with pixels per unit shows its `size` as if it had none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// A picture of this width to height, in no known pixels.
    pub const fn shape(aspect: f32) -> Self {
        Self { width: aspect, height: 0.0 }
    }

    pub fn aspect(self) -> f32 {
        if self.height > 0.0 { self.width / self.height } else { self.width }
    }
}

/// Where the scene is seen from. A frame is drawn in coordinates measured from `origin`, a world
/// point at or near the camera, so the GPU's single precision stays exact however far from the
/// world's centre the camera is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub view: Mat4,
    pub proj: Mat4,
    /// The eye, measured from `origin`.
    pub position: Vec3,
    /// The world point the frame's coordinates start from.
    pub origin: DVec3,
}

impl CameraView {
    /// Perspective camera at `eye` looking at `target`, +Y up, measured from the world's centre.
    pub fn look_at(eye: Vec3, target: Vec3, fov_degrees: f32, aspect: f32) -> Self {
        let up = if (target - eye).normalize_or_zero().cross(Vec3::Y).length_squared() < 1e-6 { Vec3::Z } else { Vec3::Y };
        Self {
            view: Mat4::look_at_rh(eye, target, up),
            proj: Mat4::perspective_rh(fov_degrees.to_radians(), aspect.max(1e-3), 0.05, 5000.0),
            position: eye,
            origin: DVec3::ZERO,
        }
    }

    /// Like [`Self::look_at`] for world points in double precision: the frame is measured from the eye.
    pub fn look_at_world(eye: DVec3, target: DVec3, fov_degrees: f32, aspect: f32) -> Self {
        Self { origin: eye, ..Self::look_at(Vec3::ZERO, (target - eye).as_vec3(), fov_degrees, aspect) }
    }

    /// The view through a camera component placed by `world` into a picture of `viewport`,
    /// measured from the camera. An orthographic camera with pixels per unit, in a viewport of known
    /// pixels, shows each image pixel as a whole number of screen pixels and moves by whole pixels.
    pub fn from_camera(world: DMat4, camera: &Camera, viewport: Viewport) -> Self {
        let aspect = viewport.aspect().max(1e-3);
        // Scale on a camera object does not stretch the view.
        let (_, rotation, mut position) = world.to_scale_rotation_translation();
        let view = Mat4::from_quat(rotation.as_quat()).inverse();
        let proj = match camera.projection {
            Projection::Perspective => Mat4::perspective_rh(camera.fov.to_radians(), aspect, camera.near, camera.far),
            Projection::Orthographic => {
                let mut h = camera.size;
                if let Some(whole) = whole_pixels(camera, viewport) {
                    h = whole.half_height;
                    position += rotation * whole.nudge(rotation.inverse() * position, viewport);
                }
                Mat4::orthographic_rh(-h * aspect, h * aspect, -h, h, camera.near, camera.far)
            }
        };
        Self { view, proj, position: Vec3::ZERO, origin: position }
    }

    /// An orthographic view straight along −Z onto the XY plane around `center`, showing
    /// `half_height` above and below it (2D work); measured from its eye, far in front.
    pub fn flat(center: DVec3, half_height: f32, aspect: f32) -> Self {
        let (h, aspect) = (half_height.max(1e-3), aspect.max(1e-3));
        Self {
            view: Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y),
            proj: Mat4::orthographic_rh(-h * aspect, h * aspect, -h, h, 0.05, 2.0 * FLAT_BACK as f32),
            position: Vec3::ZERO,
            origin: center + DVec3::Z * FLAT_BACK,
        }
    }

    /// A perspective view that shows a sphere of `radius` around `center` from a three-quarter angle.
    pub fn framing(center: DVec3, radius: f32, aspect: f32) -> Self {
        let distance = f64::from(radius.max(0.5)) * 2.6 + 1.0;
        let eye = center + DVec3::new(0.6, 0.45, 0.65).normalize() * distance;
        Self::look_at_world(eye, center, 50.0, aspect)
    }

    /// The same view measured from `origin` instead: what it sees stays the same.
    pub fn measured_from(self, origin: DVec3) -> Self {
        let shift = (origin - self.origin).as_vec3();
        Self { view: self.view * Mat4::from_translation(shift), position: self.position - shift, origin, ..self }
    }

    /// `world` (a world matrix in double precision) measured from this view's origin.
    pub fn relative(&self, world: DMat4) -> Mat4 {
        let mut m = world;
        m.w_axis -= self.origin.extend(0.0);
        m.as_mat4()
    }

    /// A world point measured from this view's origin.
    pub fn relative_point(&self, point: DVec3) -> Vec3 {
        (point - self.origin).as_vec3()
    }

    /// The eye in world space.
    pub fn eye(&self) -> DVec3 {
        self.origin + self.position.as_dvec3()
    }
    pub fn view_proj(&self) -> Mat4 {
        self.proj * self.view
    }

    /// World-space ray through a point in normalized device coordinates (−1 to 1, +Y up).
    pub fn ray(&self, ndc: Vec2) -> Ray {
        let inverse = self.view_proj().inverse();
        let near = inverse.project_point3(Vec3::new(ndc.x, ndc.y, 0.0));
        let far = inverse.project_point3(Vec3::new(ndc.x, ndc.y, 1.0));
        Ray { origin: near, direction: far - near }
    }
}

/// How far in front of the XY plane a flat view's eye is: it sees this far behind the plane too.
const FLAT_BACK: f64 = 1000.0;

/// An orthographic camera's view in whole pixels: how much of the world it shows and how far one
/// screen pixel is in it.
struct WholePixels {
    half_height: f32,
    /// Scene units per screen pixel.
    step: f64,
}

/// The whole-pixel view of `camera` in `viewport`, when it has pixels per unit and the viewport's
/// pixels are known: each image pixel as large a whole number of screen pixels as still shows at
/// least the camera's `size` above and below its centre.
fn whole_pixels(camera: &Camera, viewport: Viewport) -> Option<WholePixels> {
    let ppu = camera.pixels_per_unit;
    if ppu <= 0.0 || viewport.height < 1.0 {
        return None;
    }
    let scale = (viewport.height / (2.0 * camera.size * ppu)).floor().max(1.0);
    Some(WholePixels { half_height: viewport.height / (2.0 * scale * ppu), step: 1.0 / f64::from(scale * ppu) })
}

impl WholePixels {
    /// The move, in the camera's own axes, from `local` (its place in them) to the nearest place
    /// where screen pixels and image pixels line up: a pixel's edge at the centre, or its middle
    /// when the viewport has an odd number of pixels that way. Never more than a screen pixel: so
    /// far out that a pixel is below the numbers' precision, the camera stays where it is.
    fn nudge(&self, local: DVec3, viewport: Viewport) -> DVec3 {
        let axis = |value: f64, pixels: f32| {
            let half = if (pixels.round() as i64) % 2 == 1 { 0.5 } else { 0.0 };
            let delta = ((value / self.step - half).round() + half) * self.step - value;
            if delta.is_finite() && delta.abs() <= self.step { delta } else { 0.0 }
        };
        DVec3::new(axis(local.x, viewport.width), axis(local.y, viewport.height), 0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

/// One drawn thing: a model, a sprite, a particle or a basic shape.
#[derive(Clone, Debug)]
pub struct DrawItem {
    pub object: StableId,
    /// The basic shape drawn when `mesh` is `None`: a sprite's quad, a particle's shape, or the
    /// shape standing in for a model that cannot be read (see `Mesh::stand_in`).
    pub shape: Shape,
    pub model: Mat4,
    pub color: Vec4,
    pub metallic: f32,
    pub roughness: f32,
    /// Sprites ignore lighting.
    pub unlit: bool,
    /// A compiled material graph; `None` uses colour, metallic and roughness.
    pub material: Option<Arc<CompiledMaterial>>,
    /// A loaded model, drawn instead of `shape`.
    pub mesh: Option<Arc<MeshData>>,
    /// Images by texture slot: a sprite's image, or a material's Texture nodes in order. A
    /// missing image reads as white.
    pub textures: Vec<Option<Arc<Image>>>,
    /// The model's triangles this item draws (first index, count); None for all of them.
    pub part: Option<(u32, u32)>,
    /// Adds its light to what is behind instead of covering it (fire, sparks).
    pub additive: bool,
    /// The part of its images it shows: offset x and y, then width and height, in texture
    /// coordinates; `[0, 0, 1, 1]` for all (a flipbook's frame is less).
    pub uv_rect: [f32; 4],
    /// A model with a skeleton: where its vertices go now (the renderer moves them there on the
    /// GPU). `None` draws such a model at rest.
    pub skin: Option<Arc<Skin>>,
    /// A sprite: drawn by the 2D path, in this order; `None` for 3D shapes.
    pub sprite: Option<SpriteOrder>,
    /// What a model's own material adds; [`Look::PLAIN`] for everything else.
    pub look: Look,
    /// From how far from the eye it starts to fade, and where it is gone (dithered away, so it
    /// stays opaque); `None` never fades. A second number below 0 is a level of detail fading
    /// in or out instead (see [`detail_fade`]).
    pub fade: Option<[f32; 2]>,
    /// A glyph of text in the world (a Text Label's): drawn by the text path from its font's atlas
    /// in texture slot 0; `None` for everything else.
    pub text: Option<crate::text::TextLook>,
}

/// What a model's own material adds to an item: light given off, ambient occlusion (its image in
/// texture slot 3, the light given off's in slot 4), how alpha is used, sides, and which texture
/// coordinates its images read; and how much the wind sways it (scattered grass and trees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Light given off (linear RGB, may pass 1).
    pub emissive: Vec3,
    /// How much of the occlusion image applies: 0 none, 1 all.
    pub occlusion: f32,
    /// How alpha is used; `None` blends when the colour or material is see-through.
    pub alpha: Option<bayleaf_assets::AlphaMode>,
    /// Both sides of its triangles show; else only the front.
    pub double_sided: bool,
    /// A bit for each texture slot that reads the second set of texture coordinates, and bit 5
    /// when `uv_rect` and `uv_rotation` move the second set instead of the first.
    pub second_uvs: u8,
    /// For a material graph whose image properties take the model's maps: two bits for each of
    /// its texture slots (slot 0 the lowest) saying how a map shown there reads the model's texture
    /// coordinates, as the model's own material would: the high bit for the second set, the low
    /// bit when `uv_rect` and `uv_rotation` (the model's texture transform) move it. 0 for its own
    /// coordinates, the first set as it is. The material moves them itself (`bl_model_uv` in
    /// material.wgsl), so its other images read them unmoved.
    pub model_uvs: u8,
    /// Radians the texture coordinates turn (counter-clockwise) after `uv_rect`'s scale.
    pub uv_rotation: f32,
    /// How far the wind sways it: its points move about this share of their height above its
    /// origin, back and forth with time (none at time 0); 0 keeps it still. Not for skinned models.
    pub wind: f32,
    /// Lit from all around by the light map of the frame's baked area of this place in
    /// [`Frame::baked_lights`], read at its second texture coordinates (see [`crate::light_map`]).
    pub light_map: Option<u8>,
    /// A Flat Mirror's shape: reflects the picture of the frame's mirror of this place in
    /// [`Frame::mirrors`] (see [`crate::mirrors`]).
    pub mirror: Option<u8>,
}

impl Look {
    /// Nothing added: both sides show, alpha as the colour says.
    pub const PLAIN: Look = Look {
        emissive: Vec3::ZERO,
        occlusion: 0.0,
        alpha: None,
        double_sided: true,
        second_uvs: 0,
        model_uvs: 0,
        uv_rotation: 0.0,
        wind: 0.0,
        light_map: None,
        mirror: None,
    };
}

/// Where a sprite draws among the others (see the Sprite component), and how its image is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpriteOrder {
    pub layer: i32,
    pub order: i32,
    /// Over the 3D scene instead of in it.
    pub overlay: bool,
    /// A Tile Map's tile among the others of its layer and order: its tile layer, then its row
    /// (see [`bayleaf_scene::tile_grid::draw_rank`]), lowest first; 0 and 0 for other sprites.
    pub tile_order: [i32; 2],
    /// Its image cut in nine; `None` stretches the whole image.
    pub slices: Option<bayleaf_scene::components::Slices>,
}

/// Where a skinned model's vertices go: the matrix each of its bindings moves them by (see
/// [`bayleaf_assets::skeleton::Skeleton::skin_matrices`]), and the box round the posed model.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub matrices: Vec<Mat4>,
    pub min: Vec3,
    pub max: Vec3,
}

/// A Tile Map's cells, each a sprite in the world showing its tile's part of the tile set's image:
/// its visible layers first to last (each at its own draw depth among sprites where it has one,
/// else the map's), tinted by the map's and the layer's colour, an animated tile
/// showing its frame at `time`. On a square grid a tile fills its cell; on the others it is as wide
/// as the cell, as tall as the tile set's tiles are for that width, and stands on the bottom of the
/// cell's box, rows farther up drawn first. Without a tile set that loads, each cell shows the
/// colour; a tile past the set's last shows nothing.
fn tile_items(id: StableId, map: &TileMap, world: Mat4, time: f32, assets: &mut dyn AssetSource, items: &mut Vec<DrawItem>) {
    use bayleaf_scene::components::TileGrid;
    if map.cell_count() == 0 {
        return;
    }
    let tiles = if map.tile_set.is_empty() { None } else { assets.tile_set(&map.tile_set) };
    let image = tiles.as_ref().and_then(|t| assets.image(&t.image));
    let normal = tiles.as_ref().filter(|t| !t.normal.is_empty()).and_then(|t| assets.image(&t.normal));
    let [w, h] = map.cell_size;
    let tall = match (map.grid, &tiles) {
        (TileGrid::Square, _) | (_, None) => h,
        (_, Some(t)) => w * t.tile_size[1] as f32 / t.tile_size[0].max(1) as f32,
    };
    let base = DrawItem {
        object: id,
        shape: Shape::Quad,
        model: world,
        color: Vec4::from(map.color),
        metallic: 0.0,
        roughness: 1.0,
        unlit: true,
        material: None,
        mesh: None,
        textures: sprite_textures(image.clone(), normal),
        part: None,
        additive: false,
        look: Look::PLAIN,
        uv_rect: WHOLE_IMAGE,
        skin: None,
        sprite: None,
        fade: None,
        text: None,
    };
    for (index, layer) in map.tile_layers.iter().enumerate().filter(|(_, l)| l.visible) {
        let color = Vec4::from(map.color) * Vec4::from(layer.color);
        let depth = layer.draw_depth(map);
        for &[x, y, painted] in &layer.cells {
            let tile = tiles.as_ref().map_or(painted as u32, |t| t.shown(painted as u32, time));
            let uv_rect = match (&tiles, &image) {
                // The sprite shader reads no nearer a tile's edges than half a pixel, so a
                // neighbouring tile never bleeds in.
                (Some(tiles), Some(_)) => match tiles.uv_rect(tile) {
                    Some(uv) => uv,
                    None => continue,
                },
                (Some(tiles), None) if tile >= tiles.count() => continue,
                _ => WHOLE_IMAGE,
            };
            let [cx, cy] = map.cell_centre(x, y);
            let centre = Vec3::new(cx, cy - h * 0.5 + tall * 0.5, 0.0);
            let model = world * Mat4::from_translation(centre) * Mat4::from_scale(Vec3::new(w, tall, 1.0));
            let tile_order = [index as i32, bayleaf_scene::tile_grid::draw_rank(map.grid, x, y)];
            let sprite = Some(SpriteOrder { layer: depth.layer, order: depth.order, overlay: false, tile_order, slices: None });
            items.push(DrawItem { model, uv_rect, color, sprite, ..base.clone() });
        }
    }
}

/// The edges of a Shadow Caster 2D's outline on the plane (its Collider 2D's, else its Sprite's
/// rectangle), counter-clockwise round it, measured from the frame's origin like `world`.
fn shadow_edges(scene: &Scene, id: StableId, world: Mat4, edges: &mut Vec<[Vec2; 2]>) {
    let outline: Vec<[f64; 2]> = match (scene.get::<Collider2d>(id), scene.get::<Sprite>(id)) {
        (Some(collider), _) => collider.outline(),
        (None, Some(sprite)) => {
            let [w, h] = sprite.size.map(|s| f64::from(s) / 2.0);
            vec![[-w, -h], [w, -h], [w, h], [-w, h]]
        }
        (None, None) => return,
    };
    let mut points: Vec<Vec2> = outline.iter().map(|[x, y]| world.transform_point3(Vec3::new(*x as f32, *y as f32, 0.0)).truncate()).collect();
    // A mirrored object turns its outline the other way round.
    if world.x_axis.truncate().truncate().perp_dot(world.y_axis.truncate().truncate()) < 0.0 {
        points.reverse();
    }
    edges.extend((0..points.len()).map(|i| [points[i], points[(i + 1) % points.len()]]).filter(|[a, b]| a.distance_squared(*b) > 1e-12));
}

/// The outline of a Tile Map's solid tiles (see [`bayleaf_scene::tile_grid::solid_outline`]) on the
/// plane, counter-clockwise round each solid part; none without its tile set.
fn tile_shadow_edges(map: &TileMap, world: Mat4, assets: &mut dyn AssetSource, edges: &mut Vec<[Vec2; 2]>) {
    let Some(set) = (!map.tile_set.is_empty()).then(|| assets.tile_set(&map.tile_set)).flatten() else { return };
    let mirrored = world.x_axis.truncate().truncate().perp_dot(world.y_axis.truncate().truncate()) < 0.0;
    let at = |[x, y]: [f64; 2]| world.transform_point3(Vec3::new(x as f32, y as f32, 0.0)).truncate();
    for [a, b] in bayleaf_scene::tile_grid::solid_outline(map, &set) {
        // A mirrored map turns its outline the other way round.
        let (a, b) = if mirrored { (at(b), at(a)) } else { (at(a), at(b)) };
        if a.distance_squared(b) > 1e-12 {
            edges.push([a, b]);
        }
    }
}

/// A sprite's material, and its images by slot: with a material, the material's images in slots
/// 0 to 3 and the sprite's own image (the first of `own`) in slot 4, where the sprite material
/// shader reads it, and no normal map; without, `own`.
fn sprite_material(sprite: &Sprite, own: Vec<Option<Arc<Image>>>, assets: &mut dyn AssetSource) -> (Option<Arc<CompiledMaterial>>, Vec<Option<Arc<Image>>>) {
    let Some(material) = (!sprite.material.is_empty()).then(|| assets.sprite_material(&sprite.material)).flatten() else {
        return (None, own);
    };
    let mut slots: Vec<Option<Arc<Image>>> = material_images(&material, &Default::default(), None, assets);
    slots.resize(crate::material::MAX_TEXTURES, None);
    slots.push(own.into_iter().next().flatten());
    (Some(material), slots)
}

/// A sprite's images by slot: its image, then its normal map in slot 2, where the sprite shader
/// reads it as plain numbers (an empty slot 2 is flat).
fn sprite_textures(image: Option<Arc<Image>>, normal: Option<Arc<Image>>) -> Vec<Option<Arc<Image>>> {
    match (image, normal) {
        (image, Some(normal)) => vec![image, None, Some(normal)],
        (Some(image), None) => vec![Some(image)],
        (None, None) => Vec::new(),
    }
}

/// The whole image, as most items show it.
pub const WHOLE_IMAGE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl DrawItem {
    /// The box around the item before its model matrix: the model's, or the unit shape's.
    pub fn local_bounds(&self) -> (Vec3, Vec3) {
        if let Some(skin) = &self.skin {
            return (skin.min, skin.max);
        }
        if let Some(mesh) = &self.mesh {
            return (Vec3::from(mesh.min), Vec3::from(mesh.max));
        }
        match self.shape {
            Shape::Plane => (Vec3::new(-0.5, -0.001, -0.5), Vec3::new(0.5, 0.001, 0.5)),
            Shape::Quad => (Vec3::new(-0.5, -0.5, -0.001), Vec3::new(0.5, 0.5, 0.001)),
            Shape::Cube | Shape::Sphere => (Vec3::splat(-0.5), Vec3::splat(0.5)),
        }
    }

    pub fn is_transparent(&self) -> bool {
        use bayleaf_assets::AlphaMode;
        match self.look.alpha {
            Some(AlphaMode::Opaque | AlphaMode::Mask(_)) => false,
            Some(AlphaMode::Blend) => true,
            None => {
                self.unlit
                    || match &self.material {
                        Some(material) => material.transparent,
                        None => self.color.w < 1.0,
                    }
            }
        }
    }
}

/// What kind of source a light is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightItem {
    pub kind: LightKind,
    /// World-space position (point and spot lights).
    pub position: Vec3,
    /// World-space direction the light travels in (directional and spot lights).
    pub direction: Vec3,
    /// Linear RGB times intensity.
    pub radiance: Vec3,
    /// Distance at which a point or spot light has faded out.
    pub range: f32,
    /// Cosines of the spot cone's outer edge and of where its fade starts.
    pub cos_outer: f32,
    pub cos_inner: f32,
    /// This light casts shadows (the first light that does; one at a time).
    pub shadows: bool,
}

impl LightItem {
    pub const fn directional(direction: Vec3, radiance: Vec3, shadows: bool) -> Self {
        Self { kind: LightKind::Directional, position: Vec3::ZERO, direction, radiance, range: 0.0, cos_outer: -1.0, cos_inner: -1.0, shadows }
    }
}

/// A point or spot Light 2D in a frame. It lights sprites by their place on the XY plane, at any
/// depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light2dItem {
    /// Point or spot.
    pub kind: LightKind2d,
    /// Where it is, measured from the frame's origin.
    pub position: Vec3,
    /// A spot's direction on the plane, unit length.
    pub direction: Vec2,
    /// Linear RGB times intensity.
    pub radiance: Vec3,
    pub radius: f32,
    /// Share of the radius it fades over, toward its edge.
    pub falloff: f32,
    /// Cosines of a spot's outer edge and of where its fade starts; -1 for a point light.
    pub cos_outer: f32,
    pub cos_inner: f32,
    /// Whether the frame's 2D shadow edges stop its light.
    pub shadows: bayleaf_scene::components::Shadows2d,
    /// How wide the light itself is, for soft shadows; 0 for a tenth of its radius.
    pub size: f32,
}

/// A sky: colours straight up, at the horizon and below it, in linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
}

/// An image of the surroundings (a panorama) a lighting asset names: drawn as the sky, lighting
/// shapes from all around and reflected by them, in place of the sky's colours.
#[derive(Clone, Debug)]
pub struct SkyImage {
    pub image: Arc<Image>,
    /// Radians it is turned around the up axis.
    pub turn: f32,
    /// How bright it is, drawn and as light.
    pub strength: f32,
    /// How strongly its light reaches shapes from all around (the lighting's ambient).
    pub ambient: f32,
}

/// The light baked for a Baked Light Area, and where its box is.
#[derive(Clone, Debug)]
pub struct BakedLightItem {
    /// From the frame's space to the box, 0 to 1 along each side.
    pub to_box: Mat4,
    pub baked: Arc<bayleaf_scene::baked::BakedLight>,
}

/// A Reflection Volume: where its box is, where it draws the scene around it from, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct ReflectionVolumeItem {
    /// The object the volume is on; its own shapes are left out of its pictures.
    pub object: StableId,
    /// From the frame's space to the box, 0 to 1 along each side.
    pub to_box: Mat4,
    /// Where the scene is drawn from (the box's centre), in the frame's space.
    pub capture: Vec3,
    /// The box's sides' lengths in the world, along its own axes.
    pub extent: Vec3,
    /// How far inside its sides, in world units, its reflection fades out.
    pub blend_distance: f32,
    pub intensity: f32,
    /// Pixels along each side of its six pictures.
    pub resolution: u32,
    /// Drawn again every frame; else only when [`Self::version`] changes.
    pub every_frame: bool,
    /// Changes whenever the pictures must be drawn again: the volume moved or changed, the scene
    /// was edited or opened, or `render.reflections.capture` asked.
    pub version: u64,
}

impl ReflectionVolumeItem {
    /// How much room its box takes, for putting the smaller of overlapping volumes in front.
    pub fn room(&self) -> f32 {
        self.extent.x * self.extent.y * self.extent.z
    }

    /// How far `eye` (in the frame's space) is from its box: 0 inside it.
    fn away(&self, eye: Vec3) -> f32 {
        let to_frame = self.to_box.inverse();
        let inside = self.to_box.transform_point3(eye).clamp(Vec3::ZERO, Vec3::ONE);
        let distance = to_frame.transform_point3(inside).distance(eye);
        if distance.is_finite() { distance } else { f32::MAX }
    }
}

/// The Reflection Volume on `id`, placed by `world` (in the world) and `frame_world` (in the
/// frame's space).
fn reflection_volume_of(scene: &Scene, id: StableId, world: DMat4, frame_world: Mat4) -> Option<ReflectionVolumeItem> {
    use std::hash::{Hash, Hasher};
    let volume = scene.get::<bayleaf_scene::components::ReflectionVolume>(id)?;
    let to_frame = crate::bake::box_to(frame_world, volume.size);
    if to_frame.determinant().abs() <= f32::EPSILON {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for v in world.to_cols_array() {
        v.to_bits().hash(&mut hasher);
    }
    for v in volume.size.iter().chain([&volume.blend_distance, &volume.intensity]) {
        v.to_bits().hash(&mut hasher);
    }
    (volume.resolution, volume.update == bayleaf_scene::components::ReflectionUpdate::EveryFrame).hash(&mut hasher);
    scene.reflection_captures(id).hash(&mut hasher);
    Some(ReflectionVolumeItem {
        object: id,
        to_box: to_frame.inverse(),
        capture: to_frame.transform_point3(Vec3::splat(0.5)),
        extent: Vec3::new(to_frame.x_axis.truncate().length(), to_frame.y_axis.truncate().length(), to_frame.z_axis.truncate().length()),
        blend_distance: volume.blend_distance,
        intensity: volume.intensity,
        resolution: volume
            .resolution
            .clamp(*bayleaf_scene::components::REFLECTION_RESOLUTIONS.start(), *bayleaf_scene::components::REFLECTION_RESOLUTIONS.end()),
        every_frame: volume.update == bayleaf_scene::components::ReflectionUpdate::EveryFrame,
        version: hasher.finish(),
    })
}

/// The [`MAX_REFLECTION_VOLUMES`] of `volumes` nearest `eye` (the camera inside counts as
/// nearest), smallest first: where they overlap, the smaller is in front.
pub(crate) fn nearest_reflections(mut volumes: Vec<ReflectionVolumeItem>, eye: Vec3) -> Vec<ReflectionVolumeItem> {
    volumes.sort_by(|a, b| a.away(eye).total_cmp(&b.away(eye)));
    volumes.truncate(MAX_REFLECTION_VOLUMES);
    volumes.sort_by(|a, b| a.room().total_cmp(&b.room()));
    volumes
}

/// Which drawing of `scene` Scene Reflections should show: changes when the scene is edited or
/// opened, or every Reflection Volume is asked to draw again.
fn scene_version(scene: &Scene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    scene.reflection_captures(crate::reflections::SCENE_ID).hash(&mut hasher);
    hasher.finish()
}

/// Ambient light and background for a scene without an environment.
const DEFAULT_AMBIENT: Vec3 = Vec3::new(0.22, 0.24, 0.28);
const DEFAULT_CLEAR: Vec4 = Vec4::new(0.035, 0.04, 0.05, 1.0);
/// Ambient light from an environment's colours at strength 1.
const ENVIRONMENT_AMBIENT: f32 = 0.5;

/// Everything one frame needs, independent of the GPU.
#[derive(Clone, Debug)]
pub struct Frame {
    pub camera: CameraView,
    pub items: Vec<DrawItem>,
    /// Sun-like lights first, then the nearest the camera: the first [`MAX_LIGHTS`] light every
    /// point, the rest only the clusters they reach.
    pub lights: Vec<LightItem>,
    /// The light sprites in the world get from Global 2D lights (linear RGB); `None` when the scene
    /// has no Light 2D, and sprites show their own colours.
    pub ambient2d: Option<Vec3>,
    /// Point and spot 2D lights, nearest the camera first, at most [`MAX_LIGHTS_2D`].
    pub lights2d: Vec<Light2dItem>,
    /// The edges of Shadow Casters 2D's outlines on the plane, measured from the frame's origin,
    /// each going counter-clockwise round its shape (from, to): those nearest the camera, at most
    /// [`MAX_SHADOW_EDGES_2D`], and none when no 2D light casts shadows.
    pub shadow_edges2d: Vec<[Vec2; 2]>,
    /// How much light each of `shadow_edges2d` stops, 0 to 1: its caster's opacity.
    pub shadow_opacity2d: Vec<f32>,
    /// Light from above (the sky) that every shape gets.
    pub ambient: Vec3,
    /// Light from below (the ground).
    pub ambient_ground: Vec3,
    pub clear_color: Vec4,
    /// The sky drawn behind the scene, if the scene has one.
    pub sky: Option<Sky>,
    /// An image of the surroundings that lights and is reflected, and is the sky when one is drawn.
    pub sky_image: Option<SkyImage>,
    /// Light baked ahead from all around, which lights what is inside its box in place of the
    /// sky's even light: the areas nearest the camera first (the camera inside counts as
    /// nearest), up to [`MAX_BAKED_AREAS`].
    pub baked_lights: Vec<BakedLightItem>,
    /// Reflection Volumes: the nearest the camera, up to [`MAX_REFLECTION_VOLUMES`], smallest
    /// first. Shiny surfaces inside their boxes reflect the scene they drew around them.
    pub reflection_volumes: Vec<ReflectionVolumeItem>,
    /// Scene Reflections (Project Settings > Graphics, on unless turned off): shiny surfaces no
    /// Reflection Volume covers reflect one picture of the whole scene, drawn around a point among
    /// its shapes (see [`crate::reflections::ScenePlace`]); off, they reflect the sky.
    pub scene_reflections: bool,
    /// Pixels along each side of Scene Reflections' six pictures, one of
    /// [`crate::SCENE_REFLECTION_SIZES`]: larger is sharper in a mirror and takes more memory and
    /// time each time they are drawn.
    pub scene_reflection_size: u32,
    /// Object Reflections (Project Settings > Graphics, on unless turned off): the shiny shapes the
    /// camera sees best, outside Reflection Volumes, reflect a picture drawn from their own middle,
    /// which keeps how far away what it shows is, so a shape beside them shows at its own place and
    /// size (see [`crate::reflections`]); the rest reflect Scene Reflections.
    pub object_reflections: bool,
    /// Pixels along each side of each object's six pictures, one of
    /// [`crate::OBJECT_REFLECTION_SIZES`].
    pub object_reflection_size: u32,
    /// Changes whenever that picture must be drawn again: the scene was edited or opened, or
    /// `render.reflections.capture` asked.
    pub scene_version: u64,
    /// Flat Mirrors the camera sees, nearest it first, up to [`crate::mirrors::MAX_FLAT_MIRRORS`]:
    /// each draws the scene again, mirrored, for its shapes to reflect.
    pub mirrors: Vec<crate::mirrors::FlatMirrorItem>,
    /// Cameras that draw into a picture, up to [`crate::pictures::MAX_CAMERA_PICTURES`] in hierarchy
    /// order: each draws the scene again, before the frame, for what shows its picture.
    pub pictures: Vec<crate::pictures::PictureItem>,
    /// Cameras that would draw into a picture but are left out (past the limit, or a second camera
    /// for the same file), each said in a sentence for the console.
    pub pictures_left_out: Vec<String>,
    /// Only what lies on the front side of this plane is drawn (xyz its normal, w so that a point
    /// `p` on it has `normal · p + w = 0`, in the frame's space): a mirror's picture, cut off at
    /// the mirror. It is the camera's near plane, which must lie in front of the eye.
    pub clip_plane: Option<Vec4>,
    /// Particle systems the GPU moves and draws (see [`crate::particle_system`]).
    pub particle_systems: Vec<crate::particle_system::ParticleSystem>,
    /// Objects whose shapes never move, with their places in the world: the renderer draws them
    /// merged (see [`crate::merge`]).
    pub still: std::collections::HashMap<StableId, DMat4>,
    /// Leaves out the shapes hidden behind others (see [`crate::occlusion`]): Hide Covered Shapes in
    /// Project Settings > Graphics, on unless turned off.
    pub hide_covered: bool,
    /// Draws the sky (or the clear colour) behind the shapes; off, the background stays transparent
    /// (material previews over a panel) while the sky still lights and is reflected.
    pub background: bool,
    /// Fog colour (linear RGB) and density per world unit; density 0 is no fog.
    pub fog: (Vec3, f32),
    pub show_grid: bool,
    pub selected: Option<StableId>,
    /// How shadows are drawn.
    pub shadows: ShadowSettings,
    /// What post-processing makes of the drawn picture.
    pub post: crate::PostSettings,
    /// More selected objects, highlighted like `selected`.
    pub highlighted: Vec<StableId>,
    /// Seconds, for animated materials.
    pub time: f32,
    /// How the shapes are drawn (lit, unlit, as lines…); set with [`Frame::draw_as`].
    pub mode: crate::DrawMode,
}

impl Frame {
    /// This frame's scene seen by `camera` instead, showing `items`, as a picture drawn before it
    /// (a Flat Mirror's, a Camera Picture's, a Reflection Volume's face): the same light, sky and
    /// reflections, without the frame's mirrors and pictures, the editor's selection and grid,
    /// post-processing, or shapes left out as covered.
    pub(crate) fn seen_by(&self, camera: CameraView, items: Vec<DrawItem>) -> Frame {
        Frame {
            camera,
            items,
            lights: self.lights.clone(),
            ambient2d: self.ambient2d,
            lights2d: self.lights2d.clone(),
            shadow_edges2d: self.shadow_edges2d.clone(),
            shadow_opacity2d: self.shadow_opacity2d.clone(),
            ambient: self.ambient,
            ambient_ground: self.ambient_ground,
            clear_color: self.clear_color,
            sky: self.sky,
            sky_image: self.sky_image.clone(),
            baked_lights: self.baked_lights.clone(),
            reflection_volumes: self.reflection_volumes.clone(),
            scene_reflections: self.scene_reflections,
            scene_reflection_size: self.scene_reflection_size,
            object_reflections: self.object_reflections,
            object_reflection_size: self.object_reflection_size,
            scene_version: self.scene_version,
            mirrors: Vec::new(),
            pictures: Vec::new(),
            pictures_left_out: Vec::new(),
            clip_plane: None,
            particle_systems: self.particle_systems.clone(),
            still: self.still.clone(),
            hide_covered: false,
            background: true,
            fog: self.fog,
            show_grid: false,
            selected: None,
            shadows: self.shadows,
            post: crate::PostSettings::default(),
            highlighted: Vec::new(),
            time: self.time,
            mode: self.mode,
        }
    }

    /// Draws the frame in `mode`; a mode that shows plain values (all but the lit ones) leaves
    /// out post-processing.
    pub fn draw_as(&mut self, mode: crate::DrawMode) {
        self.mode = mode;
        if !mode.shows_effects() {
            self.post = crate::PostSettings::default();
            self.mirrors.clear();
        }
    }
}

/// Options for [`extract`].
#[derive(Clone, Debug)]
pub struct FrameOptions {
    pub show_grid: bool,
    pub selected: Option<StableId>,
    /// Seconds, for animated materials.
    pub time: f32,
    /// How shadows are drawn (Project Settings > Graphics).
    pub shadows: ShadowSettings,
    /// Which post-processing applies.
    pub effects: Effects,
    /// Objects left out of the picture with everything under them: their shapes, lights, decals
    /// and the rest (the Scene view's Hidden in Scene View; empty everywhere else).
    pub hidden: BTreeSet<StableId>,
}

impl FrameOptions {
    /// The plain picture of the scene at time 0: no grid or selection, the default shadows and
    /// every effect allowed. Literals name what differs and take the rest from here.
    pub const DEFAULT: FrameOptions =
        FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: ShadowSettings::DEFAULT, effects: Effects::DEFAULT, hidden: BTreeSet::new() };

    /// True when `id` or an object above it is one of [`FrameOptions::hidden`].
    pub fn hides(&self, scene: &Scene, id: StableId) -> bool {
        is_hidden(scene, &self.hidden, id)
    }
}

/// True when `id` or an object above it is in `hidden`.
pub fn is_hidden(scene: &Scene, hidden: &BTreeSet<StableId>, id: StableId) -> bool {
    if hidden.is_empty() {
        return false;
    }
    let mut at = Some(id);
    while let Some(object) = at {
        if hidden.contains(&object) {
            return true;
        }
        at = scene.parent(object);
    }
    false
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Which post-processing a view shows: whether at all, which effects the project allows, and the
/// camera object whose own asset comes before the scene's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    /// Off, the plain picture (the Scene view's switch).
    pub show: bool,
    pub allowed: EffectsAllowed,
    pub camera: Option<StableId>,
}

impl Effects {
    pub const DEFAULT: Effects = Effects { show: true, allowed: EffectsAllowed::ALL, camera: None };
}

/// The effects a project lets its scenes use (Project Settings > Graphics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectsAllowed {
    pub tone_mapping: bool,
    pub bloom: bool,
    pub color: bool,
    pub vignette: bool,
    pub depth_fog: bool,
    pub occlusion: bool,
    pub antialiasing: bool,
    pub reflections: bool,
}

impl EffectsAllowed {
    pub const ALL: EffectsAllowed = EffectsAllowed {
        tone_mapping: true,
        bloom: true,
        color: true,
        vignette: true,
        depth_fog: true,
        occlusion: true,
        antialiasing: true,
        reflections: true,
    };
}

/// Where the vertices of object `id`'s `model` go: as `assets` says the object is posed, else as
/// its Model Animation poses it at `time` seconds, else at rest. `None` for a model without a
/// skeleton.
fn skin_of(scene: &Scene, id: StableId, model: &MeshData, time: f32, assets: &mut dyn AssetSource) -> Option<Arc<Skin>> {
    let skeleton = model.skeleton.as_ref()?;
    let world = model_pose(scene, id, skeleton, time, assets);
    Some(Arc::new(skin_for(skeleton, &world)))
}

/// Where object `id`'s model's nodes are now (their matrices in the model, before the import scale
/// and axes): as `assets` says the object is posed, else as its Model Animation poses it at `time`
/// seconds, else at rest.
fn model_pose(scene: &Scene, id: StableId, skeleton: &bayleaf_assets::skeleton::Skeleton, time: f32, assets: &mut dyn AssetSource) -> Vec<Mat4> {
    match assets.pose(id).filter(|w| w.len() == skeleton.nodes.len()) {
        Some(world) => world.as_ref().clone(),
        None => {
            let animation = scene.get::<bayleaf_scene::components::ModelAnimation>(id).filter(|a| a.playing);
            let index = animation.and_then(|a| skeleton.animation(&a.animation));
            let at = animation.map_or(0.0, |a| skeleton.clip_time(index, time * a.speed, a.looping));
            skeleton.pose(index, at)
        }
    }
}

/// Object `id`'s `model` with its morphs mixed: by what animates it (see [`model_pose`]), with the
/// Mesh's own weights written over them by name. A model without morphs, or with every weight 0,
/// is drawn as it is.
fn with_morphs(scene: &Scene, id: StableId, mesh: &Mesh, model: Arc<MeshData>, time: f32, assets: &mut dyn AssetSource) -> Arc<MeshData> {
    if model.morphs.is_empty() {
        return model;
    }
    let animated = match assets.morph_weights(id) {
        Some(weights) => Some(weights.as_ref().clone()),
        None => model.skeleton.as_ref().and_then(|skeleton| {
            let animation = scene.get::<bayleaf_scene::components::ModelAnimation>(id).filter(|a| a.playing)?;
            let index = skeleton.animation(&animation.animation)?;
            Some(skeleton.sampled(index, skeleton.clip_time(Some(index), time * animation.speed, animation.looping)).weights)
        }),
    };
    let weights = bayleaf_assets::morph::weights(&model, animated.as_deref(), &mesh.morphs);
    if weights.iter().all(|w| *w == 0.0) {
        return model;
    }
    assets.morphed(&model, id, &weights)
}

/// A number that tells objects apart, for the meshes made for each.
fn object_key(object: StableId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    object.hash(&mut hasher);
    hasher.finish()
}

/// The skeleton of object `id`'s model, when it has one.
fn skeleton_of(scene: &Scene, id: StableId, assets: &mut dyn AssetSource) -> Option<Arc<bayleaf_assets::skeleton::Skeleton>> {
    let mesh = scene.get::<Mesh>(id)?;
    if mesh.model.is_empty() {
        return None;
    }
    assets.model_node(&mesh.model, &mesh.node)?.skeleton.clone()
}

/// The matrix of the joint named `joint` of object `id`'s model in the object's own space (with the
/// import scale and axes), as the model stands now (see [`model_pose`]).
pub fn joint_matrix(scene: &Scene, id: StableId, joint: &str, time: f32, assets: &mut dyn AssetSource) -> Option<Mat4> {
    let skeleton = skeleton_of(scene, id, assets)?;
    let node = skeleton.node_named(joint)?;
    let world = model_pose(scene, id, &skeleton, time, assets);
    Some(skeleton.root * *world.get(node)?)
}

/// Lines from each joint of object `id`'s model to its parent joint, in the object's own space, as
/// the model stands now: what the scene view draws of a skeleton. `None` for an object whose model
/// has no skeleton.
pub fn skeleton_lines(scene: &Scene, id: StableId, time: f32, assets: &mut dyn AssetSource) -> Option<Vec<(Vec3, Vec3)>> {
    let skeleton = skeleton_of(scene, id, assets)?;
    let world = model_pose(scene, id, &skeleton, time, assets);
    let at = |node: usize| world.get(node).map(|m| (skeleton.root * *m).w_axis.truncate());
    let lines: Vec<(Vec3, Vec3)> = skeleton.nodes.iter().enumerate().filter_map(|(i, n)| Some((at(n.parent?)?, at(i)?))).collect();
    (!lines.is_empty()).then_some(lines)
}

/// Every drawn object's world matrix in hierarchy order, as [`Scene::shown_world_matrices`] gives
/// them (without what is switched off, or turned off by a cutscene), with each object that follows a joint (Follow Joint) and the objects under it placed on that joint of
/// its parent's model as the model stands now.
pub fn followed_worlds(scene: &Scene, time: f32, assets: &mut dyn AssetSource) -> Vec<(StableId, DMat4)> {
    let worlds = scene.shown_world_matrices();
    if !worlds.iter().any(|(id, _)| scene.get::<FollowJoint>(*id).is_some()) {
        return worlds;
    }
    let mut placed: std::collections::HashMap<StableId, DMat4> = std::collections::HashMap::with_capacity(worlds.len());
    let mut out = Vec::with_capacity(worlds.len());
    for (id, world) in worlds {
        let parent = scene.parent(id);
        let local = scene.get::<Transform>(id).map_or(DMat4::IDENTITY, Transform::matrix);
        let mut new = match parent.and_then(|p| placed.get(&p)) {
            Some(parent_world) => *parent_world * local,
            None => world,
        };
        if let (Some(follow), Some(p)) = (scene.get::<FollowJoint>(id), parent)
            && let Some(parent_world) = placed.get(&p).copied()
            && let Some(joint) = joint_matrix(scene, p, &follow.joint, time, assets)
        {
            new = parent_world * joint.as_dmat4() * local;
        }
        placed.insert(id, new);
        out.push((id, new));
    }
    out
}

/// The skin of `skeleton` with its nodes at `world` (from [`bayleaf_assets::skeleton::Skeleton::world`]).
pub fn skin_for(skeleton: &bayleaf_assets::skeleton::Skeleton, world: &[Mat4]) -> Skin {
    let matrices = skeleton.skin_matrices(world);
    let (min, max) = skeleton.skinned_bounds(&matrices).unwrap_or((Vec3::ZERO, Vec3::ZERO));
    Skin { matrices, min, max }
}

/// What a post-processing asset asks for, as far as `allowed` lets it; its lookup image is for the
/// caller to load (see [`lookup_image`]).
pub fn post_settings(post: &bayleaf_scene::post::PostProcessing, allowed: &EffectsAllowed) -> crate::PostSettings {
    let mut s = crate::PostSettings::default();
    if post.tone_mapping.enabled && allowed.tone_mapping {
        s.tone_mapping = true;
        s.exposure = post.tone_mapping.exposure;
    }
    if post.bloom.enabled && allowed.bloom {
        s.bloom = post.bloom.strength;
        s.bloom_threshold = post.bloom.threshold;
    }
    if post.color.enabled && allowed.color {
        s.contrast = post.color.contrast;
        s.saturation = post.color.saturation;
        s.lookup_strength = post.color.lookup_strength;
    }
    if post.vignette.enabled && allowed.vignette {
        s.vignette = post.vignette.strength;
        s.vignette_smoothness = post.vignette.smoothness;
    }
    if post.depth_fog.enabled && allowed.depth_fog {
        s.fog = Some((post.depth_fog.color, post.depth_fog.start, post.depth_fog.end));
    }
    if post.occlusion.enabled && allowed.occlusion {
        s.occlusion = post.occlusion.strength;
        s.occlusion_radius = post.occlusion.radius;
    }
    if post.reflections.enabled && allowed.reflections {
        s.reflections = post.reflections.intensity;
        s.reflection_distance = post.reflections.max_distance;
        s.reflection_steps = post.reflections.steps;
    }
    s.antialiasing = if allowed.antialiasing { post.antialiasing } else { bayleaf_scene::post::Antialiasing::Off };
    s
}

/// The post-processing a frame gets: the camera's own asset, else the scene's, with the Effects
/// Areas the eye (`eye`, in the world) is in or near blended over it, as the options allow.
fn frame_post(scene: &Scene, options: &FrameOptions, assets: &mut dyn AssetSource, eye: DVec3) -> crate::PostSettings {
    if !options.effects.show {
        return crate::PostSettings::default();
    }
    let settings_of = |path: &str, assets: &mut dyn AssetSource| {
        assets.post(path).map(|post| {
            let mut settings = post_settings(&post, &options.effects.allowed);
            if post.color.enabled && options.effects.allowed.color {
                settings.lookup = lookup_image(&post, assets);
            }
            settings
        })
    };
    let camera = options.effects.camera.and_then(|id| scene.get::<Camera>(id)).map(|c| c.post_processing.clone()).filter(|p| !p.is_empty());
    let path = camera.or_else(|| Some(scene.settings().post_processing.clone()).filter(|p| !p.is_empty()));
    let mut post = path.and_then(|p| settings_of(&p, assets)).unwrap_or_default();
    let mut areas: Vec<(i32, f32, String)> = scene
        .active_world_matrices()
        .into_iter()
        .filter_map(|(id, world)| {
            let area = scene.get::<bayleaf_scene::components::EffectsArea>(id).filter(|a| !a.post_processing.is_empty())?;
            let weight = area.strength * area_reach(area, world, eye);
            (weight > 0.0).then(|| (area.priority, weight, area.post_processing.clone()))
        })
        .collect();
    // Lowest priority first, so the highest blends last; equal ones in hierarchy order.
    areas.sort_by_key(|(priority, _, _)| *priority);
    for (_, weight, path) in areas {
        if let Some(over) = settings_of(&path, assets) {
            post = post.blend(&over, weight);
        }
    }
    with_keys(post, scene.post_keys(), &options.effects.allowed)
}

/// `post` with what a cutscene's post-processing tracks set over it, as far as `allowed` lets.
fn with_keys(mut post: crate::PostSettings, keys: bayleaf_scene::post::PostKeys, allowed: &EffectsAllowed) -> crate::PostSettings {
    if let Some(exposure) = keys.exposure.filter(|_| allowed.tone_mapping) {
        post.exposure = exposure;
    }
    if let Some(bloom) = keys.bloom.filter(|_| allowed.bloom) {
        if post.bloom <= 0.0 {
            // Bloom that was off glows from the asset's usual threshold.
            post.bloom_threshold = bayleaf_scene::post::Bloom::default().threshold;
        }
        post.bloom = bloom;
    }
    if allowed.color {
        post.contrast = keys.contrast.unwrap_or(post.contrast);
        post.saturation = keys.saturation.unwrap_or(post.saturation);
    }
    if let Some(vignette) = keys.vignette.filter(|_| allowed.vignette) {
        if post.vignette <= 0.0 {
            post.vignette_smoothness = bayleaf_scene::post::Vignette::default().smoothness;
        }
        post.vignette = vignette;
    }
    post
}

/// How much of an Effects Area reaches the eye: 1 inside its box, falling to 0 at Fade Distance
/// outside it (world units, as the object's scale sizes the box), 0 beyond.
fn area_reach(area: &bayleaf_scene::components::EffectsArea, world: DMat4, eye: DVec3) -> f32 {
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    let half = DVec3::from(area.size.map(f64::from)) * scale.abs() * 0.5;
    let local = rotation.inverse() * (eye - translation);
    let outside = (local.abs() - half).max(DVec3::ZERO).length();
    if !outside.is_finite() {
        return 0.0;
    }
    if outside <= 0.0 {
        return 1.0;
    }
    let fade = f64::from(area.fade_distance);
    if fade <= 0.0 { 0.0 } else { (1.0 - outside / fade).max(0.0) as f32 }
}

/// The colour lookup image a post-processing asset names, when it loads and is one (N squares of
/// N by N side by side).
pub fn lookup_image(post: &bayleaf_scene::post::PostProcessing, assets: &mut dyn AssetSource) -> Option<Arc<Image>> {
    if post.color.lookup.is_empty() {
        return None;
    }
    assets.image(&post.color.lookup).filter(|i| bayleaf_scene::post::is_lookup_size(i.width, i.height))
}

/// How shadows are drawn: the same for every scene of a project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    /// Texels per side of each shadow map: 512, 1024, 2048 or 4096.
    pub resolution: u32,
    /// How many maps a sun's shadow is split into by distance from the camera in a large scene, 1 to 4.
    pub cascades: u32,
    /// How far from the camera a sun's cascades reach, in world units; 0 for the whole scene.
    pub reach: f32,
    /// How many lights cast shadows at once, 1 to 4 (sun-like lights first, then the nearest).
    pub lights: u32,
}

impl ShadowSettings {
    pub const DEFAULT: ShadowSettings = ShadowSettings { resolution: 2048, cascades: 3, reach: 0.0, lights: 1 };

    /// The same settings within the ranges the renderer takes.
    pub fn clamped(self) -> ShadowSettings {
        ShadowSettings {
            resolution: self.resolution.clamp(256, 4096).next_power_of_two().min(4096),
            cascades: self.cascades.clamp(1, 4),
            reach: if self.reach.is_finite() { self.reach.max(0.0) } else { 0.0 },
            lights: self.lights.clamp(1, 4),
        }
    }
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Light used when the scene has none, so a new scene is not black.
const FALLBACK_LIGHT: LightItem = LightItem::directional(Vec3::new(-0.4, -1.0, -0.6), Vec3::new(2.8, 2.8, 2.8), false);

/// Items of still objects that a light map of `areas` holds draw with it: their mesh copied with
/// their places in the map as its second texture coordinates, and the area's place in their look.
/// A mesh that changed since the bake (its vertices are not as many) keeps the light of the points.
fn light_mapped(items: &mut [DrawItem], still: &std::collections::HashMap<StableId, DMat4>, areas: &[BakedLightItem], assets: &mut dyn AssetSource) {
    let mut by_object: std::collections::HashMap<StableId, (u8, usize, &Arc<bayleaf_scene::baked::BakedLight>)> = std::collections::HashMap::new();
    for (layer, area) in areas.iter().enumerate() {
        let Some(map) = &area.baked.light_map else { continue };
        for (index, shape) in map.objects.iter().enumerate() {
            by_object.entry(shape.object).or_insert((layer as u8, index, &area.baked));
        }
    }
    if by_object.is_empty() {
        return;
    }
    for item in items.iter_mut() {
        if !still.contains_key(&item.object) || !crate::light_map::mappable(item) {
            continue;
        }
        let Some(&(layer, index, area)) = by_object.get(&item.object) else { continue };
        let mesh = crate::light_map::mesh_of(item);
        let fits = area.light_map.as_ref().and_then(|m| m.objects.get(index)).is_some_and(|shape| shape.vertices as usize == mesh.positions.len());
        if !fits {
            continue;
        }
        if let Some(copy) = assets.light_mapped(&mesh, item.object, area, index) {
            item.mesh = Some(copy);
            item.look.light_map = Some(layer);
        }
    }
}

/// The [`MAX_BAKED_AREAS`] of `areas` nearest `eye` (in the frame's space), nearest first: by how
/// far the eye is from each box, 0 inside it.
pub(crate) fn nearest_baked(mut areas: Vec<BakedLightItem>, eye: Vec3) -> Vec<BakedLightItem> {
    let away = |area: &BakedLightItem| {
        let to_frame = area.to_box.inverse();
        let inside = area.to_box.transform_point3(eye).clamp(Vec3::ZERO, Vec3::ONE);
        let distance = to_frame.transform_point3(inside).distance(eye);
        if distance.is_finite() { distance } else { f32::MAX }
    };
    areas.sort_by(|a, b| away(a).total_cmp(&away(b)));
    areas.truncate(MAX_BAKED_AREAS);
    areas
}

/// The light baked for the Baked Light Area on `id`, placed by `world`, when it has a file that reads.
fn baked_light_of(scene: &Scene, id: StableId, world: Mat4, assets: &mut dyn AssetSource) -> Option<BakedLightItem> {
    let area = scene.get::<BakedLightArea>(id).filter(|a| !a.baked.is_empty())?;
    let baked = assets.baked_light(&area.baked)?;
    let to_frame = crate::bake::box_to(world, area.size);
    (to_frame.determinant().abs() > f32::EPSILON).then(|| BakedLightItem { to_box: to_frame.inverse(), baked })
}

/// `model`, or the simpler level of it (see [`bayleaf_assets::detail`]) its share of the screen's
/// height calls for, placed by `world` (relative to `camera`).
pub fn at_detail(model: Arc<MeshData>, world: Mat4, camera: &CameraView) -> Arc<MeshData> {
    at_detail_fading(model, world, camera).0
}

/// Like [`at_detail`], with the fuller level it is switching from while that fades out (see
/// [`bayleaf_assets::detail::fading`]) and how far the switch has come.
pub fn at_detail_fading(model: Arc<MeshData>, world: Mat4, camera: &CameraView) -> (Arc<MeshData>, Option<(Arc<MeshData>, f32)>) {
    if model.levels.is_empty() {
        return (model, None);
    }
    let (lo, hi) = (Vec3::from(model.min), Vec3::from(model.max));
    let scale = world.x_axis.truncate().length().max(world.y_axis.truncate().length()).max(world.z_axis.truncate().length());
    let radius = (hi - lo).length() * 0.5 * scale;
    let focal = camera.proj.y_axis.y.abs();
    // Through a lens it shrinks with distance; seen straight on (orthographic) it does not.
    let size =
        if camera.proj.w_axis.w == 0.0 { radius * focal / world.transform_point3((lo + hi) * 0.5).distance(camera.position).max(1e-4) } else { radius * focal };
    let count = model.levels.len() + 1;
    let level = bayleaf_assets::detail::level_for(size, model.detail_size, count);
    let at = |level: usize| if level == 0 { Arc::clone(&model) } else { Arc::clone(&model.levels[level - 1]) };
    let leaving = bayleaf_assets::detail::fading(size, model.detail_size, count).map(|done| (at(level - 1), done));
    (at(level), leaving)
}

/// An item's [`DrawItem::fade`] while its level of detail fades in, `done` of the way, as the
/// fuller level it replaces fades out: each keeps the pixels the other leaves out.
pub fn detail_fade(done: f32, coming: bool) -> [f32; 2] {
    [done, if coming { -2.0 } else { -1.0 }]
}

/// A level of detail to draw (no model for a basic shape), with its [`DrawItem::fade`].
type DetailLevel = (Option<Arc<MeshData>>, Option<[f32; 2]>);

/// The levels of detail of `model` to draw, placed by `world`, each with its [`DrawItem::fade`]:
/// the one `camera` sees it at, and just past a switch the fuller one fading out.
fn detail_levels(model: Option<Arc<MeshData>>, world: Mat4, camera: &CameraView) -> Vec<DetailLevel> {
    let Some(model) = model else { return vec![(None, None)] };
    match at_detail_fading(model, world, camera) {
        (model, None) => vec![(Some(model), None)],
        (model, Some((fuller, done))) => vec![(Some(model), Some(detail_fade(done, true))), (Some(fuller), Some(detail_fade(done, false)))],
    }
}

/// Smooth or flat as `mesh` asks: `model`, or the shape standing in for it, with its normals made
/// again; as made, `model` itself.
fn shaded_as(mesh: &Mesh, model: Option<Arc<MeshData>>, assets: &mut dyn AssetSource) -> Option<Arc<MeshData>> {
    let normals = match mesh.shading {
        Shading::AsMade => return model,
        Shading::Smooth => Normals::Smooth,
        Shading::Flat => Normals::Flat,
    };
    let made = model.unwrap_or_else(|| crate::mesh::shape_mesh(mesh.stand_in()));
    Some(assets.shaded(&made, normals))
}

/// Collects the draw items and lights of `scene` as seen by `camera`, without the files it names.
pub fn extract(scene: &Scene, camera: CameraView, options: FrameOptions) -> Frame {
    extract_with(scene, camera, options, &mut NoAssets)
}

/// Adds a mesh's item to `items`: a model's own materials tint the mesh colour and set metallic
/// and roughness, unless a material graph is chosen; a model with several draws one item per part.
pub fn push_parts(items: &mut Vec<DrawItem>, mut item: DrawItem, model: Option<&Arc<bayleaf_assets::MeshData>>) {
    match model.filter(|_| item.material.is_none()) {
        Some(model) if model.parts.len() > 1 => {
            for part in &model.parts {
                let mut piece = item.clone();
                piece.part = Some((part.first, part.count));
                if let Some(own) = &part.material {
                    apply_model_material(&mut piece, own);
                }
                items.push(piece);
            }
        }
        Some(model) => {
            if let Some(own) = &model.material {
                apply_model_material(&mut item, own);
            }
            items.push(item);
        }
        None => items.push(item),
    }
}

/// Adds a mesh's item drawn with a material whose image properties take the model's maps: one item
/// for each part of a model with several, each with the images `images` gives for that part's own
/// material (`None` when the part has none).
fn push_model_parts(
    items: &mut Vec<DrawItem>,
    mut item: DrawItem,
    model: &Arc<bayleaf_assets::MeshData>,
    mut images: impl FnMut(Option<&bayleaf_assets::ModelMaterial>) -> (Vec<Option<Arc<Image>>>, u8),
) {
    // Each part's maps read the texture coordinates its own material gives them.
    let mut with = |piece: &mut DrawItem, own: Option<&bayleaf_assets::ModelMaterial>| {
        let (textures, model_uvs) = images(own);
        piece.textures = textures;
        piece.look.model_uvs = model_uvs;
        if let Some(t) = own.and_then(|own| own.uv_transform).filter(|_| model_uvs & 0b0101_0101 != 0) {
            piece.uv_rect = [t.offset[0], t.offset[1], t.scale[0], t.scale[1]];
            piece.look.uv_rotation = t.rotation;
        }
    };
    if model.parts.len() > 1 {
        for part in &model.parts {
            let mut piece = item.clone();
            piece.part = Some((part.first, part.count));
            with(&mut piece, part.material.as_ref());
            items.push(piece);
        }
    } else {
        with(&mut item, model.material.as_ref());
        items.push(item);
    }
}

/// A material's images by texture slot for one object: its Image nodes' files, and for each image
/// property the object's own image (`values`), else the map of the model's own material (`own`,
/// for a property that takes it from the model; `Some(None)` for a part without one), else its
/// default, else a neutral image (white; a flat normal or black for a model's normal or emission
/// map).
pub fn material_images(
    material: &CompiledMaterial,
    values: &crate::material::PropertyValues,
    own: Option<Option<&bayleaf_assets::ModelMaterial>>,
    assets: &mut dyn AssetSource,
) -> Vec<Option<Arc<Image>>> {
    material_images_from(material, values, own, &mut |path| assets.image(path))
}

/// [`material_images`] with the images read by `image` (a path as the material names it).
pub fn material_images_from(
    material: &CompiledMaterial,
    values: &crate::material::PropertyValues,
    own: Option<Option<&bayleaf_assets::ModelMaterial>>,
    image: &mut dyn FnMut(&str) -> Option<Arc<Image>>,
) -> Vec<Option<Arc<Image>>> {
    let mut images: Vec<Option<Arc<Image>>> = material.textures.iter().map(|path| if path.is_empty() { None } else { image(path) }).collect();
    for property in material.properties.iter().filter(|p| p.ty == bayleaf_graph::VariableType::Image && !p.textures.is_empty()) {
        let neutral = || neutral_image(property.from_model);
        let default = || property.default.as_str().map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned);
        let chosen = match values.get(&property.name).filter(|v| property.ty.fits(v)).and_then(|v| v.as_str()) {
            Some(path) if path.trim().is_empty() => neutral(),
            Some(path) => image(path.trim()),
            None => match (property.from_model.filter(|_| !property.chosen), own) {
                (Some(map), Some(own)) => match own.and_then(|own| model_map(own, map)) {
                    Some(found) => Some(found),
                    None => default().map_or_else(neutral, |path| image(&path)),
                },
                _ => default().map_or_else(neutral, |path| image(&path)),
            },
        };
        for slot in &property.textures {
            if let Some(image) = images.get_mut(*slot) {
                image.clone_from(&chosen);
            }
        }
    }
    images
}

/// How `material`'s texture slots read the texture coordinates of the model's own material `own`
/// where they show its maps ([`Look::model_uvs`]): the set each map reads and whether the model's
/// texture transform moves it, as the model's own material reads them. A slot showing the
/// object's own image, the variant's or the default keeps its own coordinates.
pub fn model_uvs(material: &CompiledMaterial, values: &crate::material::PropertyValues, own: Option<&bayleaf_assets::ModelMaterial>) -> u8 {
    let Some(own) = own else { return 0 };
    let mut bits = 0u8;
    for property in material.properties.iter().filter(|p| p.ty == bayleaf_graph::VariableType::Image && !p.chosen) {
        let Some(map) = property.from_model else { continue };
        if values.get(&property.name).is_some_and(|v| property.ty.fits(v)) || model_map(own, map).is_none() {
            continue;
        }
        let second = (own.second_uvs >> map_slot(map)) & 1 == 1;
        let moved = own.uv_transform.is_some_and(|t| (t.set == 1) == second);
        let state = u8::from(second) << 1 | u8::from(moved);
        for slot in property.textures.iter().filter(|slot| **slot < crate::material::MAX_TEXTURES) {
            bits |= state << (slot * 2);
        }
    }
    bits
}

/// The place of a map among a model material's images ([`bayleaf_assets::ModelMaterial::IMAGE_ORDER`]).
fn map_slot(map: bayleaf_graph::ModelMap) -> u8 {
    use bayleaf_graph::ModelMap;
    match map {
        ModelMap::BaseColor => 0,
        ModelMap::MetallicRoughness => 1,
        ModelMap::Normal => 2,
        ModelMap::Emission => 4,
    }
}

/// The map of kind `map` a model's own material has.
fn model_map(own: &bayleaf_assets::ModelMaterial, map: bayleaf_graph::ModelMap) -> Option<Arc<Image>> {
    use bayleaf_graph::ModelMap;
    match map {
        ModelMap::BaseColor => own.image.clone(),
        ModelMap::Normal => own.normal.clone(),
        ModelMap::MetallicRoughness => own.metal_roughness.clone(),
        ModelMap::Emission => own.emissive_image.clone(),
    }
}

/// What an image property reads where it has no image: white (`None`), or for a model's normal map
/// a flat normal and for its emission black, so a model without that map looks as without it.
fn neutral_image(map: Option<bayleaf_graph::ModelMap>) -> Option<Arc<Image>> {
    static FLAT: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
    static BLACK: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
    let one = |id: u64, rgba: [u8; 4], data: bool| Arc::new(Image { mipmaps: false, data, ..Image::new(id, 1, 1, rgba.to_vec()) });
    match map {
        // The renderer's own flat normal (image id 2; ids from files are odd).
        Some(bayleaf_graph::ModelMap::Normal) => Some(FLAT.get_or_init(|| one(2, [128, 128, 255, 255], true)).clone()),
        Some(bayleaf_graph::ModelMap::Emission) => Some(BLACK.get_or_init(|| one(NEUTRAL_BLACK, [0, 0, 0, 255], false)).clone()),
        _ => None,
    }
}

/// The image id of the one black pixel neutral emission reads (even: no file's).
const NEUTRAL_BLACK: u64 = 0x4E55_5452_414C_0004;

/// Whether a mesh's shapes draw merged ([`Frame::still`]): a still one, unless it changes with
/// distance (levels of detail) or is posed (morphs, a skeleton).
fn merges(mesh: &Mesh, model: Option<&Arc<bayleaf_assets::MeshData>>) -> bool {
    mesh.still && model.is_none_or(|m| m.levels.is_empty() && m.skeleton.is_none() && m.morphs.is_empty())
}

/// A mesh's material, with the mesh's own values of its numbers, vectors and colours: the same
/// shader reading other values.
fn mesh_material(mesh: &Mesh, assets: &mut dyn AssetSource) -> Option<Arc<CompiledMaterial>> {
    let material = if mesh.material.is_empty() { None } else { assets.material(&mesh.material) };
    material.map(|m| match m.object_values(&mesh.material_values) {
        Some(values) => assets.with_values(&m, values),
        None => m,
    })
}

/// Adds a mesh's `item` as its model's parts; where the material's image properties take the
/// model's maps, each part draws with its own.
fn push_mesh_parts(items: &mut Vec<DrawItem>, item: DrawItem, mesh: &Mesh, assets: &mut dyn AssetSource) {
    let (material, model) = (item.material.clone(), item.mesh.clone());
    match (&material, &model) {
        (Some(m), Some(made)) if m.from_model() => {
            push_model_parts(items, item, made, |own| (material_images(m, &mesh.material_values, Some(own), assets), model_uvs(m, &mesh.material_values, own)));
        }
        _ => push_parts(items, item, model.as_ref()),
    }
}

/// Like [`extract`], with `assets` giving the materials, images and models the scene names.
pub fn extract_with(scene: &Scene, camera: CameraView, options: FrameOptions, assets: &mut dyn AssetSource) -> Frame {
    let mut items = Vec::new();
    let mut lights = Vec::new();
    let (mut ambient2d, mut lights2d): (Option<Vec3>, Vec<Light2dItem>) = (None, Vec::new());
    // Shadow casters' edges, each with how much light it stops.
    let mut edges2d: Vec<([Vec2; 2], f32)> = Vec::new();
    // The scene's lighting asset (or what the game made of it while it plays), else (in scenes not
    // yet moved to one) its first Environment.
    let lighting = assets.lighting_now().or_else(|| Some(scene.settings().lighting.as_str()).filter(|p| !p.is_empty()).and_then(|path| assets.lighting(path)));
    let mut environment: Option<Environment> = lighting.as_ref().map(|l| l.environment());
    let mut has_sun = false;
    let mut baked_lights = Vec::new();
    let mut reflection_volumes = Vec::new();
    // Decals are laid once every shape is known, by where the shapes are in the world.
    let mut decals = Vec::new();
    let mut mesh_worlds = std::collections::HashMap::new();
    let mut still = std::collections::HashMap::new();
    // Cameras that draw into pictures, in hierarchy order.
    let mut picture_cameras = Vec::new();
    // What is switched off, or a cutscene turned off, is not drawn; nor what the view hides.
    for (id, scene_world) in followed_worlds(scene, options.time, assets) {
        if options.hides(scene, id) {
            continue;
        }
        let world = camera.relative(scene_world);
        if let Some(decal) = scene.get::<Decal>(id) {
            decals.push(crate::decal::Placed { id, world: scene_world, decal });
        }
        // Baked Light Areas with their light baked light what is inside them.
        if let Some(baked) = baked_light_of(scene, id, world, assets) {
            baked_lights.push(baked);
        }
        if let Some(volume) = reflection_volume_of(scene, id, scene_world, world) {
            reflection_volumes.push(volume);
        }
        if environment.is_none() {
            environment = scene.get::<Environment>(id).cloned();
        }
        has_sun |= scene.get::<DirectionalLight>(id).is_some();
        picture_cameras.extend(crate::pictures::Candidate::of(scene, id, scene_world));
        if let Some(mesh) = scene.get::<Mesh>(id) {
            mesh_worlds.insert(id, scene_world);
            let material = mesh_material(mesh, assets);
            let model = if mesh.model.is_empty() { None } else { assets.model_node(&mesh.model, &mesh.node) };
            if merges(mesh, model.as_ref()) {
                still.insert(id, scene_world);
            }
            // Far away, a simpler level of the model; just past a switch, the fuller one too, the
            // two dithered so each shows where the other does not.
            let textures: Vec<_> = material.as_ref().map(|m| material_images(m, &mesh.material_values, None, assets)).unwrap_or_default();
            for (model, fade) in detail_levels(model, world, &camera) {
                let model = shaded_as(mesh, model, assets);
                let model = model.map(|model| with_morphs(scene, id, mesh, model, options.time, assets));
                let skin = model.as_ref().and_then(|model| skin_of(scene, id, model, options.time, assets));
                let item = DrawItem {
                    object: id,
                    shape: mesh.stand_in(),
                    model: world,
                    color: Vec4::from(mesh.color),
                    metallic: mesh.metallic,
                    roughness: mesh.roughness,
                    unlit: false,
                    textures: textures.clone(),
                    material: material.clone(),
                    mesh: model.clone(),
                    part: None,
                    additive: false,
                    look: Look::PLAIN,
                    uv_rect: WHOLE_IMAGE,
                    skin,
                    sprite: None,
                    fade,
                    text: None,
                };
                push_mesh_parts(&mut items, item, mesh, assets);
            }
        }
        given_items(id, world, assets, &mut items);
        if let Some(sprite) = scene.get::<Sprite>(id) {
            let model = world * Mat4::from_scale(Vec3::new(sprite.size[0], sprite.size[1], 1.0));
            // A Sprite Animation shows a frame of its sheet in place of the sprite's image.
            let frame = scene.get::<SpriteAnimation>(id).filter(|a| !a.sheet.is_empty()).and_then(|animation| {
                let sheet = assets.tile_set(&animation.sheet)?;
                let clips = animation.clips_with(&sheet.clips);
                let tile = assets.sprite_frame(id).or_else(|| animation.frame_in(clips, options.time))?;
                let image = assets.image(&sheet.image)?;
                let uv = sheet.uv_rect(tile)?;
                // The sheet's own normal map, else the sprite's.
                let normal = if sheet.normal.is_empty() { None } else { assets.image(&sheet.normal) };
                Some((image, normal, uv, sheet.pivot))
            });
            let own_normal = |assets: &mut dyn AssetSource| if sprite.normal.is_empty() { None } else { assets.image(&sprite.normal) };
            let (textures, uv_rect, pivot) = match frame {
                Some((image, normal, uv, pivot)) => (sprite_textures(Some(image), normal.or_else(|| own_normal(assets))), uv, pivot),
                None => {
                    let image = if sprite.image.is_empty() { None } else { assets.image(&sprite.image) };
                    let uv = image.as_ref().map_or(WHOLE_IMAGE, |i| sprite.region.uv_rect(i.width, i.height));
                    (sprite_textures(image, own_normal(assets)), uv, [0.5, 0.5])
                }
            };
            let (material, textures) = sprite_material(sprite, textures, assets);
            // A sheet's pivot stands on the object: the quad moves so that point of it is there.
            let shift = Vec3::new(0.5 - pivot[0], 0.5 - pivot[1], 0.0);
            let model = model * Mat4::from_translation(shift);
            items.push(DrawItem {
                object: id,
                shape: Shape::Quad,
                model,
                color: Vec4::from(sprite.color),
                metallic: 0.0,
                roughness: 1.0,
                unlit: true,
                material,
                mesh: None,
                textures,
                part: None,
                additive: false,
                look: Look::PLAIN,
                uv_rect,
                skin: None,
                sprite: Some(SpriteOrder {
                    layer: sprite.layer,
                    order: sprite.order,
                    overlay: sprite.overlay,
                    tile_order: [0, 0],
                    slices: sprite.slices.cut().then_some(sprite.slices),
                }),
                fade: None,
                text: None,
            });
        }
        crate::text::label_items(scene, id, world, &camera, assets, &mut items);
        if let Some(map) = scene.get::<TileMap>(id) {
            tile_items(id, map, world, options.time, assets, &mut items);
        }
        if scene.get::<bayleaf_scene::terrain::Terrain>(id).is_some()
            || scene.get::<bayleaf_scene::terrain::Scatter>(id).is_some()
            || scene.get::<bayleaf_scene::spline::SpreadAlongSpline>(id).is_some()
            || scene.get::<bayleaf_scene::spline::BendAlongSpline>(id).is_some()
        {
            assets.module_items(scene, id, world, &camera, &mut items);
        }
        let direction = world.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Y);
        let position = world.w_axis.truncate();
        if let Some(light) = scene.get::<DirectionalLight>(id) {
            lights.push(LightItem::directional(direction, Vec3::from(light.color) * light.intensity, light.shadows));
        }
        if let Some(light) = scene.get::<PointLight>(id) {
            let radiance = Vec3::from(light.color) * light.intensity;
            lights.push(LightItem {
                kind: LightKind::Point,
                position,
                direction,
                radiance,
                range: light.range,
                cos_outer: -1.0,
                cos_inner: -1.0,
                shadows: light.shadows,
            });
        }
        if let Some(light) = scene.get::<Light2d>(id) {
            let radiance = Vec3::from(light.color) * light.intensity;
            let global = ambient2d.get_or_insert(Vec3::ZERO);
            if light.kind == LightKind2d::Global {
                *global += radiance;
            } else {
                // A spot points along the object's own X, as it turns on the plane.
                let along = world.transform_vector3(Vec3::X).truncate().normalize_or(Vec2::X);
                let (cos_outer, cos_inner) = if light.kind == LightKind2d::Spot {
                    let half = (light.angle * 0.5).to_radians();
                    (half.cos(), (half * (1.0 - light.softness)).cos())
                } else {
                    (-1.0, -1.0)
                };
                lights2d.push(Light2dItem {
                    kind: light.kind,
                    position,
                    direction: along,
                    radiance,
                    radius: light.radius,
                    falloff: light.falloff,
                    cos_outer,
                    cos_inner,
                    shadows: light.shadows,
                    // As wide in the world as the object's scale makes it.
                    size: light.size * world.transform_vector3(Vec3::X).truncate().length(),
                });
            }
        }
        if let Some(caster) = scene.get::<ShadowCaster2d>(id) {
            let mut edges = Vec::new();
            match scene.get::<TileMap>(id) {
                Some(map) => tile_shadow_edges(map, world, assets, &mut edges),
                None => shadow_edges(scene, id, world, &mut edges),
            }
            edges2d.extend(edges.into_iter().map(|edge| (edge, caster.opacity)));
        }
        if let Some(light) = scene.get::<SpotLight>(id) {
            let radiance = Vec3::from(light.color) * light.intensity;
            let half = (light.angle * 0.5).to_radians();
            let (cos_outer, cos_inner) = (half.cos(), (half * (1.0 - light.softness)).cos());
            lights.push(LightItem { kind: LightKind::Spot, position, direction, radiance, range: light.range, cos_outer, cos_inner, shadows: light.shadows });
        }
    }
    let laid = crate::decal::items(&decals, &items, &mesh_worlds, &camera, assets);
    items.extend(laid);
    // The lighting asset's sun lights a scene that has no Directional Light of its own.
    if let Some(sun) = lighting.as_ref().map(|l| &l.sun).filter(|sun| sun.enabled && !has_sun) {
        let turn = bayleaf_scene::components::Transform { rotation: sun.rotation, ..Default::default() }.matrix().as_mat4();
        let direction = turn.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Y);
        lights.push(LightItem::directional(direction, Vec3::from(sun.color) * sun.intensity, sun.shadows));
    }
    // Sun-like lights first, then the lights nearest the camera, as many as the shader takes.
    lights.sort_by(|a, b| {
        let rank = |l: &LightItem| if l.kind == LightKind::Directional { 0.0 } else { 1.0 + l.position.distance_squared(camera.position) };
        rank(a).total_cmp(&rank(b))
    });
    lights.truncate(MAX_LIGHTS + crate::clusters::MAX_EXTRA_LIGHTS);
    // The 2D lights nearest the camera on the plane.
    let on_plane = |l: &Light2dItem| (l.position.truncate() - camera.position.truncate()).length_squared();
    lights2d.sort_by(|a, b| on_plane(a).total_cmp(&on_plane(b)));
    lights2d.truncate(MAX_LIGHTS_2D);
    if lights2d.iter().all(|l| l.shadows == Shadows2d::None) {
        edges2d.clear();
    }
    let eye = camera.position.truncate();
    let middle = |e: &[Vec2; 2]| ((e[0] + e[1]) * 0.5 - eye).length_squared();
    // A caster that stops no light casts nothing.
    edges2d.retain(|(_, opacity)| *opacity > 0.0);
    edges2d.sort_by(|a, b| middle(&a.0).total_cmp(&middle(&b.0)));
    edges2d.truncate(MAX_SHADOW_EDGES_2D);
    let (edges2d, opacity2d) = edges2d.into_iter().unzip();
    // A scene without lights gets a soft default light, so a new scene is not black.
    if lights.is_empty() {
        lights.push(FALLBACK_LIGHT);
    }
    let environment = environment.as_ref();
    let (ambient, ambient_ground, clear_color, sky) = match environment {
        Some(env) => environment_light(env),
        None => (DEFAULT_AMBIENT, DEFAULT_AMBIENT * 0.35, DEFAULT_CLEAR, None),
    };
    let sky_image = lighting.as_ref().filter(|l| !l.sky_image.is_empty()).and_then(|l| {
        let image = assets.image(&l.sky_image)?;
        Some(SkyImage { image, turn: l.sky_turn.to_radians(), strength: l.sky_strength, ambient: l.ambient })
    });
    let post = frame_post(scene, &options, assets, camera.origin + camera.position.as_dvec3());
    let baked_lights = nearest_baked(baked_lights, camera.position);
    light_mapped(&mut items, &still, &baked_lights, assets);
    let mirrors = crate::mirrors::of_scene(scene, &mut items, &camera);
    let (pictures, pictures_left_out) = crate::pictures::place(picture_cameras, camera.origin, scene, assets, |id, eye, assets| {
        let options = FrameOptions { effects: Effects { camera: Some(id), ..options.effects }, ..options.clone() };
        frame_post(scene, &options, assets, eye)
    });
    // Half of what lies fogDistance away is hidden: 1 - exp(-density * distance) = 0.5.
    let fog = match environment {
        Some(env) if env.fog_distance > 0.0 => (Vec3::from(env.horizon_color), std::f32::consts::LN_2 / env.fog_distance),
        _ => (Vec3::ZERO, 0.0),
    };
    Frame {
        camera,
        items,
        lights,
        ambient2d,
        lights2d,
        shadow_edges2d: edges2d,
        shadow_opacity2d: opacity2d,
        ambient,
        ambient_ground,
        clear_color,
        sky,
        sky_image,
        baked_lights,
        reflection_volumes: nearest_reflections(reflection_volumes, camera.position),
        scene_reflections: true,
        scene_reflection_size: crate::DEFAULT_SCENE_REFLECTION_SIZE,
        object_reflections: true,
        object_reflection_size: crate::DEFAULT_OBJECT_REFLECTION_SIZE,
        scene_version: scene_version(scene),
        mirrors,
        pictures,
        pictures_left_out,
        clip_plane: None,
        particle_systems: Vec::new(),
        still,
        hide_covered: true,
        background: true,
        fog,
        show_grid: options.show_grid,
        shadows: options.shadows,
        post,
        selected: options.selected,
        highlighted: Vec::new(),
        time: options.time,
        mode: crate::DrawMode::Lit,
    }
}

fn apply_model_material(item: &mut DrawItem, own: &bayleaf_assets::ModelMaterial) {
    item.color *= Vec4::from(own.base_color);
    item.metallic = own.metallic;
    item.roughness = own.roughness;
    item.unlit = own.unlit;
    item.textures = vec![own.image.clone(), own.metal_roughness.clone(), own.normal.clone(), own.occlusion.clone(), own.emissive_image.clone()];
    let mut second_uvs = own.second_uvs & 0b1_1111;
    if let Some(t) = own.uv_transform {
        item.uv_rect = [t.offset[0], t.offset[1], t.scale[0], t.scale[1]];
        second_uvs |= t.set.min(1) << 5;
    }
    item.look = Look {
        emissive: Vec3::from(own.emissive),
        occlusion: if own.occlusion.is_some() { own.occlusion_strength } else { 0.0 },
        alpha: Some(own.alpha),
        double_sided: own.double_sided,
        second_uvs,
        model_uvs: 0,
        uv_rotation: own.uv_transform.map_or(0.0, |t| t.rotation),
        wind: 0.0,
        light_map: None,
        mirror: None,
    };
}

/// Ambient light from above and below, the background colour and the sky of an environment.
fn environment_light(env: &Environment) -> (Vec3, Vec3, Vec4, Option<Sky>) {
    let (zenith, horizon, ground) = (Vec3::from(env.sky_color), Vec3::from(env.horizon_color), Vec3::from(env.ground_color));
    let strength = env.ambient * ENVIRONMENT_AMBIENT;
    let sky = env.show_sky.then_some(Sky { zenith, horizon, ground });
    ((zenith + horizon) * 0.5 * strength, ground * strength, horizon.extend(1.0), sky)
}

/// A frame that shows `material` on a sphere under the default sky and a sun from the upper
/// left, with no background: only the sphere shows over the panel (the previews of the Graph and
/// Project panels and the Inspector). `textures` are its images by slot.
pub fn material_preview(material: Arc<CompiledMaterial>, textures: Vec<Option<Arc<Image>>>, aspect: f32, time: f32) -> Frame {
    let (ambient, ambient_ground, clear_color, sky) = environment_light(&Environment::default());
    let sun = LightItem::directional(Vec3::new(-0.5, -0.7, -0.6).normalize(), Vec3::splat(3.0), false);
    let sphere = DrawItem {
        object: StableId::from_u128(0),
        shape: Shape::Sphere,
        model: Mat4::IDENTITY,
        color: Vec4::ONE,
        metallic: 0.0,
        roughness: 0.5,
        unlit: false,
        material: Some(material),
        mesh: None,
        textures,
        part: None,
        additive: false,
        look: Look::PLAIN,
        uv_rect: WHOLE_IMAGE,
        skin: None,
        sprite: None,
        fade: None,
        text: None,
    };
    Frame {
        camera: CameraView::look_at(Vec3::new(0.0, 0.3, 1.9), Vec3::ZERO, 36.0, aspect),
        items: vec![sphere],
        lights: vec![sun],
        ambient2d: None,
        lights2d: Vec::new(),
        shadow_edges2d: Vec::new(),
        shadow_opacity2d: Vec::new(),
        ambient,
        ambient_ground,
        clear_color,
        sky,
        sky_image: None,
        baked_lights: Vec::new(),
        reflection_volumes: Vec::new(),
        scene_reflections: false,
        scene_reflection_size: crate::DEFAULT_SCENE_REFLECTION_SIZE,
        object_reflections: false,
        object_reflection_size: crate::DEFAULT_OBJECT_REFLECTION_SIZE,
        scene_version: 0,
        mirrors: Vec::new(),
        pictures: Vec::new(),
        pictures_left_out: Vec::new(),
        clip_plane: None,
        particle_systems: Vec::new(),
        still: std::collections::HashMap::new(),
        hide_covered: true,
        background: false,
        fog: (Vec3::ZERO, 0.0),
        show_grid: false,
        // Nothing casts a shadow here, so the smallest map.
        shadows: ShadowSettings { resolution: 256, cascades: 1, reach: 0.0, lights: 1 },
        post: crate::PostSettings::default(),
        selected: None,
        highlighted: Vec::new(),
        time,
        mode: crate::DrawMode::Lit,
    }
}

/// The camera object the game shows: the one a cutscene cut to ([`Scene::live_camera`]), else the
/// first camera object switched on, in hierarchy order, that does not draw into a Camera Picture, if the scene
/// has one.
pub fn camera_object(scene: &Scene) -> Option<StableId> {
    if let Some(live) = scene.live_camera().filter(|live| scene.get::<Camera>(live.camera).is_some()) {
        return Some(live.camera);
    }
    scene.active_world_matrices().into_iter().map(|(id, _)| id).find(|id| bayleaf_scene::components::screen_camera(scene, *id))
}

/// The view the game shows: a cutscene's camera (part of the way from the camera before while a
/// blend runs), else the first camera object's switched on, in hierarchy order, that does not draw into a Camera
/// Picture, if the scene has one.
pub fn scene_camera(scene: &Scene, viewport: Viewport) -> Option<CameraView> {
    if let Some(view) = scene.live_camera().and_then(|live| live_view(scene, live, viewport)) {
        return Some(view);
    }
    scene
        .active_world_matrices()
        .into_iter()
        .filter(|(id, _)| bayleaf_scene::components::screen_camera(scene, *id))
        .find_map(|(id, world)| scene.get::<Camera>(id).map(|camera| CameraView::from_camera(world, camera, viewport)))
}

/// The view of a cutscene's camera: during a blend, its place, turn and lens part of the way from
/// the camera before.
fn live_view(scene: &Scene, live: bayleaf_scene::LiveCamera, viewport: Viewport) -> Option<CameraView> {
    let to = (scene.world_matrix(live.camera)?, scene.get::<Camera>(live.camera)?);
    let from = live.from.filter(|_| live.blend < 1.0).and_then(|from| Some((scene.world_matrix(from)?, scene.get::<Camera>(from)?)));
    let Some((from_world, from_camera)) = from else { return Some(CameraView::from_camera(to.0, to.1, viewport)) };
    let amount = f64::from(live.blend.clamp(0.0, 1.0));
    let (scale_a, turn_a, at_a) = from_world.to_scale_rotation_translation();
    let (scale_b, turn_b, at_b) = to.0.to_scale_rotation_translation();
    let world =
        bayleaf_core::math::DMat4::from_scale_rotation_translation(scale_a.lerp(scale_b, amount), turn_a.slerp(turn_b, amount), at_a.lerp(at_b, amount));
    let mix = |a: f32, b: f32| a + (b - a) * amount as f32;
    let camera = Camera {
        fov: mix(from_camera.fov, to.1.fov),
        size: mix(from_camera.size, to.1.size),
        near: mix(from_camera.near, to.1.near),
        far: mix(from_camera.far, to.1.far),
        ..to.1.clone()
    };
    Some(CameraView::from_camera(world, &camera, viewport))
}

/// What the game shows: the first camera's view, or for a scene without a camera a view of
/// everything in it.
pub fn game_camera(scene: &Scene, viewport: Viewport) -> CameraView {
    let aspect = viewport.aspect();
    scene_camera(scene, viewport).unwrap_or_else(|| {
        let (center, radius) = bounds(scene).unwrap_or((DVec3::ZERO, 2.0));
        let eye = center + DVec3::new(0.6, 0.45, 1.0).normalize() * (f64::from(radius.max(0.5)) * 2.6 + 1.0);
        CameraView::look_at_world(eye, center, 60.0, aspect)
    })
}

/// The view of camera object `id`, if it has a camera component.
pub fn object_camera(scene: &Scene, id: StableId, viewport: Viewport) -> Option<CameraView> {
    let camera = scene.get::<Camera>(id)?;
    Some(CameraView::from_camera(scene.world_matrix(id)?, camera, viewport))
}

/// Centre and radius of a sphere around every drawn shape, or `None` for a scene with nothing to draw.
pub fn bounds(scene: &Scene) -> Option<(DVec3, f32)> {
    world_bounds(scene, None)
}

/// Bounds of one object's shapes.
pub fn object_bounds(scene: &Scene, id: StableId) -> Option<(DVec3, f32)> {
    world_bounds(scene, Some(id)).or_else(|| scene.world_matrix(id).map(|m| (m.w_axis.truncate(), 0.5)))
}

/// Bounds in world space, worked out near the shapes (measured from the first object) so far-away
/// scenes keep their precision.
fn world_bounds(scene: &Scene, only: Option<StableId>) -> Option<(DVec3, f32)> {
    let origin = scene.world_matrices().first().map_or(DVec3::ZERO, |(_, m)| m.w_axis.truncate());
    let camera = CameraView { origin, ..CameraView::look_at(Vec3::ONE, Vec3::ZERO, 60.0, 1.0) };
    let frame = extract(scene, camera, FrameOptions::DEFAULT);
    let (center, radius) = item_bounds(frame.items.iter().filter(|i| only.is_none_or(|id| i.object == id)))?;
    Some((origin + center.as_dvec3(), radius))
}
pub fn item_bounds<'a>(items: impl Iterator<Item = &'a DrawItem>) -> Option<(Vec3, f32)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for item in items {
        let (lo, hi) = item.local_bounds();
        for corner in unit_box_corners() {
            // The unit box's corners moved onto the item's own box.
            let local = lo + (corner + Vec3::splat(0.5)) * (hi - lo);
            let p = item.model.transform_point3(local);
            min = min.min(p);
            max = max.max(p);
            any = true;
        }
    }
    any.then(|| ((min + max) * 0.5, ((max - min) * 0.5).length()))
}

fn unit_box_corners() -> impl Iterator<Item = Vec3> {
    (0..8).map(|i| Vec3::new(if i & 1 == 0 { -0.5 } else { 0.5 }, if i & 2 == 0 { -0.5 } else { 0.5 }, if i & 4 == 0 { -0.5 } else { 0.5 }))
}

/// The items of the meshes made for `object` elsewhere ([`AssetSource::given_meshes`]), placed by
/// `world`: drawn as models are.
fn given_items(object: StableId, world: Mat4, assets: &mut dyn AssetSource, items: &mut Vec<DrawItem>) {
    for given in assets.given_meshes(object) {
        let material = given.material.as_deref().and_then(|path| assets.material(path));
        let textures: Vec<_> = material.as_ref().map(|m| material_images(m, &Default::default(), None, assets)).unwrap_or_default();
        items.push(DrawItem {
            object,
            shape: Shape::Cube,
            model: world,
            color: given.color,
            metallic: given.metallic,
            roughness: given.roughness,
            unlit: false,
            textures,
            material,
            mesh: Some(Arc::clone(&given.mesh)),
            part: None,
            additive: false,
            look: Look::PLAIN,
            uv_rect: WHOLE_IMAGE,
            skin: None,
            sprite: None,
            fade: None,
            text: None,
        });
    }
}

/// The nearest drawn object under a point in normalized device coordinates.
pub fn pick(frame: &Frame, ndc: Vec2) -> Option<StableId> {
    nearest_hit(&frame.items, frame.camera.ray(ndc)).map(|(id, _)| id)
}

/// The nearest item `ray` (measured from the view's origin) meets, and how far along it: the
/// distance in lengths of the ray's direction.
pub fn nearest_hit(items: &[DrawItem], ray: Ray) -> Option<(StableId, f32)> {
    let mut best: Option<(f32, StableId)> = None;
    for item in items {
        let inverse = item.model.inverse();
        if !inverse.is_finite() {
            continue;
        }
        let local = Ray { origin: inverse.transform_point3(ray.origin), direction: inverse.transform_vector3(ray.direction) };
        // `t` is shared between the world and local rays because the transform is affine.
        let hit = if item.mesh.is_none() && item.shape == Shape::Sphere {
            hit_sphere(local, 0.5)
        } else {
            // Models are picked by the box around them.
            let (min, max) = item.local_bounds();
            let center = (min + max) * 0.5;
            hit_box(Ray { origin: local.origin - center, direction: local.direction }, (max - min) * 0.5)
        };
        if let Some(t) = hit
            && best.is_none_or(|(best_t, _)| t < best_t)
        {
            best = Some((t, item.object));
        }
    }
    best.map(|(t, id)| (id, t))
}

fn hit_sphere(ray: Ray, radius: f32) -> Option<f32> {
    let a = ray.direction.length_squared();
    let b = ray.origin.dot(ray.direction);
    let c = ray.origin.length_squared() - radius * radius;
    let disc = b * b - a * c;
    if a <= 0.0 || disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    [(-b - sq) / a, (-b + sq) / a].into_iter().find(|t| *t >= 0.0)
}

pub(crate) fn hit_box(ray: Ray, half: Vec3) -> Option<f32> {
    let mut t_min = 0.0_f32;
    let mut t_max = f32::INFINITY;
    for axis in 0..3 {
        let (o, d, h) = (ray.origin[axis], ray.direction[axis], half[axis]);
        if d.abs() < 1e-12 {
            if o.abs() > h {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((-h - o) / d, (h - o) / d);
        t_min = t_min.max(t0.min(t1));
        t_max = t_max.min(t0.max(t1));
        if t_min > t_max {
            return None;
        }
    }
    Some(t_min)
}

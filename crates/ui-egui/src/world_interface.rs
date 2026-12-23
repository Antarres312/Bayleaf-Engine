//! Interfaces standing in the world: an Interface with `space: world` is a flat panel at its
//! object, turned with it (or toward the camera), `size` world units wide and high. Each panel's
//! interface is drawn by an egui context of its own into a picture on the GPU, and the scene draws
//! the picture on the panel, so the panel hides behind what stands in front of it. The pointer
//! reaches it through the scene: a ray from the pointer finds the nearest panel, and the spot it
//! hits is where the panel's own pointer is, so its buttons, toggles, sliders and On Click
//! elements answer as on the screen and the scripts hear the same messages. A finger that touches
//! down where a panel's element takes the pointer is the panel's, not the game's (the first finger
//! drives the pointer, as on the screen). Each panel's own
//! accessibility tree is kept too, and the view puts its elements in the window's tree where they
//! show on the screen ([`WorldInterfaces::accessible`]), so assistive technology finds them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, Vec2, Vec3, Vec4};
use bayleaf_engine::Session;
use bayleaf_engine::scene::components::{Interface, MAX_PANEL_POINTS};
use bayleaf_render::pictures::PictureItem;
use bayleaf_render::wgpu;
use bayleaf_render::{CameraView, DrawItem, Renderer};

use crate::game_interface::GameInterfaces;

/// The pictures are sRGB with alpha, as images are.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// One panel's own egui context, the renderer that draws its shapes and the picture it draws into.
/// The renderer is the panel's own because each context has its own font atlas under the same
/// texture id: panels sharing one renderer wrote over each other's glyphs.
struct Panel {
    ctx: egui::Context,
    painter: egui_wgpu::Renderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The picture's size, in points (one pixel each).
    points: [u32; 2],
    /// Stands for the picture in a draw item: the renderer draws the texture of this id.
    image: Arc<bayleaf_render::assets::Image>,
    /// The pointer was over it last frame.
    hovered: bool,
    /// The boxes of its elements that took the pointer last frame, in its points.
    taking: Vec<egui::Rect>,
    /// The Camera Pictures as textures of its renderer, by the image id each shows as.
    pictures: HashMap<u64, (wgpu::TextureView, egui::TextureId)>,
    /// What it drew this frame, kept while it shows a Camera Picture: painted again once the
    /// pictures are drawn ([`WorldInterfaces::pictures_drawn`]).
    again: Option<Vec<egui::ClippedPrimitive>>,
    /// Textures its context let go of, freed once nothing it drew uses them.
    free: Vec<egui::TextureId>,
}

/// The world panels of the scene a view shows, and the renderer that draws their interfaces.
#[derive(Default)]
pub struct WorldInterfaces {
    panels: HashMap<StableId, Panel>,
    /// The panel the keyboard and the gamepad drive: the one last pressed on, until a press lands
    /// elsewhere.
    keyboard: Option<StableId>,
    /// The panels' elements as assistive technology sees them, where they show in the view.
    accessible: Vec<WorldNode>,
}

/// An element of a world panel, for the window's accessibility tree.
#[derive(Clone, Debug)]
pub struct WorldNode {
    /// Where it shows in the view.
    pub rect: egui::Rect,
    pub role: egui::Role,
    pub label: String,
    /// A toggle's state.
    pub selected: Option<bool>,
    /// A slider's number.
    pub value: Option<f64>,
    /// Stays the same from frame to frame: the panel's object and the node in its own tree.
    pub key: (StableId, u64),
}

impl WorldInterfaces {
    /// Whether a world panel has the keyboard and the gamepad now, so the screen's interface does not.
    pub fn has_keyboard(&self) -> bool {
        self.keyboard.is_some()
    }

    /// The panels' named elements (buttons, toggles, sliders, fields, text) as the last
    /// [`Self::prepare`] drew them, where they show in the view.
    pub fn accessible(&self) -> &[WorldNode] {
        &self.accessible
    }

    /// Puts the panels' elements in `ui`'s accessibility tree, each over where it shows, sensing
    /// nothing (the view's picture keeps the pointer).
    pub fn expose(&self, ui: &mut egui::Ui) {
        for node in &self.accessible {
            let id = ui.make_persistent_id(("world interface element", node.key.0.as_u128(), node.key.1));
            let response = ui.interact(node.rect, id, egui::Sense::hover());
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(node.role, true, &node.label);
                info.selected = node.selected;
                info.value = node.value;
                info
            });
        }
    }
}

/// The named elements of a panel's accessibility tree, placed where the panel at `model` shows them
/// in a view of `camera` drawn over `rect`.
fn world_nodes(
    update: &egui::accesskit::TreeUpdate,
    id: StableId,
    points: [u32; 2],
    model: bayleaf_core::math::Mat4,
    camera: &CameraView,
    rect: egui::Rect,
) -> Vec<WorldNode> {
    use egui::accesskit::Role;
    let to_view = |x: f64, y: f64| {
        let local = Vec3::new(x as f32 / points[0].max(1) as f32 - 0.5, 0.5 - y as f32 / points[1].max(1) as f32, 0.0);
        let clip = camera.view_proj() * model.transform_point3(local).extend(1.0);
        (clip.w > 1e-6).then(|| {
            let ndc = clip.truncate() / clip.w;
            rect.min + egui::vec2((ndc.x + 1.0) / 2.0 * rect.width(), (1.0 - ndc.y) / 2.0 * rect.height())
        })
    };
    update
        .nodes
        .iter()
        .filter(|(_, node)| matches!(node.role(), Role::Button | Role::CheckBox | Role::Slider | Role::TextInput | Role::Label | Role::Image))
        .filter_map(|(key, node)| {
            let label = node.label().filter(|l| !l.is_empty()).or_else(|| node.value().filter(|v| !v.is_empty()))?.to_owned();
            let bounds = node.bounds()?;
            let corners = [(bounds.x0, bounds.y0), (bounds.x1, bounds.y0), (bounds.x0, bounds.y1), (bounds.x1, bounds.y1)].map(|(x, y)| to_view(x, y));
            let mut shown = egui::Rect::NOTHING;
            for corner in corners {
                shown.extend_with(corner?);
            }
            let shown = shown.intersect(rect);
            (shown.is_positive()).then(|| WorldNode {
                rect: shown,
                role: node.role(),
                label,
                selected: node.toggled().map(|t| t != egui::accesskit::Toggled::False),
                value: node.numeric_value(),
                key: (id, key.0),
            })
        })
        .collect()
}

/// The pointer as the view saw it this frame: where, as -1 to 1 across the view, and its button
/// presses and releases.
pub struct PointerInput {
    pub ndc: Option<Vec2>,
    pub buttons: Vec<(egui::PointerButton, bool)>,
    /// Keys and typed text this frame, for the panel that has the keyboard.
    pub keys: Vec<egui::Event>,
    /// Fingers that touched down over the view this frame: their numbers and where, as `ndc`.
    pub touches: Vec<(u64, Vec2)>,
}

impl PointerInput {
    /// The pointer over `rect` (a view's picture) as `ui` saw it this frame.
    pub fn of(ui: &egui::Ui, rect: egui::Rect) -> Self {
        let to_ndc = |p: egui::Pos2| {
            let local = (p - rect.min) / rect.size();
            Vec2::new(local.x * 2.0 - 1.0, 1.0 - local.y * 2.0)
        };
        let ndc = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p)).map(to_ndc);
        let touches = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Touch { id, phase: egui::TouchPhase::Start, pos, .. } if rect.contains(*pos) => Some((id.0, to_ndc(*pos))),
                    _ => None,
                })
                .collect()
        });
        let buttons = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PointerButton { button, pressed, .. } => Some((*button, *pressed)),
                    _ => None,
                })
                .collect()
        });
        let keys = ui.input(|i| i.events.iter().filter(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))).cloned().collect());
        Self { ndc, buttons, keys, touches }
    }
}

/// What a view gives to draw the world panels with.
pub struct View<'a> {
    pub gpu: &'a egui_wgpu::RenderState,
    pub renderer: &'a mut Renderer,
    pub camera: &'a CameraView,
    /// The frame's Camera Pictures, for the panels' images that show one.
    pub pictures: &'a [PictureItem],
    pub pointer: &'a PointerInput,
    /// The panels answer the pointer (while the game plays).
    pub interactive: bool,
    /// Where the view's picture is on the screen.
    pub rect: egui::Rect,
}

/// A panel's place in the world: at its object, turned with it or toward the eye, sized.
pub(crate) fn panel_matrix(world: DMat4, component: &Interface, eye: DVec3) -> DMat4 {
    let size = DMat4::from_scale(DVec3::new(f64::from(component.size[0]), f64::from(component.size[1]), 1.0));
    if !component.face_camera {
        return world * size;
    }
    let at = world.w_axis.truncate();
    let toward = (eye - at).try_normalize().unwrap_or(DVec3::Z);
    let side = DVec3::Y.cross(toward).try_normalize().unwrap_or(DVec3::X);
    let up = toward.cross(side);
    DMat4::from_cols(side.extend(0.0), up.extend(0.0), toward.extend(0.0), at.extend(1.0)) * size
}

/// Where a ray (measured from the view's origin) meets a panel whose matrix is `model`: how far
/// along the ray, and the spot as 0 to 1 across and down the panel.
fn hit(model: bayleaf_core::math::Mat4, origin: Vec3, direction: Vec3) -> Option<(f32, Vec2)> {
    let inverse = model.inverse();
    let (o, d) = (inverse.transform_point3(origin), inverse.transform_vector3(direction));
    if d.z.abs() < 1e-9 {
        return None;
    }
    let t = -o.z / d.z;
    let p = o + d * t;
    (t > 0.0 && p.x.abs() <= 0.5 && p.y.abs() <= 0.5).then(|| (t, Vec2::new(p.x + 0.5, 0.5 - p.y)))
}

/// The panel a ray (measured from the view's origin) meets first, of `models` (each panel's object
/// and matrix), unless something else the view draws stands in front of it: how far along the
/// ray, the panel's object, and the spot as in [`hit`].
fn nearest_panel(models: &[(StableId, bayleaf_core::math::Mat4)], items: &[DrawItem], ray: bayleaf_render::Ray) -> Option<(f32, StableId, Vec2)> {
    let mut nearest: Option<(f32, StableId, Vec2)> = None;
    for (id, model) in models {
        if let Some((t, spot)) = hit(*model, ray.origin, ray.direction)
            && nearest.is_none_or(|(best, _, _)| t < best)
        {
            nearest = Some((t, *id, spot));
        }
    }
    let (t, id, _) = nearest?;
    let others: Vec<DrawItem> = items.iter().filter(|i| i.object != id).cloned().collect();
    if bayleaf_render::nearest_hit(&others, ray).is_some_and(|(_, wall)| wall < t) {
        return None;
    }
    nearest
}

/// The picture's id, apart from images read from files (theirs are hashes of their paths).
pub(crate) fn picture_id(object: StableId, points: [u32; 2]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("world interface", object.as_u128(), points).hash(&mut hasher);
    hasher.finish() | 1
}

impl WorldInterfaces {
    /// Draws every world interface of the scene into its picture and adds a panel showing it to
    /// `items`. With `interactive`, the pointer reaches the panel it points at. Returns whether the
    /// pointer is over an element that takes it, so the game does not also get its clicks. The frame
    /// is then drawn with `Renderer::render_after_pictures` and [`Self::pictures_drawn`].
    pub fn prepare(&mut self, view: View<'_>, session: &mut Session, cache: &mut GameInterfaces, items: &mut Vec<DrawItem>) -> bool {
        let View { gpu, renderer, camera, pictures, pointer, interactive, rect } = view;
        renderer.make_pictures(&gpu.device, pictures);
        self.accessible.clear();
        let list = shown(session);
        self.panels.retain(|id, _| list.iter().any(|(l, _, _)| l == id));
        let eye = camera.origin + camera.position.as_dvec3();
        // Each panel's matrix and picture size.
        let placed: Vec<_> = list
            .into_iter()
            .map(|(id, component, world)| {
                let model = camera.relative(panel_matrix(world, &component, eye));
                let points = panel_points(&component);
                (id, component, model, points)
            })
            .collect();
        let models: Vec<_> = placed.iter().map(|(id, _, model, _)| (*id, *model)).collect();
        let nearest = pointer.ndc.filter(|_| interactive).and_then(|ndc| nearest_panel(&models, items, camera.ray(ndc)));
        // A finger touching down where a panel's element took the pointer last frame is the panel's.
        for (finger, ndc) in pointer.touches.iter().filter(|_| interactive) {
            if let Some((_, id, spot)) = nearest_panel(&models, items, camera.ray(*ndc))
                && let Some(panel) = self.panels.get(&id)
                && panel.taking.iter().any(|r| r.contains(egui::pos2(spot.x * panel.points[0] as f32, spot.y * panel.points[1] as f32)))
            {
                cache.world_fingers.insert(*finger);
            }
        }
        // A press lands on a panel (it then has the keyboard and the gamepad) or elsewhere.
        if interactive && pointer.ndc.is_some() && pointer.buttons.iter().any(|(_, pressed)| *pressed) {
            self.keyboard = nearest.map(|(_, id, _)| id);
        }
        // A script or a command moving an interface's focus moves the keyboard and the gamepad
        // with it: to the world panel it moved it in, or back to the screen.
        if interactive && let Some(moved) = focus_moved(session, cache) {
            self.keyboard = moved;
        }
        if self.keyboard.is_some_and(|id| !self.panels.contains_key(&id) && !placed.iter().any(|(p, ..)| *p == id)) {
            self.keyboard = None;
        }
        let keyboard = self.keyboard;
        let mut blocked = false;
        for (id, component, model, points) in placed {
            let panel = self.panels.entry(id).or_insert_with(|| new_panel(&gpu.device, id, points));
            if panel.points != points {
                *panel = new_panel(&gpu.device, id, points);
            }
            // The pointer where the ray meets the panel, else gone from it.
            let mut events = Vec::new();
            let over = nearest.filter(|(_, at, _)| *at == id).map(|(_, _, spot)| egui::pos2(spot.x * points[0] as f32, spot.y * points[1] as f32));
            match over {
                Some(at) => {
                    events.push(egui::Event::PointerMoved(at));
                    for (button, pressed) in &pointer.buttons {
                        events.push(egui::Event::PointerButton { pos: at, button: *button, pressed: *pressed, modifiers: egui::Modifiers::NONE });
                    }
                }
                None if panel.hovered => events.push(egui::Event::PointerGone),
                None => {}
            }
            let has_keyboard = interactive && keyboard == Some(id);
            if has_keyboard {
                events.extend(pointer.keys.iter().cloned());
            }
            panel.hovered = over.is_some();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(points[0] as f32, points[1] as f32));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut blocks_here = false;
            let mut names_picture = false;
            let shown = panel.pictures(gpu, renderer, pictures);
            cache.taking = Some(Vec::new());
            cache.panel = Some(id);
            let output = panel.ctx.run_ui(input, |ui| {
                let one = vec![(id, component.clone())];
                // Only the panel that has the keyboard follows the gamepad.
                // The program's Camera Pictures are textures of its own context: the panel has its own.
                (blocks_here, names_picture) = cache.with_pictures(shown.iter().cloned(), |cache| {
                    if has_keyboard {
                        crate::game_interface::show_list(ui, screen, 1.0, session, cache, interactive, one)
                    } else {
                        cache.without_pad(|cache| crate::game_interface::show_list(ui, screen, 1.0, session, cache, interactive, one))
                    }
                });
            });
            panel.taking = cache.taking.take().unwrap_or_default();
            cache.panel = None;
            blocked |= blocks_here && over.is_some();
            if let Some(update) = &output.platform_output.accesskit_update {
                self.accessible.extend(world_nodes(update, id, points, model, camera, rect));
            }
            paint(gpu, panel, output, names_picture);
            renderer.set_texture(panel.image.id, panel.texture.clone(), panel.view.clone());
            items.push(panel_item(id, model, Arc::clone(&panel.image)));
        }
        blocked
    }

    /// Paints the panels that show a Camera Picture again, over what [`Self::prepare`] painted with
    /// the pictures as they were: the pictures are drawn now, and the frame is not yet.
    pub fn pictures_drawn(&mut self, gpu: &egui_wgpu::RenderState) {
        for panel in self.panels.values_mut() {
            if let Some(jobs) = panel.again.take() {
                draw_jobs(gpu, panel, &jobs);
            }
        }
    }
}

impl Panel {
    /// The Camera Pictures `pictures` as textures of the panel's own renderer, each with its file:
    /// `renderer`'s textures, so nothing is copied.
    fn pictures(&mut self, gpu: &egui_wgpu::RenderState, renderer: &Renderer, pictures: &[PictureItem]) -> Vec<(String, egui::TextureId)> {
        let mut kept = HashMap::new();
        let mut shown = Vec::new();
        for picture in pictures {
            let Some(view) = renderer.picture(picture.image).map(|target| target.view()) else { continue };
            let id = match self.pictures.remove(&picture.image) {
                Some((before, id)) => {
                    if before != *view {
                        self.painter.update_egui_texture_from_wgpu_texture(&gpu.device, view, wgpu::FilterMode::Linear, id);
                    }
                    id
                }
                None => self.painter.register_native_texture(&gpu.device, view, wgpu::FilterMode::Linear),
            };
            kept.insert(picture.image, (view.clone(), id));
            shown.push((picture.path.clone(), id));
        }
        for (_, (_, id)) in self.pictures.drain() {
            self.painter.free_texture(&id);
        }
        self.pictures = kept;
        shown
    }
}

/// How many points wide and high a panel's picture is.
pub(crate) fn panel_points(component: &Interface) -> [u32; 2] {
    component.size.map(|s| (s * component.points_per_unit).clamp(16.0, MAX_PANEL_POINTS).round() as u32)
}

/// Where a script or a command last moved an interface's focus, when one did since it was
/// followed: `Some(Some(id))` in the world panel of object `id`, `Some(None)` on the screen.
fn focus_moved(session: &Session, cache: &GameInterfaces) -> Option<Option<StableId>> {
    let scene = session.scene();
    scene.active_world_matrices().into_iter().find_map(|(id, _)| {
        let component = scene.get::<Interface>(id).filter(|c| !c.layout.is_empty())?;
        session.interface_state(id).filter(|s| s.visible.unwrap_or(component.visible) && cache.focus_moved(id, s))?;
        Some((component.space == "world").then_some(id))
    })
}

/// The interfaces standing in the world that show now, with their objects' matrices.
pub(crate) fn shown(session: &Session) -> Vec<(StableId, Interface, DMat4)> {
    let scene = session.scene();
    scene
        .active_world_matrices()
        .into_iter()
        .filter_map(|(id, world)| scene.get::<Interface>(id).filter(|c| c.space == "world" && !c.layout.is_empty()).map(|c| (id, c.clone(), world)))
        .filter(|(id, c, _)| session.interface_state(*id).and_then(|s| s.visible).unwrap_or(c.visible))
        .collect()
}

/// The panel of object `object`'s interface: a quad at `model` showing `picture`, unlit.
pub(crate) fn panel_item(object: StableId, model: bayleaf_core::math::Mat4, picture: Arc<bayleaf_render::assets::Image>) -> DrawItem {
    DrawItem {
        object,
        shape: bayleaf_engine::scene::components::Shape::Quad,
        model,
        color: Vec4::ONE,
        metallic: 0.0,
        roughness: 1.0,
        unlit: true,
        material: None,
        mesh: None,
        textures: vec![Some(picture)],
        part: None,
        additive: false,
        look: bayleaf_render::Look::PLAIN,
        uv_rect: bayleaf_render::WHOLE_IMAGE,
        skin: None,
        sprite: None,
        fade: None,
        text: None,
    }
}

fn new_panel(device: &wgpu::Device, id: StableId, points: [u32; 2]) -> Panel {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bayleaf world interface"),
        size: wgpu::Extent3d { width: points[0], height: points[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let ctx = egui::Context::default();
    crate::fonts::install_fonts(&ctx);
    // Its elements are put in the window's accessibility tree.
    ctx.enable_accesskit();
    let image = Arc::new(bayleaf_render::assets::Image { mipmaps: false, ..bayleaf_render::assets::Image::new(picture_id(id, points), 1, 1, vec![0; 4]) });
    let painter = egui_wgpu::Renderer::new(device, FORMAT, egui_wgpu::RendererOptions::default());
    Panel { ctx, painter, texture, view, points, image, hovered: false, taking: Vec::new(), pictures: HashMap::new(), again: None, free: Vec::new() }
}

/// Puts what the panel's context drew into its picture; with `again`, keeps it to paint again.
fn paint(gpu: &egui_wgpu::RenderState, panel: &mut Panel, mut output: egui::FullOutput, again: bool) {
    for id in std::mem::take(&mut panel.free) {
        panel.painter.free_texture(&id);
    }
    // The texture changes are taken out and applied: none is left behind.
    let mut textures = std::mem::take(&mut output.textures_delta);
    let jobs = panel.ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
    for (id, deltas) in textures.set.drain() {
        for delta in &deltas {
            panel.painter.update_texture(&gpu.device, &gpu.queue, id, delta);
        }
    }
    draw_jobs(gpu, panel, &jobs);
    panel.free.extend(textures.free.drain());
    panel.again = again.then_some(jobs);
}

/// Draws `jobs` (what the panel's context drew, tessellated) into the panel's picture.
fn draw_jobs(gpu: &egui_wgpu::RenderState, panel: &mut Panel, jobs: &[egui::ClippedPrimitive]) {
    let painter = &mut panel.painter;
    // A point is a pixel.
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: panel.points, pixels_per_point: 1.0 };
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bayleaf world interface") });
    let extra = painter.update_buffers(&gpu.device, &gpu.queue, &mut encoder, jobs, &screen);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bayleaf world interface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &panel.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        painter.render(&mut pass, jobs, &screen);
    }
    gpu.queue.submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
}

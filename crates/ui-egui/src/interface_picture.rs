//! The game's interfaces painted without a window, for `scene.render`: a context of its own lays
//! them out as the Game view does, and their triangles are filled here on the CPU, so a picture
//! needs no second GPU pass and comes out the same on every machine.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_engine::Session;
use bayleaf_render::{CameraView, DrawItem};
use egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use egui::{ColorImage, Pos2, Rect, TextureId, pos2};

use crate::game_interface::GameInterfaces;
use crate::world_interface::{panel_item, panel_matrix, panel_points, picture_id, shown};

/// Paints a scene's interfaces into pictures; a program that renders pictures installs one with
/// `Session::set_interface_painter`.
pub struct InterfacePictures {
    ctx: egui::Context,
    cache: GameInterfaces,
    /// The context's textures as it set them: the font atlas and the interfaces' images.
    textures: HashMap<TextureId, ColorImage>,
    /// A panel in the world drawn last has an image naming a Camera Picture.
    world_names_pictures: bool,
}

impl Default for InterfacePictures {
    fn default() -> Self {
        let ctx = egui::Context::default();
        crate::fonts::install_fonts(&ctx);
        Self { ctx, cache: GameInterfaces::default(), textures: HashMap::new(), world_names_pictures: false }
    }
}

impl InterfacePictures {
    /// `pictures` (Camera Pictures a frame drew, each with its file) as textures of the context.
    fn hold(&self, pictures: &[(String, bayleaf_render::Image)]) -> Vec<(String, egui::TextureHandle)> {
        pictures
            .iter()
            .map(|(path, image)| {
                let picture = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.pixels);
                (path.clone(), self.ctx.load_texture(format!("camera picture {path}"), picture, egui::TextureOptions::LINEAR))
            })
            .collect()
    }

    /// Runs `show` on a screen `size` points wide and high and fills in what it drew: rows of
    /// premultiplied RGBA, a point a pixel.
    fn paint(&mut self, size: [u32; 2], mut show: impl FnMut(&mut egui::Ui, Rect, &mut GameInterfaces)) -> Vec<u8> {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        let ctx = self.ctx.clone();
        // Twice: what the first pass reads and measures is in place for the second.
        let mut last = None;
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| show(ui, screen, &mut self.cache));
            // Every change is taken in here (egui checks that none is left).
            let mut delta = std::mem::take(&mut output.textures_delta);
            set_textures(&mut self.textures, &delta);
            let free = std::mem::take(&mut delta.free);
            delta.clear();
            if let Some((_, before)) = last.replace((std::mem::take(&mut output.shapes), free)) {
                free_textures(&mut self.textures, &before);
            }
        }
        let Some((shapes, free)) = last else { return vec![0; size[0] as usize * size[1] as usize * 4] };
        let jobs = ctx.tessellate(shapes, 1.0);
        let picture = fill(&jobs, &self.textures, size);
        free_textures(&mut self.textures, &free);
        picture
    }
}

impl bayleaf_engine::InterfacePainter for InterfacePictures {
    fn screen(&mut self, session: &mut Session, width: u32, height: u32, pictures: &[(String, bayleaf_render::Image)]) -> Option<Vec<u8>> {
        let scene = session.scene();
        let any = scene
            .active_world_matrices()
            .into_iter()
            .any(|(id, _)| scene.get::<bayleaf_engine::scene::components::Interface>(id).is_some_and(|c| !c.layout.is_empty() && c.space != "world"));
        if !any {
            return None;
        }
        // The Camera Pictures the frame drew, as textures of this context for the images showing them.
        let held = self.hold(pictures);
        self.cache.set_pictures(held.iter().map(|(path, texture)| (path.clone(), texture.id())));
        let painted = self.paint([width, height], |ui, screen, cache| {
            crate::game_interface::show(ui, screen, session, cache, false);
        });
        self.cache.set_pictures([]);
        drop(held);
        Some(painted)
    }

    fn world(&mut self, session: &mut Session, camera: &CameraView, pictures: &[(String, bayleaf_render::Image)]) -> Vec<DrawItem> {
        let held = self.hold(pictures);
        self.world_names_pictures = false;
        let eye = camera.origin + camera.position.as_dvec3();
        let mut items = Vec::new();
        for (id, component, world) in shown(session) {
            let points = panel_points(&component);
            let one = vec![(id, component.clone())];
            let mut names = false;
            let rgba = self.paint(points, |ui, screen, cache| {
                let shown = held.iter().map(|(path, texture)| (path.clone(), texture.id()));
                let (_, named) = cache.with_pictures(shown, |cache| crate::game_interface::show_list(ui, screen, 1.0, session, cache, false, one.clone()));
                names |= named;
            });
            self.world_names_pictures |= names;
            let picture =
                bayleaf_render::assets::Image { mipmaps: false, ..bayleaf_render::assets::Image::new(picture_id(id, points), points[0], points[1], rgba) };
            items.push(panel_item(id, camera.relative(panel_matrix(world, &component, eye)), Arc::new(picture)));
        }
        items
    }

    fn world_names_pictures(&self) -> bool {
        self.world_names_pictures
    }
}

/// Takes in the textures a pass set, whole or a patch of one.
fn set_textures(textures: &mut HashMap<TextureId, ColorImage>, delta: &egui::TexturesDelta) {
    for (id, changes) in &delta.set {
        for change in changes {
            let egui::ImageData::Color(patch) = &change.image;
            match change.pos {
                None => {
                    textures.insert(*id, ColorImage::clone(patch));
                }
                Some(at) => {
                    if let Some(image) = textures.get_mut(id) {
                        put(image, patch, at);
                    }
                }
            }
        }
    }
}

/// Copies `patch` into `image` with its corner at `at`, as far as it fits.
fn put(image: &mut ColorImage, patch: &ColorImage, [x, y]: [usize; 2]) {
    let [width, height] = image.size;
    for (row, line) in patch.pixels.chunks(patch.size[0].max(1)).enumerate() {
        for (column, pixel) in line.iter().enumerate() {
            let (to_x, to_y) = (x + column, y + row);
            if to_x < width
                && to_y < height
                && let Some(slot) = image.pixels.get_mut(to_y * width + to_x)
            {
                *slot = *pixel;
            }
        }
    }
}

fn free_textures<'a>(textures: &mut HashMap<TextureId, ColorImage>, free: impl IntoIterator<Item = &'a TextureId>) {
    for id in free {
        textures.remove(id);
    }
}

/// Fills `jobs` into a picture `size` pixels wide and high, as egui's own painters blend: each
/// triangle's colour times its texture, laid over what is below. Rows of premultiplied RGBA.
pub(crate) fn fill(jobs: &[ClippedPrimitive], textures: &HashMap<TextureId, ColorImage>, size: [u32; 2]) -> Vec<u8> {
    let mut picture = Picture { width: size[0] as usize, height: size[1] as usize, rgba: vec![0; size[0] as usize * size[1] as usize * 4] };
    for job in jobs {
        let Primitive::Mesh(mesh) = &job.primitive else { continue };
        let texture = textures.get(&mesh.texture_id);
        for [a, b, c] in mesh.indices.as_chunks::<3>().0 {
            if let (Some(a), Some(b), Some(c)) = (mesh.vertices.get(*a as usize), mesh.vertices.get(*b as usize), mesh.vertices.get(*c as usize)) {
                picture.triangle([a, b, c], job.clip_rect, texture);
            }
        }
    }
    picture.rgba
}

struct Picture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Picture {
    /// Fills one triangle inside `clip`. A pixel on an edge two triangles share belongs to one of
    /// them, so a see-through shape is not doubled along its seams.
    fn triangle(&mut self, corners: [&Vertex; 3], clip: Rect, texture: Option<&ColorImage>) {
        let [a, mut b, mut c] = corners;
        let area = edge(a.pos, b.pos, c.pos);
        if !area.is_finite() || area.abs() < f32::EPSILON {
            return;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        let area = area.abs();
        let reach = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
        let (left, right) = (reach.min.x.floor().max(0.0) as usize, (reach.max.x.ceil().max(0.0) as usize).min(self.width));
        let (top, bottom) = (reach.min.y.floor().max(0.0) as usize, (reach.max.y.ceil().max(0.0) as usize).min(self.height));
        for y in top..bottom {
            for x in left..right {
                let at = pos2(x as f32 + 0.5, y as f32 + 0.5);
                let weights = [edge(b.pos, c.pos, at), edge(c.pos, a.pos, at), edge(a.pos, b.pos, at)];
                if !(clip.contains(at) && owns(weights[0], b.pos, c.pos) && owns(weights[1], c.pos, a.pos) && owns(weights[2], a.pos, b.pos)) {
                    continue;
                }
                let weights = weights.map(|w| w / area);
                let uv = pos2(a.uv.x * weights[0] + b.uv.x * weights[1] + c.uv.x * weights[2], a.uv.y * weights[0] + b.uv.y * weights[1] + c.uv.y * weights[2]);
                let seen = texture.map_or([1.0; 4], |t| sample(t, uv));
                let (ca, cb, cc) = (a.color.to_array(), b.color.to_array(), c.color.to_array());
                let mut colour = [0.0f32; 4];
                for (channel, value) in colour.iter_mut().enumerate() {
                    let vertex = f32::from(ca[channel]) * weights[0] + f32::from(cb[channel]) * weights[1] + f32::from(cc[channel]) * weights[2];
                    *value = (vertex / 255.0 * seen[channel]).clamp(0.0, 1.0);
                }
                self.blend(x, y, colour);
            }
        }
    }

    /// Lays premultiplied `colour` over the pixel at `x`, `y`.
    fn blend(&mut self, x: usize, y: usize, colour: [f32; 4]) {
        let start = (y * self.width + x) * 4;
        let Some(pixel) = self.rgba.get_mut(start..start + 4) else { return };
        let keep = 1.0 - colour[3];
        for (to, from) in pixel.iter_mut().zip(colour) {
            *to = (from * 255.0 + f32::from(*to) * keep).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Twice the signed area of the triangle `a`, `b`, `p`: positive when `p` is on the inner side of
/// the edge from `a` to `b` of a triangle wound that way.
fn edge(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

/// Whether a pixel at `weight` from the edge `a` to `b` is the triangle's: inside it, or right on
/// an edge that runs down (or left), which the triangle on its other side runs the other way.
fn owns(weight: f32, a: Pos2, b: Pos2) -> bool {
    weight > 0.0 || (weight >= 0.0 && (b.y > a.y || (b.y >= a.y && b.x < a.x)))
}

/// The texture's colour at `uv`, between its four nearest pixels, each channel from 0 to 1.
fn sample(image: &ColorImage, uv: Pos2) -> [f32; 4] {
    let [width, height] = image.size;
    if width == 0 || height == 0 {
        return [1.0; 4];
    }
    let (x, y) = (uv.x * width as f32 - 0.5, uv.y * height as f32 - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (x - left, y - top);
    let at = |column: f32, row: f32| {
        let column = (column.max(0.0) as usize).min(width - 1);
        let row = (row.max(0.0) as usize).min(height - 1);
        image.pixels.get(row * width + column).map_or([0; 4], |p| p.to_array())
    };
    let corners = [at(left, top), at(left + 1.0, top), at(left, top + 1.0), at(left + 1.0, top + 1.0)];
    let mut out = [0.0; 4];
    for (channel, value) in out.iter_mut().enumerate() {
        let [p, q, r, s] = corners.map(|c| f32::from(c[channel]));
        let upper = p + (q - p) * across;
        let lower = r + (s - r) * across;
        *value = (upper + (lower - upper) * down) / 255.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use bayleaf_engine::{CommandRegistry, InterfacePainter};
    use egui::{Color32, epaint::Mesh};
    use serde_json::json;

    use super::*;

    #[test]
    fn a_see_through_shape_is_filled_once_even_along_its_seams() {
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(Rect::from_min_max(pos2(2.0, 2.0), pos2(12.0, 12.0)), Color32::from_rgba_premultiplied(0, 0, 128, 128));
        let jobs = [ClippedPrimitive { clip_rect: Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) }];
        let picture = fill(&jobs, &HashMap::new(), [16, 16]);
        let alpha = |x: usize, y: usize| picture[(y * 16 + x) * 4 + 3];
        for y in 0..16 {
            for x in 0..16 {
                let inside = (2..12).contains(&x) && (2..12).contains(&y);
                assert_eq!(alpha(x, y), if inside { alpha(5, 3) } else { 0 }, "pixel {x}, {y}");
            }
        }
        assert!(alpha(5, 3) > 0);
    }

    #[test]
    fn interfaces_are_painted_on_the_screen_and_on_panels_in_the_world() {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-interface-picture-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        registry.execute(&mut session, "project.new", &json!({ "path": dir })).unwrap();
        registry.execute(&mut session, "asset.create", &json!({ "kind": "interface", "folder": "", "name": "menu" })).unwrap();
        registry.execute(&mut session, "scene.new", &json!({})).unwrap();
        let mut painter = InterfacePictures::default();
        assert!(painter.screen(&mut session, 64, 48, &[]).is_none(), "a scene without interfaces has nothing to lay over its picture");

        let menu = json!({ "layout": "menu.bui", "visible": true, "order": 0 });
        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Menu", "components": { "interface": menu } })).unwrap();
        let screen = painter.screen(&mut session, 64, 48, &[]).unwrap();
        assert_eq!(screen.len(), 64 * 48 * 4);
        assert!(screen.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the menu shows on the screen");

        let panel = json!({ "layout": "menu.bui", "visible": true, "order": 0, "space": "world" });
        registry.execute(&mut session, "scene.object.create", &json!({ "name": "Sign", "components": { "interface": panel } })).unwrap();
        let camera = bayleaf_render::CameraView::framing(bayleaf_core::math::DVec3::ZERO, 2.0, 1.0);
        let items = painter.world(&mut session, &camera, &[]);
        assert_eq!(items.len(), 1, "one panel stands in the world");
        let picture = items[0].textures[0].as_ref().unwrap();
        assert!(picture.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "the panel shows the menu");
        std::fs::remove_dir_all(&dir).ok();
    }
}

//! The Camera Pictures a renderer drew, as egui textures, for the game's interfaces on the screen:
//! an image element naming a Camera Picture shows the texture its camera drew into this frame. The
//! textures are the renderer's own, registered with egui's renderer, so nothing is copied.

use std::collections::HashMap;

use bayleaf_render::pictures::PictureItem;
use bayleaf_render::{Renderer, wgpu};

use crate::game_interface::GameInterfaces;

/// The egui textures of the Camera Pictures of one renderer, by the image id each picture shows as.
#[derive(Default)]
pub struct PictureTextures {
    ids: HashMap<u64, egui::TextureId>,
}

impl PictureTextures {
    /// Points egui's textures at the pictures `pictures` (a frame's) that `renderer` drew, lets go
    /// of those no longer drawn, and has `interfaces` show them.
    pub fn update(&mut self, gpu: &egui_wgpu::RenderState, renderer: &Renderer, pictures: &[PictureItem], interfaces: &mut GameInterfaces) {
        let mut egui_renderer = gpu.renderer.write();
        let mut kept = HashMap::new();
        let mut shown = Vec::new();
        for picture in pictures {
            let Some(target) = renderer.picture(picture.image) else { continue };
            let id = match self.ids.remove(&picture.image) {
                Some(id) => {
                    egui_renderer.update_egui_texture_from_wgpu_texture(&gpu.device, target.view(), wgpu::FilterMode::Linear, id);
                    id
                }
                None => egui_renderer.register_native_texture(&gpu.device, target.view(), wgpu::FilterMode::Linear),
            };
            kept.insert(picture.image, id);
            shown.push((picture.path.clone(), id));
        }
        for (_, id) in self.ids.drain() {
            egui_renderer.free_texture(&id);
        }
        self.ids = kept;
        interfaces.set_pictures(shown);
    }
}

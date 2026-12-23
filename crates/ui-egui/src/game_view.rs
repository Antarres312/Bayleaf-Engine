//! Game view: the game as players see it, through the scene's first camera (or a view of everything
//! when the scene has none), with the game's state beside it. In play mode the pointer and mouse
//! buttons over the view go to the scripts. The toolbar's Size menu shows the game at an aspect
//! ratio or a resolution of its own (`crate::game_size`).
use crate::i18n::tl;

use std::collections::BTreeMap;

use bayleaf_render::{FrameOptions, RenderTarget, Renderer};
use serde_json::Value;

use crate::Editor;
use crate::theme::{self, ROW_HEIGHT};

/// How often saved values are read from the project while the game is not running.
const SAVED_REFRESH: std::time::Duration = std::time::Duration::from_secs(1);
/// Width of the state panel beside the view.
const STATE_WIDTH: f32 = 240.0;

/// Saved values as read from the project, or why they could not be.
type SavedRead = Result<BTreeMap<String, f64>, String>;

struct Gpu {
    renderer: Renderer,
    /// The drawing paths the renderer was made with: the project's, when it was made.
    paths: bayleaf_engine::DrawPaths,
    target: RenderTarget,
    texture: egui::TextureId,
    /// How egui samples the picture: pixel by pixel when it shows at a whole number of screen
    /// pixels per game pixel, smoothly otherwise.
    filter: bayleaf_render::wgpu::FilterMode,
    /// The Camera Pictures the renderer drew, for the game's interfaces.
    pictures: crate::picture_textures::PictureTextures,
}

pub(crate) struct GameView {
    gpu: Option<Gpu>,
    /// Shows the game's state beside the view.
    pub show_state: bool,
    /// Draws what scripts draw over the game while it plays (`crate::script_drawings`).
    pub show_drawings: bool,
    /// Saved values as the project held them when last read, outside play mode.
    saved: Option<(std::time::Instant, SavedRead)>,
    /// The picture's size in pixels when last drawn: the Scene view draws cameras' views to it.
    pub size: Option<(u32, u32)>,
    /// The game's screen: the size chosen, the scale, and the person's own sizes.
    pub sizes: crate::game_size::Sizes,
    /// Where the picture went when last drawn.
    pub placement: Option<crate::game_size::Placement>,
    /// The Frame Readout over the picture: its rows and the numbers shown.
    pub readout: crate::frame_readout::FrameReadout,
    /// The pointer as the game locked it: held while the view has the focus.
    pub pointer_lock: crate::pointer_lock::PointerLock,
    /// The Saves section: the slot chosen, and the slots as last listed.
    saves: crate::saves_section::Saves,
    /// The Camera Pictures left out of the frame last said in the console, so each is said once.
    pictures_left_out: Vec<String>,
}

impl Default for GameView {
    fn default() -> Self {
        Self {
            gpu: None,
            show_state: true,
            show_drawings: false,
            saved: None,
            size: None,
            sizes: crate::game_size::Sizes::default(),
            placement: None,
            readout: crate::frame_readout::FrameReadout::default(),
            pointer_lock: crate::pointer_lock::PointerLock::default(),
            saves: crate::saves_section::Saves::default(),
            pictures_left_out: Vec::new(),
        }
    }
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>) {
    let mut view = std::mem::take(&mut editor.game_view);
    let mut command = None;
    // The toolbar wraps in a narrow panel, so it never widens the view past the panel.
    ui.horizontal_wrapped(|ui| {
        command = crate::scene_view::play_controls(ui, &editor.session);
        ui.separator();
        ui.checkbox(&mut view.show_state, tl("State")).on_hover_text(tl("Show the game's values, each player's and the saved ones"));
        crate::frame_readout::toolbar(ui, editor, &mut view.readout);
        ui.separator();
        crate::game_size::toolbar(ui, &mut view.sizes, view.placement.as_ref());
        ui.separator();
        ui.checkbox(&mut view.show_drawings, tl("Script Drawings"))
            .on_hover_text(tl("Draw the lines, shapes and labels scripts draw over the game while it plays; the game itself never shows them"));
        if let Some(won) = editor.session.game_state().and_then(|s| s.outcome) {
            ui.separator();
            let text = if won { "Game won" } else { "Game lost" };
            let label = ui.label(egui::RichText::new(text).strong());
            // Said by screen readers when it appears, wherever the focus is.
            ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
        }
    });
    if let Some(command) = command {
        editor.dispatch(command, &Value::Null, None);
    }
    let area = ui.available_rect_before_wrap();
    let side = if view.show_state { STATE_WIDTH.min(area.width() * 0.45) } else { 0.0 };
    let view_rect = egui::Rect::from_min_max(area.min, egui::pos2(area.max.x - side, area.max.y));
    ui.scope_builder(egui::UiBuilder::new().max_rect(view_rect), |ui| {
        let placement = crate::game_size::place(ui.cursor().min, ui.available_size(), ui.ctx().pixels_per_point(), view.sizes.size(), view.sizes.scale());
        view.size = Some(placement.pixels);
        view.placement = Some(placement);
        match gpu {
            Some(gpu) => viewport(&mut view, editor, ui, gpu, &placement),
            None => {
                ui.label(tl("The game view needs the wgpu renderer, which is not available here."));
            }
        }
    });
    if view.show_state {
        let side_rect = egui::Rect::from_min_max(egui::pos2(view_rect.max.x + theme::GAP, area.min.y), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(side_rect), |ui| state_panel(&mut view, editor, ui));
    }
    ui.allocate_rect(area, egui::Sense::hover());
    editor.game_view = view;
}

/// Where a game's picture goes in the room `ui` has left, and its size in screen pixels. It starts
/// on a whole screen pixel and has as many pixels as it covers, so it shows one to one: between
/// pixels (as at 150% scaling) every edge of the game would blur.
pub fn picture_rect(ui: &egui::Ui) -> (egui::Rect, (u32, u32)) {
    let ppp = ui.ctx().pixels_per_point();
    let start = ui.cursor().min;
    let min = egui::pos2((start.x * ppp).ceil() / ppp, (start.y * ppp).ceil() / ppp);
    let room = (ui.available_size() - (min - start)).max(egui::vec2(16.0, 16.0));
    let (width, height) = ((room.x * ppp).floor().max(1.0) as u32, (room.y * ppp).floor().max(1.0) as u32);
    (egui::Rect::from_min_size(min, egui::vec2(width as f32, height as f32) / ppp), (width, height))
}

fn viewport(view: &mut GameView, editor: &mut Editor, ui: &mut egui::Ui, gpu: &egui_wgpu::RenderState, placement: &crate::game_size::Placement) {
    let (rect, (width, height)) = (placement.rect, placement.pixels);
    let t = theme::tokens(ui);
    // Bars around a picture that does not fill the view.
    if placement.rect != placement.room {
        ui.painter().rect_filled(placement.room, 0.0, t.backdrop);
    }
    // A size larger than this GPU draws is said, not drawn cut or stretched.
    let largest = gpu.device.limits().max_texture_dimension_2d;
    if width > largest || height > largest {
        let text = crate::i18n::tf("This GPU draws at most {largest} pixels on a side; choose a smaller size.", &[("largest", &largest.to_string())]);
        let label = ui.put(placement.room, egui::Label::new(egui::RichText::new(text).color(t.text)).wrap());
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
        return;
    }
    let size = rect.size();
    let zoom = placement.zoom;
    let filter =
        if zoom >= 1.0 && (zoom - zoom.round()).abs() < 1e-4 { bayleaf_render::wgpu::FilterMode::Nearest } else { bayleaf_render::wgpu::FilterMode::Linear };
    let samples = editor.view_samples();
    let paths = bayleaf_engine::draw_paths(&editor.session);
    let particles_as_sprites = paths.particles_as_sprites();
    let target = view.gpu.get_or_insert_with(|| {
        let target = RenderTarget::with_samples(&gpu.device, width, height, samples);
        let texture = gpu.renderer.write().register_native_texture(&gpu.device, target.view(), filter);
        let pictures = crate::picture_textures::PictureTextures::default();
        Gpu { renderer: Renderer::with_samples(&gpu.device, samples, &paths.makers()), paths: paths.clone(), target, texture, filter, pictures }
    });
    // Turning a drawing module on or off in Project Settings remakes the renderer with its paths.
    if target.paths != paths {
        target.renderer = Renderer::with_samples(&gpu.device, samples, &paths.makers());
        target.paths = paths;
    }
    let resized = target.target.size() != (width, height) || target.target.samples() != samples;
    if resized {
        target.target = RenderTarget::with_samples(&gpu.device, width, height, samples);
    }
    if resized || target.filter != filter {
        target.filter = filter;
        gpu.renderer.write().update_egui_texture_from_wgpu_texture(&gpu.device, target.target.view(), filter, target.texture);
    }
    let graphics = crate::project_settings::current(editor).graphics;
    let shadows = graphics.shadows();
    let effects = bayleaf_render::Effects { show: true, allowed: graphics.effects.render(), camera: bayleaf_render::camera_object(editor.session.scene()) };
    let scene = editor.session.scene();
    let camera = bayleaf_render::game_camera(scene, bayleaf_render::Viewport::new(width as f32, height as f32));
    let base = editor.session.script_dir();
    let allow = |path: &std::path::Path| Ok(path.to_path_buf());
    // The scene view's caches: both views draw the same files.
    let shared = &mut editor.scene_view;
    crate::game_fonts::give_fallback(ui.ctx(), &mut shared.assets);
    let mut assets = bayleaf_render::FileAssets::new(base, &mut shared.materials, &mut shared.assets, &allow);
    let options = FrameOptions { time: editor.session.play_time() as f32, shadows, effects, ..FrameOptions::DEFAULT };
    let gathering = std::time::Instant::now();
    let mut frame = {
        let mut posed = bayleaf_engine::animation::Posed::new(&mut assets, &editor.session);
        bayleaf_render::extract_with(scene, camera, options, &mut posed)
    };
    frame.hide_covered = graphics.hide_covered;
    graphics.reflect_scene(&mut frame);
    if let Some(particles) = editor.session.particles() {
        particles.add_to(&mut frame, scene, &mut assets, particles_as_sprites);
    }
    let extract = gathering.elapsed();
    // Interfaces standing in the world: drawn into their pictures, then on their panels. Where the
    // pointer meets one, its clicks are the panel's.
    let playing = editor.session.is_playing();
    let pointer = crate::world_interface::PointerInput::of(ui, rect);
    let view_parts = crate::world_interface::View {
        gpu,
        renderer: &mut target.renderer,
        camera: &frame.camera,
        pictures: &frame.pictures,
        pointer: &pointer,
        interactive: playing,
        rect,
    };
    let over_world_panel = editor.world_game.prepare(view_parts, &mut editor.session, &mut editor.game_interfaces, &mut frame.items);
    let drawing = std::time::Instant::now();
    target.renderer.render_after_pictures(&gpu.device, &gpu.queue, &target.target, &frame, || editor.world_game.pictures_drawn(gpu));
    target.pictures.update(gpu, &target.renderer, &frame.pictures, &mut editor.game_interfaces);
    // Cameras left out of drawing their pictures are said in the console, once while they stay out.
    if frame.pictures_left_out != view.pictures_left_out {
        for line in frame.pictures_left_out.iter().filter(|line| !view.pictures_left_out.contains(line)) {
            editor.session.log_line(bayleaf_engine::Level::Info, line.clone());
        }
        view.pictures_left_out = std::mem::take(&mut frame.pictures_left_out);
    }
    // The game's frame, for the profiler while it records.
    let stats = target.renderer.stats();
    // Scene Reflections wait for the scene to keep still after an edit, then are drawn again.
    if stats.scene_waiting {
        ui.ctx().request_repaint_after(bayleaf_render::SCENE_REFLECTION_SETTLE);
    }
    let drawn = bayleaf_engine::profiler::DrawnStats {
        extract,
        draw: drawing.elapsed(),
        draw_calls: stats.draw_calls,
        triangles: stats.triangles,
        mesh_bytes: stats.mesh_bytes,
        image_bytes: stats.image_bytes,
        hidden: stats.hidden,
        unsorted: stats.unsorted,
        gpu: stats.gpu_ms,
        gpu_timed: stats.gpu_timed,
    };
    editor.session.profile_drawn(drawn);
    // What the game keeps of the files it read, within the project's memory budgets.
    editor.session.keep_within_budgets(&mut editor.scene_view.assets);
    // And for the Frame Readout, while it shows.
    editor.session.profile_shown(ui.input(|i| i.time), drawn);

    let image = egui::Image::new(egui::load::SizedTexture::new(target.texture, size)).sense(egui::Sense::click_and_drag());
    let response = ui.put(rect, image);
    if view.show_drawings && playing {
        // The game's picture: what scripts draw shows over it whole, as the game draws it.
        let projector = crate::gizmo::Projector {
            view_proj: frame.camera.view_proj(),
            rect: response.rect,
            eye: frame.camera.position,
            origin: frame.camera.origin,
            depth: None,
        };
        let drawn = crate::script_drawings::this_frame(editor, ui.ctx());
        crate::script_drawings::paint(ui, &drawn, &projector, response.rect, crate::script_drawings::Drawer::Scripts);
    }
    // The world panels' elements, for assistive technology, where they show.
    editor.world_game.expose(ui);
    // The game's interfaces over it: answering the player while it plays, a preview before. Where
    // an element takes the pointer, its clicks are the interface's, not the game's.
    // Fingers on the view: the game's, or holding an on-screen control.
    // Both laid out at the game's size, then scaled with the picture.
    let scale = placement.interface_scale;
    let finger_pointer = playing && crate::game_interface::feed_touches_scaled(ui, response.rect, scale, &mut editor.session, &mut editor.game_interfaces);
    // The screen's interface follows the gamepad unless a world panel has it.
    let over_screen = if editor.world_game.has_keyboard() {
        editor.game_interfaces.without_pad(|cache| crate::game_interface::show_scaled(ui, response.rect, scale, &mut editor.session, cache, playing))
    } else {
        crate::game_interface::show_scaled(ui, response.rect, scale, &mut editor.session, &mut editor.game_interfaces, playing)
    };
    let over_interface = over_screen || over_world_panel;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, if playing { "Game view, playing" } else { "Game view" }));
    if response.clicked() {
        response.request_focus();
    }
    if playing {
        // A finger is no pointer when the Input Map says touch does not stand in for the mouse.
        let pointer = response.hover_pos().filter(|_| !finger_pointer).map(|p| {
            let local = (p - response.rect.min) / response.rect.size();
            [local.x * 2.0 - 1.0, 1.0 - local.y * 2.0]
        });
        let buttons = ui.input(|i| u8::from(i.pointer.primary_down()) | u8::from(i.pointer.secondary_down()) << 1 | u8::from(i.pointer.middle_down()) << 2);
        // Buttons count only while the pointer is over the view, and not over the interface.
        editor.session.set_pointer(pointer, if pointer.is_some() && !over_interface { buttons } else { 0 });
        editor.session.set_pointer_over_interface(over_interface);
        // The wheel too: a list on the interface scrolls by it instead.
        if pointer.is_some() && !over_interface {
            editor.session.add_wheel(ui.input(crate::wheel_notches));
        }
        // A pointer the game locked is held while the view has the focus.
        view.pointer_lock.hold(ui.ctx(), &mut editor.session, response.rect, response.has_focus(), pointer.is_some());
        ui.ctx().request_repaint();
    } else {
        // Before play the view shows where the game starts; say how to run it.
        let hint = "Press Play (Ctrl+P) to run the game here";
        let galley = ui.painter().layout_no_wrap(hint.to_owned(), egui::FontId::proportional(14.0), t.text);
        let at = response.rect.center_bottom() - egui::vec2(galley.size().x / 2.0, galley.size().y + 24.0);
        let back = egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(10.0, 6.0));
        ui.painter().rect_filled(back, f32::from(theme::RADIUS), t.panel);
        ui.painter().galley(at, galley, t.text);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, 0.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    crate::frame_readout::paint(ui, &editor.session, &mut view.readout, response.rect);
}

/// The game's values, each player's and the saved ones, as name and number rows.
fn state_panel(view: &mut GameView, editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    let state = editor.session.game_state();
    let saved = match &state {
        Some(state) => Ok(state.saved.clone()),
        None => {
            if view.saved.as_ref().is_none_or(|(read, _)| read.elapsed() >= SAVED_REFRESH) {
                view.saved = Some((std::time::Instant::now(), bayleaf_engine::saved::read_saved(&editor.session)));
            }
            view.saved.as_ref().map_or_else(|| Ok(BTreeMap::new()), |(_, saved)| saved.clone())
        }
    };
    let mut clear = false;
    egui::ScrollArea::vertical().id_salt("game state").auto_shrink([false, false]).show(ui, |ui| {
        theme::headed(t, "Game").show(ui, |ui| match &state {
            Some(state) => values(ui, t, "Game", &state.game),
            None => muted(ui, t, "The game's values appear here while it plays."),
        });
        ui.add_space(theme::SECTION_GAP);
        theme::headed(t, "Players").show(ui, |ui| match &state {
            Some(state) if state.players.is_empty() => muted(ui, t, "No player values yet."),
            Some(state) => {
                for (id, player) in &state.players {
                    let name = editor.session.scene().name(*id).unwrap_or("Player").to_owned();
                    ui.label(egui::RichText::new(&name).color(t.text_muted));
                    values(ui, t, &name, player);
                }
            }
            None => muted(ui, t, "Each player's values appear here while the game plays."),
        });
        ui.add_space(theme::SECTION_GAP);
        theme::headed(t, "Saved").show(ui, |ui| {
            match &saved {
                Ok(saved) => values(ui, t, "Saved", saved),
                Err(problem) => {
                    ui.add(
                        egui::Label::new(egui::RichText::new(crate::i18n::tf("Not read: {problem}", &[("problem", &problem.to_string())])).color(t.text))
                            .wrap(),
                    );
                }
            }
            if editor.session.project_dir().is_none() {
                crate::hint::info(ui, tl("Saved values"), tl("Saved values are kept only in a project."));
            }
            let any = saved.as_ref().is_ok_and(|s| !s.is_empty());
            let button = ui.add_enabled(any, egui::Button::new(tl("Clear Saved Values"))).on_hover_text(tl("Forget what the game saved in this project"));
            clear = button.clicked();
        });
        ui.add_space(theme::SECTION_GAP);
        crate::saves_section::show(&mut view.saves, editor, ui);
    });
    if clear && editor.dispatch("game.saved.clear", &Value::Null, None).is_some() {
        view.saved = None;
    }
}

/// One row per value: the name, then the number. Rows say both to screen readers.
fn values(ui: &mut egui::Ui, t: &theme::Tokens, group: &str, values: &BTreeMap<String, f64>) {
    if values.is_empty() {
        muted(ui, t, "Nothing set yet.");
        return;
    }
    for (name, value) in values {
        let text = format_value(*value);
        let row = ui.horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT - 6.0);
            ui.label(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(&text).monospace()));
        });
        let label = format!("{name} {text}, {group}");
        ui.ctx().accesskit_node_builder(row.response.id, |node| node.set_label(label));
    }
}

fn muted(ui: &mut egui::Ui, t: &theme::Tokens, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(t.text_muted)).wrap());
}

/// A number as people write it: whole numbers without a fraction, others to three places.
fn format_value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 { format!("{value:.0}") } else { format!("{value:.3}") }
}

//! Bayleaf Engine player: opens a project (or one scene, or the game exported beside it) and runs
//! its game in a window, with no editor around it. The game sees the keyboard and the mouse; F11 switches full screen.
//!
//! A library as well as the program: a game exported in native mode builds its own player that
//! calls [`run`] with the Rust scripts built into it, and built for the web (`cargo xtask
//! web-player`) it is the web player, which starts in a page from [`web`].

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::path::{Path, PathBuf};

use bayleaf_engine::render::{self, FrameOptions, RenderTarget, Renderer};
use bayleaf_engine::{CommandRegistry, Level, Session};
use eframe::egui;
use eframe::egui_wgpu;
use serde_json::json;

#[cfg(not(target_arch = "wasm32"))]
#[derive(clap::Parser)]
#[command(name = "bayleaf-player", version, about = "Runs a Bayleaf Engine game")]
struct Args {
    /// A project (.bproject file or its folder) or a scene (.bscene) to run. Without it, the game
    /// exported beside this program (its `game` folder).
    game: Option<PathBuf>,
    /// Start in full screen.
    #[arg(long)]
    fullscreen: bool,
    /// Record each frame's times by part and write them to this file (JSON) when the game closes.
    #[arg(long)]
    profile: Option<PathBuf>,
    /// Show the Frame Readout over the game: the frame rate and what a frame takes, every row.
    #[arg(long)]
    frame_readout: bool,
}

/// Script errors shown over the game at most.
const SHOWN_ERRORS: usize = 6;

struct Gpu {
    renderer: Renderer,
    target: RenderTarget,
    texture: egui::TextureId,
    /// The Camera Pictures the renderer drew, for the game's interfaces.
    pictures: bayleaf_ui_egui::picture_textures::PictureTextures,
}

struct Player {
    session: Session,
    materials: render::MaterialLibrary,
    assets: render::assets::AssetCache,
    gpu: Option<Gpu>,
    /// Why the game cannot run, shown instead of it.
    failure: Option<String>,
    fullscreen: bool,
    gamepads: bayleaf_ui_egui::gamepad::Gamepads,
    /// The game's interfaces over the picture.
    interfaces: bayleaf_ui_egui::game_interface::GameInterfaces,
    /// The game's interfaces standing in the world.
    world: bayleaf_ui_egui::world_interface::WorldInterfaces,
    /// The Frame Readout over the game, when the launch option asks for it.
    readout: Option<bayleaf_ui_egui::frame_readout::FrameReadout>,
    /// The pointer as the game locked it.
    pointer_lock: bayleaf_ui_egui::pointer_lock::PointerLock,
    /// Where the profile goes when the game closes, if one is recorded.
    #[cfg(not(target_arch = "wasm32"))]
    profile: Option<PathBuf>,
    /// How shadows are drawn, from the project's graphics settings.
    shadows: render::ShadowSettings,
    /// Leaves out shapes hidden behind others (Project Settings > Graphics > Hide Covered Shapes).
    hide_covered: bool,
    /// Shiny surfaces reflect a picture of the whole scene (Project Settings > Graphics > Scene
    /// Reflections).
    scene_reflections: bool,
    /// Pixels a side of their pictures (Project Settings > Graphics > Scene Reflections).
    scene_reflection_size: u32,
    /// The shiny objects seen best reflect pictures of their own (Project Settings > Graphics >
    /// Object Reflections), and pixels a side of those pictures.
    object_reflections: bool,
    object_reflection_size: u32,
    /// Samples per pixel asked for (Project Settings > Graphics > Antialiasing).
    samples: u32,
    /// The post-processing effects the project lets the game use.
    effects: render::EffectsAllowed,
}

/// Opens `game` and starts play mode. Returns the window title.
fn open(registry: &CommandRegistry, session: &mut Session, game: &Path) -> Result<String, String> {
    let is_scene = game.extension().is_some_and(|e| e == "bscene");
    let opened = if is_scene {
        registry.execute(session, "scene.open", &json!({ "path": game }))
    } else {
        registry.execute(session, "project.open", &json!({ "path": game }))
    };
    let opened = opened.map_err(|e| format!("Cannot open {}: {e}", game.display()))?;
    // A player built without a module the game uses would leave part of it out: say so instead.
    let missing: Vec<&str> = bayleaf_engine::modules::missing_from_build(session).iter().map(|m| m.id).collect();
    if !missing.is_empty() {
        return Err(format!(
            "This player was built without {}, which the game uses; export the game again, and the export picks a player that has them.",
            bayleaf_engine::modules::names(&missing)
        ));
    }
    // Scripts run the way the game was exported: interpreted, or compiled to machine code.
    let mode = bayleaf_engine::export::chosen_mode(session, bayleaf_engine::export::Platform::current());
    registry.execute(session, "play.start", &json!({ "scripts": mode.runtime() })).map_err(|e| format!("The game cannot start: {e}"))?;
    tell_installed(session);
    let title = opened.get("name").and_then(serde_json::Value::as_str).map(str::to_owned);
    Ok(title.unwrap_or_else(|| game.file_stem().map_or_else(|| "Bayleaf game".to_owned(), |s| s.to_string_lossy().into_owned())))
}

/// Says in the game's console (and on the terminal) which packs installed after the game it found,
/// and which packs it does not open and why, so a refused pack is never quietly left out.
fn tell_installed(session: &mut Session) {
    let Some(survey) = bayleaf_engine::installed::kept() else { return };
    for pack in survey.found.iter().filter(|p| p.added || p.updated) {
        let what = if pack.added { "an added pack" } else { "an update" };
        let scenes = if pack.scenes.is_empty() { String::new() } else { format!(", with the scenes {}", pack.scenes.join(", ")) };
        session.log_line(Level::Info, format!("Found {what}: {} version {}{scenes}.", pack.name, pack.version));
    }
    for refused in &survey.refused {
        let file = refused.file.file_name().map_or_else(|| refused.file.display().to_string(), |n| n.to_string_lossy().into_owned());
        let text = format!("The game does not open the pack {file}: {}.", refused.reason.trim_end_matches('.'));
        eprintln!("{text}");
        session.log_line(Level::Error, text);
    }
    for name in &survey.missing {
        session.log_line(Level::Error, format!("The pack {name}, which the game was exported with, is not in its packs folder."));
    }
}

impl Player {
    fn frame(&mut self, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if let Some(failure) = &self.failure {
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new(failure).size(16.0)));
            return;
        }
        let Some(gpu) = gpu else {
            ui.centered_and_justified(|ui| ui.label("The player needs a graphics adapter that wgpu can use, and none was found."));
            return;
        };
        let (rect, (width, height)) = bayleaf_ui_egui::picture_rect(ui);
        let size = rect.size();

        // Input, then one step of the game.
        let mut keys = ctx.input(bayleaf_ui_egui::held_keys);
        // F11 belongs to the player: it switches full screen.
        keys.remove("F11");
        // Esc frees a pointer the game locked.
        self.pointer_lock.begin_frame(&ctx, &mut self.session, &mut keys);
        self.session.set_keys(keys);
        let pad = self.gamepads.read();
        self.interfaces.set_pad(pad.as_ref());
        self.session.set_pad(pad);
        self.session.set_pad_vibrates(self.gamepads.can_vibrate());
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.session.tick(dt);
        // A vibration the game asked for, where the gamepad can.
        if let Some(asked) = self.session.take_vibration() {
            self.gamepads.vibrate(asked.strong, asked.weak, asked.seconds);
        }
        if !self.session.is_playing() {
            // A script stopped the game, or play mode ended with an error.
            self.failure = Some("The game stopped.".to_owned());
        }

        if self.gpu.is_none() {
            // The project's count, or the most this GPU has below it.
            self.samples = render::usable_samples(self.samples, &render::supported_samples(&gpu.adapter, &gpu.device));
        }
        let samples = self.samples;
        let view = self.gpu.get_or_insert_with(|| {
            let target = RenderTarget::with_samples(&gpu.device, width, height, samples);
            let texture = gpu.renderer.write().register_native_texture(&gpu.device, target.view(), render::wgpu::FilterMode::Nearest);
            let renderer = Renderer::with_samples(&gpu.device, samples, &bayleaf_engine::draw_paths(&self.session).makers());
            Gpu { renderer, target, texture, pictures: Default::default() }
        });
        if view.target.size() != (width, height) {
            view.target = RenderTarget::with_samples(&gpu.device, width, height, samples);
            gpu.renderer.write().update_egui_texture_from_wgpu_texture(&gpu.device, view.target.view(), render::wgpu::FilterMode::Nearest, view.texture);
        }
        let scene = self.session.scene();
        let camera = render::game_camera(scene, render::Viewport::new(width as f32, height as f32));
        let allow = |path: &Path| Ok(path.to_path_buf());
        bayleaf_ui_egui::game_fonts::give_fallback(ui.ctx(), &mut self.assets);
        let mut assets = render::FileAssets::new(self.session.script_dir(), &mut self.materials, &mut self.assets, &allow);
        // The game camera's own post-processing, else the scene's, as the project allows.
        let effects = render::Effects { show: true, allowed: self.effects, camera: render::camera_object(scene) };
        let options = FrameOptions { time: self.session.play_time() as f32, shadows: self.shadows, effects, ..FrameOptions::DEFAULT };
        let gathering = bayleaf_core::time::Instant::now();
        let mut frame = {
            let mut posed = bayleaf_engine::animation::Posed::new(&mut assets, &self.session);
            render::extract_with(scene, camera, options, &mut posed)
        };
        frame.hide_covered = self.hide_covered;
        frame.scene_reflections = self.scene_reflections;
        frame.scene_reflection_size = self.scene_reflection_size;
        frame.object_reflections = self.object_reflections;
        frame.object_reflection_size = self.object_reflection_size;
        if let Some(particles) = self.session.particles() {
            let as_sprites = bayleaf_engine::draw_paths(&self.session).particles_as_sprites();
            particles.add_to(&mut frame, scene, &mut assets, as_sprites);
        }
        let extract = gathering.elapsed();
        // Interfaces standing in the world, answering the pointer where it meets them.
        let pointer = bayleaf_ui_egui::world_interface::PointerInput::of(ui, rect);
        let parts = bayleaf_ui_egui::world_interface::View {
            gpu,
            renderer: &mut view.renderer,
            camera: &frame.camera,
            pictures: &frame.pictures,
            pointer: &pointer,
            interactive: true,
            rect,
        };
        let over_world_panel = self.world.prepare(parts, &mut self.session, &mut self.interfaces, &mut frame.items);
        let drawing = bayleaf_core::time::Instant::now();
        view.renderer.render_after_pictures(&gpu.device, &gpu.queue, &view.target, &frame, || self.world.pictures_drawn(gpu));
        view.pictures.update(gpu, &view.renderer, &frame.pictures, &mut self.interfaces);
        let stats = view.renderer.stats();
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
        self.session.profile_drawn(drawn);
        // What the game keeps of the files it read, within the project's memory budgets.
        self.session.keep_within_budgets(&mut self.assets);
        // And for the Frame Readout, while it shows.
        self.session.profile_shown(ctx.input(|i| i.time), drawn);

        let image = egui::Image::new(egui::load::SizedTexture::new(view.texture, size)).sense(egui::Sense::click_and_drag());
        let response = ui.put(rect, image);
        self.world.expose(ui);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Game view"));
        // Fingers on the view: the game's, or holding an on-screen control.
        let finger_pointer = bayleaf_ui_egui::game_interface::feed_touches(ui, response.rect, &mut self.session, &mut self.interfaces);
        // The screen's interface follows the gamepad unless a world panel has it.
        let over_screen = if self.world.has_keyboard() {
            self.interfaces.without_pad(|cache| bayleaf_ui_egui::game_interface::show(ui, response.rect, &mut self.session, cache, true))
        } else {
            bayleaf_ui_egui::game_interface::show(ui, response.rect, &mut self.session, &mut self.interfaces, true)
        };
        let over_interface = over_screen || over_world_panel;
        // A finger is no pointer when the Input Map says touch does not stand in for the mouse.
        let pointer = response.hover_pos().filter(|_| !finger_pointer).map(|p| {
            let local = (p - response.rect.min) / response.rect.size();
            [local.x * 2.0 - 1.0, 1.0 - local.y * 2.0]
        });
        let buttons = ctx.input(|i| u8::from(i.pointer.primary_down()) | u8::from(i.pointer.secondary_down()) << 1 | u8::from(i.pointer.middle_down()) << 2);
        // Clicks on the interface are not the game's.
        self.session.set_pointer(pointer, if pointer.is_some() && !over_interface { buttons } else { 0 });
        self.session.set_pointer_over_interface(over_interface);
        // The wheel too: a list on the interface scrolls by it instead.
        if pointer.is_some() && !over_interface {
            self.session.add_wheel(ctx.input(bayleaf_ui_egui::wheel_notches));
        }
        // A pointer the game locked is held while the window has the focus.
        self.pointer_lock.hold(&ctx, &mut self.session, response.rect, true, pointer.is_some());
        self.paint_errors(ui, response.rect);
        if let Some(readout) = &mut self.readout {
            bayleaf_ui_egui::frame_readout::paint(ui, &self.session, readout, response.rect);
        }
        ctx.request_repaint();
    }

    /// The latest script errors, over the bottom of the game, so a broken script is not silent.
    fn paint_errors(&self, ui: &egui::Ui, rect: egui::Rect) {
        let errors: Vec<&str> = self.session.console().iter().rev().filter(|l| l.level == Level::Error).take(SHOWN_ERRORS).map(|l| l.text.as_str()).collect();
        if errors.is_empty() {
            return;
        }
        let text = errors.into_iter().rev().collect::<Vec<_>>().join("\n");
        let font = egui::FontId::monospace(13.0);
        let galley = ui.painter().layout(text, font, egui::Color32::from_rgb(0xff, 0xd8, 0xd2), rect.width() - 32.0);
        let panel = egui::Rect::from_min_size(rect.left_bottom() + egui::vec2(8.0, -galley.size().y - 24.0), galley.size() + egui::vec2(16.0, 16.0));
        ui.painter().rect_filled(panel, 3.0, egui::Color32::from_rgba_unmultiplied(0x30, 0x08, 0x08, 0xe0));
        ui.painter().galley(panel.min + egui::vec2(8.0, 8.0), galley, egui::Color32::WHITE);
    }
}

impl eframe::App for Player {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let gpu = frame.wgpu_render_state();
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |ui| self.frame(ui, gpu));
        #[cfg(target_arch = "wasm32")]
        {
            web::wake_sound(&mut self.session, ui.ctx());
            web::keep_saved(&mut self.session, ui.ctx());
            web::frame_done();
        }
    }

    /// The player keeps nothing of its own between runs: a game site serves many games from one
    /// address, whose browser storage holds only each game's saved values.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    /// Writes the recorded profile, if one was asked for.
    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self) {
        let Some(path) = &self.profile else { return };
        let registry = CommandRegistry::with_builtins();
        let written = registry
            .execute(&mut self.session, "profile.frames", &json!({}))
            .map_err(|e| e.to_string())
            .and_then(|frames| serde_json::to_string_pretty(&frames).map_err(|e| e.to_string()))
            .and_then(|text| std::fs::write(path, text).map_err(|e| e.to_string()));
        if let Err(problem) = written {
            eprintln!("could not write the profile to {}: {problem}", path.display());
        }
    }
}

impl Player {
    /// The player for an opened game, drawn as the project's graphics settings say.
    /// With `readout`, the Frame Readout shows over the game, every row.
    fn new(mut session: Session, failure: Option<String>, fullscreen: bool, profile: Option<PathBuf>, readout: bool) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = profile;
        let readout = readout.then(|| {
            let _ = CommandRegistry::with_builtins().execute(&mut session, "profile.readout", &json!({ "show": true }));
            bayleaf_ui_egui::frame_readout::FrameReadout::every_row()
        });
        let graphics = bayleaf_engine::project_cmds::settings_of(&session).graphics;
        let (shadows, effects, samples) = (graphics.shadows(), graphics.effects.render(), graphics.samples());
        Player {
            session,
            materials: render::MaterialLibrary::default(),
            assets: render::assets::AssetCache::default(),
            gpu: None,
            gamepads: bayleaf_ui_egui::gamepad::Gamepads::default(),
            interfaces: bayleaf_ui_egui::game_interface::GameInterfaces::default(),
            world: bayleaf_ui_egui::world_interface::WorldInterfaces::default(),
            readout,
            pointer_lock: bayleaf_ui_egui::pointer_lock::PointerLock::default(),
            shadows,
            hide_covered: graphics.hide_covered,
            scene_reflections: graphics.scene_reflections,
            scene_reflection_size: graphics.scene_reflection_size,
            object_reflections: graphics.object_reflections,
            object_reflection_size: graphics.object_reflection_size,
            samples,
            effects,
            failure,
            fullscreen,
            #[cfg(not(target_arch = "wasm32"))]
            profile,
        }
    }
}

/// The window icon the project chooses (`settings.game.icon`), if it reads as an image.
#[cfg(not(target_arch = "wasm32"))]
fn game_icon(session: &Session) -> Option<egui::IconData> {
    let icon = bayleaf_engine::project_cmds::settings_of(session).game.icon;
    if icon.is_empty() {
        return None;
    }
    let image = render::assets::load_image(&session.script_dir().join(icon)).ok()?;
    Some(egui::IconData { rgba: image.rgba, width: image.width, height: image.height })
}

/// Runs the game given on the command line, or the one exported beside this program. `natives` are
/// the scripts built into this program (native mode), each by the module path it stands for in
/// the game (`scripts/mover.wasm`); the plain player has none.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(natives: Vec<(PathBuf, bayleaf_engine::NativeScript)>) -> anyhow::Result<()> {
    run_game(natives, None)
}

/// [`run`] for a game whose files (`game.pack`) are `embedded` in the program: a native player
/// built for it.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_game(natives: Vec<(PathBuf, bayleaf_engine::NativeScript)>, embedded: Option<&'static [u8]>) -> anyhow::Result<()> {
    use anyhow::Context;
    use clap::Parser;

    // The export check looks for this build's formats mark in the program: keep it there.
    std::hint::black_box(&bayleaf_engine::export::FORMATS);
    std::hint::black_box(&bayleaf_engine::modules::BUILT_MARK);
    let args = Args::parse();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    session.set_sound(true);
    // What scripts draw is for the editor's views; a game keeps none.
    session.set_script_drawings(false);
    // A game, not a script being made: visual scripts load without trace points.
    session.set_script_tracing(false);
    if args.profile.is_some() {
        let _ = registry.execute(&mut session, "profile.start", &json!({}));
    }
    session.set_native_scripts(natives);
    let game = match args.game.clone() {
        Some(game) => Ok(game),
        None => std::env::current_exe()
            .map_err(|e| format!("Cannot find this program: {e}"))
            .and_then(|program| bayleaf_engine::export::packaged_game(&program, embedded).map_err(|e| format!("Give a project or scene to run; {e}"))),
    };
    // A game that cannot start shows why in its window (and on the console), rather than closing
    // with nothing said.
    let (title, failure) = match game.and_then(|game| open(&registry, &mut session, &game)) {
        Ok(title) => (title, None),
        Err(e) => {
            eprintln!("{e}");
            ("Bayleaf game".to_owned(), Some(format!("The game cannot start.\n\n{e}")))
        }
    };
    let failed = failure.is_some();

    let mut viewport = egui::ViewportBuilder::default().with_title(&title).with_inner_size([1280.0, 720.0]).with_fullscreen(args.fullscreen);
    // The game's own icon (Project Settings), else the engine's.
    if let Some(icon) = game_icon(&session) {
        viewport = viewport.with_icon(icon);
    } else if let Some(icon) = bayleaf_ui_egui::brand::window_icon() {
        viewport = viewport.with_icon(egui::IconData { rgba: icon.rgba, width: icon.size, height: icon.size });
    }
    let options = eframe::NativeOptions { viewport, persist_window: false, wgpu_options: bayleaf_ui_egui::wgpu_configuration(), ..Default::default() };
    let player = Player::new(session, failure, args.fullscreen, args.profile.clone(), args.frame_readout);
    eframe::run_native("Bayleaf Player", options, Box::new(move |_| Ok(Box::new(player) as Box<dyn eframe::App>)))
        .map_err(|e| anyhow::anyhow!("could not open the game window: {e}"))
        .context(title)?;
    if failed {
        anyhow::bail!("the game could not start");
    }
    Ok(())
}

#[cfg(any(target_arch = "wasm32", test))]
mod access;
#[cfg(target_arch = "wasm32")]
pub mod web;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_readout_launch_option_shows_it_with_every_row() {
        let plain = Player::new(Session::default(), None, false, None, false);
        assert!(plain.readout.is_none() && !plain.session.profiler().is_watching(), "without the option nothing is gathered");
        let player = Player::new(Session::default(), None, false, None, true);
        assert!(player.session.profiler().is_watching(), "the engine gathers the readout's numbers");
        let rows = player.readout.map(|r| r.rows).unwrap_or_default();
        assert!(rows.draw_calls && rows.gpu && rows.memory, "every row shows: {rows:?}");
    }
}

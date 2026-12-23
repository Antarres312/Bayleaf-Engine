//! Scene view: the scene rendered with wgpu from an orbiting editor camera.
//!
//! Mouse: drag to select an area (Shift+drag adds to the selection; Escape drops it), click to
//! select (Shift+click adds, Ctrl+click adds or takes out), Alt+drag to orbit (Alt+Shift+drag pans),
//! middle-drag to pan, scroll to zoom. The right button does what Preferences > Scene View chooses:
//! first person flies (the mouse turns the view where it stands, W, A, S and D move, Q and E move
//! down and up, Shift moves faster and the wheel sets the speed); turntable orbits, and pans with
//! Shift.
//! Keyboard, with the view focused: arrows orbit, Shift+arrows pan, +/− zoom, F frames the selection;
//! the palette's tools: W Move, E Rotate, R Scale, T Bounds, C Edit Collider, B Paint Tiles, X Erase
//! Tiles, I Pick Tile; the view palette's drawing modes 1 to 6 and overlays Shift with a letter (see
//! [`crate::view_palette`]); Ctrl+1 to Ctrl+9 go to the views the scene keeps (the Views menu).
//! While the Move tool drags, V held snaps the objects' nearest corner to the corner of another
//! object under the pointer, and with Snap to Surfaces the middle dot lays them on the surface under
//! it (see [`crate::placing`]).
//! In 2D the view looks straight at the XY plane without perspective: dragging and arrows pan.

use crate::i18n::tl;
use bayleaf_core::math::{DVec3, Vec2, Vec3};
use bayleaf_render::{CameraView, FrameOptions, RenderTarget, Renderer};

use crate::theme;
use crate::{Editor, gizmo};

/// Camera that circles a target point. The editor's own view, not saved in the scene.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Orbit {
    pub target: DVec3,
    /// Radians around +Y.
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    pub distance: f32,
    /// 2D: straight at the XY plane, without perspective; the yaw and pitch wait for 3D.
    pub flat: bool,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { target: DVec3::ZERO, yaw: 0.75, pitch: 0.45, distance: 8.0, flat: false }
    }
}

/// Half the height a 3D view shows at its target, per unit of distance (its field of view is 50°),
/// so 2D shows as much as 3D did.
const FLAT_SCALE: f32 = 0.466;

const PITCH_LIMIT: f32 = 1.55;

impl Orbit {
    /// From the target to the eye.
    fn offset(&self) -> Vec3 {
        if self.flat {
            return Vec3::Z * self.distance;
        }
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cp * sy, sp, cp * cy) * self.distance
    }

    pub fn eye(&self) -> DVec3 {
        self.target + self.offset().as_dvec3()
    }

    /// The view, measured from the eye so it stays exact far from the world's centre.
    pub fn view(&self, aspect: f32) -> CameraView {
        if self.flat {
            return CameraView::flat(self.target, self.distance * FLAT_SCALE, aspect);
        }
        CameraView::look_at_world(self.eye(), self.target, 50.0, aspect)
    }

    /// Turns the view around the target; in 2D it stays facing the plane.
    pub fn rotate(&mut self, yaw: f32, pitch: f32) {
        if self.flat {
            return;
        }
        self.yaw = (self.yaw + yaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + pitch).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Moves the target across the screen; `delta` is in fractions of the view height.
    pub fn pan(&mut self, delta: Vec2) {
        let forward = (-self.offset()).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let scale = self.distance * 0.9;
        self.target += ((-right * delta.x + up * delta.y) * scale).as_dvec3();
    }

    /// Turns the view where the eye stands, first person; in 2D it stays facing the plane.
    pub fn look(&mut self, yaw: f32, pitch: f32) {
        if self.flat {
            return;
        }
        let eye = self.eye();
        self.rotate(yaw, pitch);
        self.target = eye - self.offset().as_dvec3();
    }

    /// Moves the eye and the target together by `by`: right, up and forward from the view, with
    /// up the world's. In 2D forward is up the plane too.
    pub fn fly(&mut self, by: Vec3) {
        let step = if self.flat {
            Vec3::new(by.x, by.y + by.z, 0.0)
        } else {
            let forward = (-self.offset()).normalize_or(Vec3::NEG_Z);
            let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
            right * by.x + Vec3::Y * by.y + forward * by.z
        };
        self.target += step.as_dvec3();
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.05, 10_000.0);
    }

    /// Looks at a sphere of `radius` around `center` from the current direction.
    pub fn frame(&mut self, center: DVec3, radius: f32) {
        self.target = center;
        self.distance = radius.max(0.5) * 2.6 + 1.0;
    }
}

struct GpuView {
    renderer: Renderer,
    /// The drawing paths the renderer was made with: the project's, when it was made.
    paths: bayleaf_engine::DrawPaths,
    target: RenderTarget,
    texture: egui::TextureId,
    /// The selected camera's view, shown in a corner of the scene view.
    preview: Option<(RenderTarget, egui::TextureId)>,
    /// What covers what in the picture, read back for the overlays.
    depth: bayleaf_render::DepthReader,
}

/// Most texels on the longer side of the depth picture the overlays are tested against.
const DEPTH_PICTURE_SIDE: u32 = 640;

#[derive(Default)]
pub(crate) struct SceneView {
    pub orbit: Orbit,
    /// What the view draws over the scene (the view palette's overlays).
    pub overlays: crate::view_palette::Overlays,
    /// How the view draws the scene (the view palette's drawing mode).
    pub mode: bayleaf_render::DrawMode,
    /// The view palette is shown (the toolbar's View Palette button).
    pub palette_shown: bool,
    /// While a cutscene is open: the view looks through the camera it cuts to at the Keyframes
    /// panel's playhead (Cut Camera).
    pub through_cut: bool,
    /// The selected emitter's particles while the game is not playing, paused or not.
    pub(crate) preview: bayleaf_engine::particles::Particles,
    preview_paused: bool,
    /// When the preview last moved on.
    preview_at: Option<std::time::Instant>,
    gpu: Option<GpuView>,
    /// The frame (its [`bayleaf_render::frame_key`]) the last depth picture was asked for.
    depth_asked: Option<u64>,
    framed_once: bool,
    /// Back was pressed with the open prefab changed: the bar asks what to do with the changes.
    pub(crate) asking_back: bool,
    /// Compiled material graphs; the one open in the graph editor shows unsaved changes live.
    pub materials: bayleaf_render::MaterialLibrary,
    /// Loaded images and models.
    pub assets: bayleaf_render::assets::AssetCache,
    /// When the view first drew, for the Time node of animated materials.
    started: Option<std::time::Instant>,
    /// What dragging a handle on the selected object does.
    pub tool: gizmo::Tool,
    /// A handle being dragged.
    gizmo_drag: Option<gizmo::Drag>,
    /// The object under a script dragged from the Project panel, outlined as where it would go.
    script_target: Option<bayleaf_core::StableId>,
    /// The last cell a paint stroke on a tile map reached.
    tile_stroke: Option<[i32; 2]>,
    /// The palette's Edit Collider tool is chosen.
    pub(crate) collider_edit: bool,
    /// The palette's Pick Tile tool is chosen: a click on a cell takes its tile for the brush.
    pub(crate) picking_tile: bool,
    /// A collider grip being dragged.
    pub(crate) collider_drag: Option<crate::scene_tools::ColliderDrag>,
    /// The palette's Edit Spline tool is chosen.
    pub(crate) spline_edit: bool,
    /// A Spline grip being dragged.
    pub(crate) spline_drag: Option<crate::spline_tool::SplineDrag>,
    /// The Spline grip held or under the pointer: its point and part.
    pub(crate) spline_lit: Option<(usize, crate::spline_tool::Part)>,
    /// The palette's Bounds tool is chosen.
    pub(crate) bounds_tool: bool,
    /// A Bounds tool grip, or the inside of its face, being dragged.
    pub(crate) bounds_drag: Option<crate::bounds_tool::BoundsDrag>,
    /// A border line of a sprite cut in nine being dragged (with the Bounds tool, in 2D).
    pub(crate) slice_drag: Option<crate::slice_tool::SliceDrag>,
    /// The palette's ground brush in use (Sculpt Terrain, Paint Terrain or Paint Scatter).
    pub(crate) terrain_tool: Option<crate::terrain_brush::Kind>,
    /// A ground brush stroke being dragged.
    pub(crate) terrain_stroke: Option<crate::terrain_brush::Stroke>,
    /// The palette's plugin tool in use: its plugin and its name.
    pub(crate) plugin_tool: Option<(String, String)>,
    /// A plugin tool's press, drag and release going on, and where the pointer last was for it.
    pub(crate) plugin_stroke: Option<egui::Pos2>,
    /// Where the pointer last hovered for a plugin tool that follows it.
    pub(crate) plugin_hover: Option<egui::Pos2>,
    /// The right button went down on the view and is held: the view flies, and W, A, S, D, Q and E
    /// move it instead of picking tools.
    pub(crate) flying: bool,
    /// How fast flying goes, as a share of [`FLY_SPEED`]; 0 until the wheel first changes it.
    fly_speed: f32,
    /// A selection rectangle being drawn (a left drag).
    area_drag: Option<crate::area_select::AreaDrag>,
    /// What the last selection rectangle selected, and when (the hint says it for a while, and
    /// screen readers hear it).
    said: Option<(String, f64)>,
    /// The shiny objects the last frame drawn reflected Scene Reflections or a volume's pictures,
    /// not pictures of their own (Object Reflections), and why: the Inspector says so.
    pub(crate) reflections_left_out: Vec<(bayleaf_core::StableId, bayleaf_render::LeftOut)>,
}

/// Seconds the hint says what a selection rectangle selected.
const SAID_FOR: f64 = 3.0;

/// Units a second the view flies at, before the wheel changes it.
const FLY_SPEED: f32 = 5.0;
/// How much faster flying goes with Shift.
const FLY_FAST: f32 = 3.0;

impl SceneView {
    /// Shows `text` under the view for a few seconds from `now`, read out to screen readers.
    pub(crate) fn say(&mut self, text: String, now: f64) {
        self.said = Some((text, now));
    }

    /// Frames what is shown again on the next draw (another level of an open prefab).
    pub(crate) fn reframe(&mut self) {
        self.framed_once = false;
    }

    pub fn new() -> Self {
        Self { palette_shown: true, ..Self::default() }
    }

    pub fn frame_selection(&mut self, editor: &Editor) {
        let scene = editor.session.scene();
        let bounds = match editor.selected {
            Some(id) => bayleaf_render::object_bounds(scene, id),
            None => bayleaf_render::bounds(scene),
        };
        if let Some((center, radius)) = bounds {
            self.orbit.frame(center, radius);
        }
    }
}

/// Where a ray through `ndc` meets the ground (height 0) in the world, or a point a few units in
/// front of the camera when it does not (looking up, or the ground too far away).
/// In 2D the ground is the XY plane (depth 0).
fn ground_point(camera: &bayleaf_render::CameraView, ndc: Vec2, flat: bool) -> [f64; 3] {
    let ray = camera.ray(ndc);
    let start = camera.origin + ray.origin.as_dvec3();
    let direction = ray.direction.as_dvec3().normalize_or_zero();
    let axis = if flat { 2 } else { 1 };
    let along = if direction[axis].abs() > 1e-6 { -start[axis] / direction[axis] } else { -1.0 };
    let limit = if flat { 4000.0 } else { 500.0 };
    let along = if along > 0.0 && along < limit { along } else { 5.0 };
    (start + direction * along).to_array()
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>) {
    prefab_bar(editor, ui);
    particles_bar(editor, ui);
    let mut view = std::mem::take(&mut editor.scene_view);
    step_preview(&mut view, editor, ui);
    let mut snap = editor.personalization.snap;
    if let Some(command) = toolbar(&mut view, editor, ui, &mut snap) {
        editor.dispatch(command, &serde_json::Value::Null, None);
    }
    editor.personalization.snap = snap;
    if !view.framed_once && editor.session.scene().object_count() > 0 {
        view.frame_selection(editor);
        view.framed_once = true;
    }
    match gpu {
        Some(gpu) => viewport(&mut view, editor, ui, gpu),
        None => {
            ui.label(tl("The scene view needs the wgpu renderer, which is not available here."));
            // Its view palette still chooses how the view will draw.
            let rect = ui.available_rect_before_wrap();
            crate::view_palette::palette(ui, &mut view, editor, rect, egui::Rect::NOTHING);
        }
    }
    editor.scene_view = view;
}

/// While a prefab is open on its own: the way back (the scene, then each prefab), Save, and Back,
/// which asks what to do with unsaved changes.
fn prefab_bar(editor: &mut Editor, ui: &mut egui::Ui) {
    let open = editor.session.open_prefabs();
    let Some(current) = open.last().cloned() else {
        editor.scene_view.asking_back = false;
        return;
    };
    let t = theme::tokens(ui);
    let scene = editor.session.scene_path().and_then(|p| p.file_stem()).map_or_else(|| tl("Untitled scene").to_owned(), |n| n.to_string_lossy().into_owned());
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".bprefab").to_owned();
    let mut command: Option<(&str, serde_json::Value)> = None;
    egui::Frame::new().fill(t.surface).corner_radius(theme::RADIUS).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut trail = vec![scene];
            trail.extend(open.iter().map(|p| name(p)));
            let shown = trail.join(" › ");
            let label = ui.label(egui::RichText::new(crate::i18n::tf("Editing prefab: {path}", &[("path", &shown)])).color(t.text));
            label.on_hover_text(&current);
            if let Some(base) = bayleaf_engine::prefab_cmds::open_variant_base(&editor.session) {
                let made_from = crate::i18n::tf("Variant of {base}", &[("base", &name(base))]);
                ui.label(egui::RichText::new(made_from).color(t.text_muted)).on_hover_text(base);
            }
            if editor.scene_view.asking_back && editor.session.is_dirty() {
                ui.label(egui::RichText::new(tl("Save the changes?")).color(t.warning));
                if ui.button(tl("Save and Go Back")).clicked() && editor.dispatch("prefab.save", &serde_json::Value::Null, None).is_some() {
                    command = Some(("prefab.close", serde_json::json!({})));
                }
                if ui.button(tl("Discard Changes")).clicked() {
                    command = Some(("prefab.close", serde_json::json!({ "discard": true })));
                }
                if ui.button(tl("Cancel")).clicked() {
                    editor.scene_view.asking_back = false;
                }
            } else {
                if ui.button(tl("Save")).on_hover_text(tl("Write the prefab to its file (Ctrl+S); its copies follow when you go back")).clicked() {
                    command = Some(("prefab.save", serde_json::json!({})));
                }
                let back = ui.button(tl("Back")).on_hover_text(tl("Return to the scene or prefab underneath"));
                ui.ctx().accesskit_node_builder(back.id, |node| node.set_label(tl("Back from the prefab")));
                if back.clicked() {
                    if editor.session.is_dirty() {
                        editor.scene_view.asking_back = true;
                    } else {
                        command = Some(("prefab.close", serde_json::json!({})));
                    }
                }
            }
        });
    });
    if let Some((id, params)) = command {
        if id == "prefab.close" {
            editor.scene_view.asking_back = false;
        }
        editor.dispatch(id, &params, None);
    }
}

/// Particles: the game's while it plays; otherwise the selected emitter's, played here.
fn add_particles(
    preview: &bayleaf_engine::particles::Particles,
    editor: &Editor,
    frame: &mut bayleaf_render::Frame,
    assets: &mut dyn bayleaf_render::AssetSource,
) {
    let scene = editor.session.scene();
    let particles = editor.session.particles().unwrap_or(preview);
    let as_sprites = bayleaf_engine::draw_paths(&editor.session).particles_as_sprites();
    particles.add_to(frame, scene, assets, as_sprites);
}

/// Moves the selected emitter's preview on by the time since the last frame (unless it is paused
/// or the game plays, when the game's particles show).
fn step_preview(view: &mut SceneView, editor: &Editor, ui: &egui::Ui) {
    let now = std::time::Instant::now();
    let dt = view.preview_at.map_or(0.0, |at| now.duration_since(at).as_secs_f32());
    view.preview_at = Some(now);
    if editor.session.is_playing() {
        ui.ctx().request_repaint();
        return;
    }
    let scene = editor.session.scene();
    let Some(id) = editor.selected.filter(|id| scene.get::<bayleaf_engine::scene::components::ParticleEmitter>(*id).is_some()) else {
        view.preview = bayleaf_engine::particles::Particles::new();
        return;
    };
    if !view.preview_paused {
        view.preview.set_base(editor.session.script_dir());
        view.preview.step_one(scene, id, dt);
        ui.ctx().request_repaint();
    }
}

/// With an emitter selected and the game not playing: its particles' preview, to pause, play and
/// start again.
fn particles_bar(editor: &mut Editor, ui: &mut egui::Ui) {
    let scene = editor.session.scene();
    let Some(id) = editor.selected.filter(|id| scene.get::<bayleaf_engine::scene::components::ParticleEmitter>(*id).is_some()) else { return };
    if editor.session.is_playing() {
        return;
    }
    let t = theme::tokens(ui);
    let view = &mut editor.scene_view;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl("Particle Emitter")).color(t.text_muted));
        let (label, hint) = if view.preview_paused { ("Play", "Go on with the preview") } else { ("Pause", "Hold the particles where they are") };
        let toggle = ui.button(tl(label)).on_hover_text(tl(hint));
        ui.ctx().accesskit_node_builder(toggle.id, |node| node.set_label(crate::i18n::tf("{action} particles", &[("action", tl(label))])));
        if toggle.clicked() {
            view.preview_paused = !view.preview_paused;
        }
        let restart = ui.button(tl("Restart")).on_hover_text(tl("Start the emitter again from nothing"));
        ui.ctx().accesskit_node_builder(restart.id, |node| node.set_label(tl("Restart particles")));
        if restart.clicked() {
            view.preview.restart(id);
            view.preview_paused = false;
        }
        let count = view.preview.count(Some(id)) as u64;
        ui.label(egui::RichText::new(crate::i18n::tn(count, "1 particle", "{n} particles")).small().color(t.text_muted));
    });
}

/// View controls and the play controls, and the steps tools snap to. Returns a play command to run.
fn toolbar(view: &mut SceneView, editor: &mut Editor, ui: &mut egui::Ui, snap: &mut crate::personalization::SnapSteps) -> Option<&'static str> {
    let mut command = None;
    ui.horizontal(|ui| {
        command = play_controls(ui, &editor.session);
        ui.separator();
        let frame_label = if editor.selected.is_some() { "Frame Selection" } else { "Frame All" };
        if ui.button(frame_label).on_hover_text(tl("Move the view to show it (F)")).clicked() {
            view.frame_selection(editor);
        }
        let flat = ui
            .add(egui::Button::selectable(view.orbit.flat, tl("2D")))
            .on_hover_text(tl("Look straight at the XY plane without perspective, for 2D work: drag to move the view, scroll to zoom"));
        if flat.clicked() {
            view.orbit.flat = !view.orbit.flat;
        }
        let palette = ui
            .add(egui::Button::selectable(view.palette_shown, tl("View Palette")))
            .on_hover_text(tl("Show or hide the palette of drawing modes and overlays on the view's edge"));
        if palette.clicked() {
            view.palette_shown = !view.palette_shown;
        }
        crate::placing::views_menu(ui, view, editor);
        crate::placing::arrange_menu(ui, editor);
        if cutscene_open(editor) {
            let through = ui
                .checkbox(&mut view.through_cut, tl("Cut Camera"))
                .on_hover_text(tl("Look through the camera the cutscene cuts to at the Keyframes panel's playhead, as the game will show it"));
            if through.changed() {
                // The picture changes away from the switch: said to screen readers too.
                let said = match cut_camera(view, editor) {
                    Some(camera) => crate::i18n::tf("Looking through {camera}", &[("camera", editor.session.scene().name(camera).unwrap_or("Camera"))]),
                    None if view.through_cut => tl("No camera cut at the playhead: the view's own camera shows").to_owned(),
                    None => tl("Looking through the view's own camera").to_owned(),
                };
                view.say(said, ui.input(|i| i.time));
            }
        }
        let grid = ui
            .add(egui::Button::selectable(snap.grid, tl("Grid Snap")))
            .on_hover_text(tl("Move, turn and size in the Snap menu's steps without holding Shift; Shift then drags freely"));
        if grid.clicked() {
            snap.grid = !snap.grid;
        }
        snap_menu(ui, snap);
        ui.separator();
        // Shortened with an ellipsis when the view is narrow; hovering shows all of it.
        // While a handle is dragged: how to move it in steps.
        let steps = || {
            let number = |v: f32| format!("{}", (f64::from(v) * 1000.0).round() / 1000.0);
            [("distance", number(snap.distance)), ("angle", number(snap.angle)), ("size", number(snap.size))]
        };
        // While a drag or a flight is on, the keys it takes; otherwise the controls sit behind an "i".
        let hint = if view.gizmo_drag.is_some() {
            let [d, a, s] = steps();
            let text = if snap.grid {
                "Steps of {distance}, {angle}°, {size} · Ctrl: a tenth of them · Shift: freely · V: to a corner"
            } else {
                "Shift: steps of {distance}, {angle}°, {size} · Ctrl+Shift: a tenth of them · V: to a corner"
            };
            Some(crate::i18n::tf(text, &[(d.0, &d.1), (a.0, &a.1), (s.0, &s.1)]))
        } else if view.bounds_drag.is_some() {
            let [d, ..] = steps();
            Some(crate::i18n::tf("Shift: steps of {distance} · Ctrl+Shift: a tenth · Alt: from the centre", &[(d.0, &d.1)]))
        } else if view.flying {
            Some(tl("W A S D: move · Q E: down, up · Shift: faster · Scroll: speed").to_owned())
        } else {
            None
        };
        let controls = if editor.personalization.right_drag == crate::personalization::RightDrag::Turntable {
            "Drag: select an area · Right-drag: orbit · Shift+right-drag or middle-drag: pan · Scroll: zoom · Click: select"
        } else {
            "Drag: select an area · Alt+drag: orbit · Middle-drag: pan · Right-drag: fly · Scroll: zoom · Click: select"
        };
        crate::hint::info(ui, tl("Scene view controls"), &format!("{}\n\n{}", tl(controls), crate::hint::see_guide()));
        // What a selection rectangle selected shows for a few seconds, and screen readers hear it.
        let now = ui.input(|i| i.time);
        view.said = view.said.take().filter(|(_, when)| now - when < SAID_FOR);
        if let Some((said, when)) = &view.said {
            let label = ui.add(egui::Label::new(egui::RichText::new(said.as_str()).weak()).truncate());
            ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((SAID_FOR - (now - when)).max(0.0)));
        } else if let Some(hint) = hint {
            ui.add(egui::Label::new(egui::RichText::new(hint).weak()).truncate());
        }
    });
    command
}

/// Whether a cutscene is open in the Keyframes panel.
fn cutscene_open(editor: &Editor) -> bool {
    editor.session.timeline().is_some_and(|d| d.timeline.is_cutscene())
}

/// The camera the open cutscene cuts to at the playhead, when the view looks through it (Cut
/// Camera on).
pub(crate) fn cut_camera(view: &SceneView, editor: &Editor) -> Option<bayleaf_core::StableId> {
    if !view.through_cut || !cutscene_open(editor) {
        return None;
    }
    editor.session.scene().live_camera().map(|live| live.camera)
}

/// What the view draws from: the cut camera's view (blending from the camera before while a blend
/// runs) when it looks through one, with that camera, whose own post-processing the picture gets;
/// else its own.
pub(crate) fn view_camera(view: &SceneView, editor: &Editor, aspect: f32) -> (CameraView, Option<bayleaf_core::StableId>) {
    if let Some(camera) = cut_camera(view, editor)
        && let Some(seen) = bayleaf_render::scene_camera(editor.session.scene(), bayleaf_render::Viewport::shape(aspect))
    {
        return (seen, Some(camera));
    }
    (view.orbit.view(aspect), None)
}

/// What the view draws from (and the cutscene camera it looks through, if it does) and how.
fn frame_options(view: &mut SceneView, editor: &mut Editor, aspect: f32) -> (CameraView, Option<bayleaf_core::StableId>, FrameOptions) {
    let started = *view.started.get_or_insert_with(std::time::Instant::now);
    let time = if editor.session.is_playing() { editor.session.play_time() as f32 } else { started.elapsed().as_secs_f32() };
    let graphics = crate::project_settings::current(editor).graphics;
    let (seen_from, through) = view_camera(view, editor, aspect);
    // The scene's post-processing, unless the view's Effects switch is off; through a cutscene's
    // camera, that camera's.
    let effects = bayleaf_render::Effects { show: view.overlays.effects, allowed: graphics.effects.render(), camera: through };
    // The ground grid lies on the XZ plane, edge on in 2D; through a cutscene's camera the picture
    // is the game's, without it.
    let show_grid = view.overlays.grid && !view.orbit.flat && through.is_none();
    // What the Hierarchy hides in the Scene view is left out, with everything under it.
    let hidden = editor.session.hidden_in_scene_view().clone();
    (seen_from, through, FrameOptions { show_grid, selected: editor.selected, time, shadows: graphics.shadows(), effects, hidden })
}

/// The view's name for screen readers: saying the cutscene camera it looks through.
fn canvas_name(editor: &Editor, through: Option<bayleaf_core::StableId>) -> String {
    match through {
        Some(camera) => crate::i18n::tf("Scene view, through {camera}", &[("camera", editor.session.scene().name(camera).unwrap_or("Camera"))]),
        None => tl("Scene view").to_owned(),
    }
}

/// The Snap menu: the steps a drag goes in with Shift held (a tenth of them with Ctrl too), and
/// what moving snaps to.
fn snap_menu(ui: &mut egui::Ui, snap: &mut crate::personalization::SnapSteps) {
    let range = crate::personalization::SNAP_RANGE;
    ui.menu_button(tl("Snap"), |ui| {
        ui.checkbox(&mut snap.grid, tl("Snap to Grid")).on_hover_text(tl("Go in these steps without holding Shift; Shift then drags freely"));
        ui.checkbox(&mut snap.surface, tl("Snap to Surfaces"))
            .on_hover_text(tl("Dragging the Move tool's middle dot lays the object on the surface under the pointer"));
        ui.add_enabled(snap.surface, egui::Checkbox::new(&mut snap.turn_to_surface, tl("Turn to the Surface")))
            .on_hover_text(tl("With Snap to Surfaces, the object also turns so its up follows the surface"));
        ui.label(egui::RichText::new(tl("Hold V while moving to snap the nearest corner to the corner under the pointer")).weak());
        ui.separator();
        crate::hint::heading_with_info(ui, tl("Steps with Shift"), tl("Hold Shift while dragging to go in these steps; Ctrl and Shift, a tenth of them."));
        egui::Grid::new("snap steps").num_columns(2).show(ui, |ui| {
            for (label, value, suffix) in [("Move by", &mut snap.distance, ""), ("Turn by", &mut snap.angle, "°"), ("Size by", &mut snap.size, "")] {
                let name = ui.label(tl(label));
                ui.add(egui::DragValue::new(value).range(range.clone()).speed(0.01).max_decimals(3).suffix(suffix)).labelled_by(name.id);
                ui.end_row();
            }
        });
        if ui.button(tl("Reset")).clicked() {
            *snap = crate::personalization::SnapSteps::default();
        }
    })
    .response
    .on_hover_text(tl("The steps Shift snaps moves, turns, sizes and the Bounds tool to"));
}

/// Play, or Pause and Stop with the time played, in a horizontal row. Returns a play command to run.
pub(crate) fn play_controls(ui: &mut egui::Ui, session: &bayleaf_engine::Session) -> Option<&'static str> {
    let mut command = None;
    let t = crate::theme::tokens(ui);
    // Accessible names start with the visible label but say more, as the Play menu shares the word.
    let named = |response: egui::Response, name: &str| {
        response.ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
        response
    };
    if session.is_playing() {
        let (label, name) = if session.is_paused() { ("Resume", "Resume playing") } else { ("Pause", "Pause playing") };
        if named(ui.button(label), name).on_hover_text(tl("Ctrl+Shift+P")).clicked() {
            command = Some("play.pause");
        }
        let stop = ui.add(egui::Button::new(egui::RichText::new(tl("Stop")).color(t.on_accent)).fill(t.accent));
        if named(stop, "Stop playing").on_hover_text(tl("Stop and restore the scene (Ctrl+P)")).clicked() {
            command = Some("play.stop");
        }
        let state = if session.is_paused() { "Paused" } else { "Playing" };
        ui.label(
            egui::RichText::new(crate::i18n::tf("{state} · {seconds} s", &[("state", state), ("seconds", &format!("{:.1}", session.play_time()))])).strong(),
        );
    } else {
        let play = ui.add(egui::Button::new(egui::RichText::new(tl("Play")).color(t.on_accent)).fill(t.accent));
        if named(play, "Play scene").on_hover_text(tl("Run the scene's scripts (Ctrl+P)")).clicked() {
            command = Some("play.start");
        }
    }
    command
}

/// The view's renderer and target, made at the view's size, sample count and drawing paths, and
/// made again when they change (turning a drawing module on or off in Project Settings, say).
fn gpu_view<'a>(
    slot: &'a mut Option<GpuView>,
    gpu: &egui_wgpu::RenderState,
    paths: bayleaf_engine::DrawPaths,
    (width, height): (u32, u32),
    samples: u32,
) -> &'a mut GpuView {
    let gpu_view = slot.get_or_insert_with(|| {
        let target = RenderTarget::with_samples(&gpu.device, width, height, samples);
        let texture = gpu.renderer.write().register_native_texture(&gpu.device, target.view(), bayleaf_render::wgpu::FilterMode::Nearest);
        GpuView {
            renderer: Renderer::with_samples(&gpu.device, samples, &paths.makers()),
            paths: paths.clone(),
            target,
            texture,
            preview: None,
            depth: bayleaf_render::DepthReader::new(&gpu.device, samples),
        }
    });
    if gpu_view.paths != paths {
        gpu_view.renderer = Renderer::with_samples(&gpu.device, samples, &paths.makers());
        gpu_view.paths = paths;
    }
    if gpu_view.target.size() != (width, height) || gpu_view.target.samples() != samples {
        gpu_view.target = RenderTarget::with_samples(&gpu.device, width, height, samples);
        gpu.renderer.write().update_egui_texture_from_wgpu_texture(
            &gpu.device,
            gpu_view.target.view(),
            bayleaf_render::wgpu::FilterMode::Nearest,
            gpu_view.texture,
        );
    }
    gpu_view
}

impl SceneView {
    /// Whether the picture of what covers what for the frame last drawn has come back from the
    /// GPU, so the overlays are drawn against it.
    #[cfg(test)]
    pub(crate) fn covering_settled(&self) -> bool {
        let latest = self.gpu.as_ref().and_then(|g| g.depth.latest()).map(|p| p.key());
        latest.is_some() && latest == self.depth_asked
    }
}

/// The newest picture of what covers what in the view, for the overlays: one is asked for each
/// frame that differs from the last one asked for, and is used once it arrives, a frame or so
/// later. Until the picture of this very frame is in, the view draws again shortly, so the
/// overlays settle once nothing moves.
fn covering(
    asked: &mut Option<u64>,
    gpu_view: &mut GpuView,
    gpu: &egui_wgpu::RenderState,
    frame: &bayleaf_render::Frame,
    ctx: &egui::Context,
) -> Option<std::sync::Arc<bayleaf_render::DepthPicture>> {
    let key = bayleaf_render::frame_key(frame);
    let latest = gpu_view.depth.latest();
    if latest.as_ref().is_none_or(|picture| picture.key() != key) {
        if *asked != Some(key) && gpu_view.depth.request(&gpu.device, &gpu.queue, &gpu_view.target, &frame.camera, key, DEPTH_PICTURE_SIDE) {
            *asked = Some(key);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    latest
}

/// Another tool (or no selection) ends a ground brush's stroke, so it cannot go on when the brush
/// comes back; the next stroke is an undo step of its own.
fn end_stroke_without_brush(view: &mut SceneView, editor: &mut Editor, brushing: bool) {
    if !brushing && view.terrain_stroke.take().is_some() {
        editor.gesture += 1;
    }
}

/// While files from the Project panel are over the view, the pointer says what a drop does: a
/// prefab is copied in, a script linked to the object under it (`over_object`); several files at
/// once, or anything else, are not taken.
fn drop_pointer(ui: &egui::Ui, response: &egui::Response, over_object: bool) {
    let Some(asset) = response.dnd_hover_payload::<crate::project::DraggedAsset>() else { return };
    if crate::project::refuse_many(ui.ctx(), &asset) {
        return;
    }
    let cursor = if asset.relative.ends_with(".bprefab") {
        egui::CursorIcon::Copy
    } else if asset.is_script() && over_object {
        egui::CursorIcon::Alias
    } else {
        egui::CursorIcon::NotAllowed
    };
    crate::project::drop_feedback(ui.ctx(), cursor, None);
}

fn viewport(view: &mut SceneView, editor: &mut Editor, ui: &mut egui::Ui, gpu: &egui_wgpu::RenderState) {
    let (picture, (width, height)) = crate::picture_rect(ui);
    let size = picture.size();
    let ppp = ui.ctx().pixels_per_point();
    let aspect = size.x / size.y;
    let (seen_from, through, options) = frame_options(view, editor, aspect);

    let samples = editor.view_samples();
    let gpu_view = gpu_view(&mut view.gpu, gpu, bayleaf_engine::draw_paths(&editor.session), (width, height), samples);
    gpu_view.depth.poll(&gpu.device);

    // Every open material graph shows as it is, before it is saved.
    view.materials.set_lives(editor.session.live_materials());
    let base = editor.session.script_dir();
    let allow = |path: &std::path::Path| Ok(path.to_path_buf());
    crate::game_fonts::give_fallback(ui.ctx(), &mut view.assets);
    let mut assets = bayleaf_render::FileAssets::new(base, &mut view.materials, &mut view.assets, &allow);
    let mut skeletons = Vec::new();
    let mut frame = {
        let mut posed = bayleaf_engine::animation::Posed::new(&mut assets, &editor.session);
        let frame = bayleaf_render::extract_with(editor.session.scene(), seen_from, options.clone(), &mut posed);
        let scene = editor.session.scene();
        for (id, world) in scene.world_matrices() {
            let shown = (view.overlays.skeletons || editor.selected == Some(id) || editor.also_selected.contains(&id)) && !options.hides(scene, id);
            if shown && let Some(lines) = bayleaf_render::skeleton_lines(scene, id, options.time, &mut posed) {
                skeletons.push((world, lines));
            }
        }
        frame
    };
    add_particles(&view.preview, editor, &mut frame, &mut assets);
    let graphics = crate::project_settings::current(editor).graphics;
    frame.hide_covered = graphics.hide_covered;
    graphics.reflect_scene(&mut frame);
    frame.highlighted = editor.also_selected.clone();
    // The object a dragged script would go to is outlined too.
    frame.highlighted.extend(view.script_target);
    // The view palette's drawing mode.
    frame.draw_as(view.mode);
    // As the renderer will choose them: keeping those it chose for the last frame.
    view.reflections_left_out = bayleaf_render::choose_objects_held(&frame, bayleaf_render::MAX_OBJECT_REFLECTIONS, &gpu_view.renderer.reflecting_objects()).1;
    repaint_while_moving(ui.ctx(), &frame, editor);
    repaint_for_animated_tiles(ui.ctx(), assets.materials, editor);
    // Interfaces standing in the world show where they stand; here they do not answer the pointer.
    let no_pointer = crate::world_interface::PointerInput { ndc: None, buttons: Vec::new(), keys: Vec::new(), touches: Vec::new() };
    let parts = crate::world_interface::View {
        gpu,
        renderer: &mut gpu_view.renderer,
        camera: &frame.camera,
        pictures: &frame.pictures,
        pointer: &no_pointer,
        interactive: false,
        rect: picture,
    };
    editor.world_scene.prepare(parts, &mut editor.session, &mut editor.game_interfaces, &mut frame.items);
    // The particles and interfaces of what the view hides go too, so nothing of it is drawn or picked.
    frame.items.retain(|item| !options.hides(editor.session.scene(), item.object));
    gpu_view.renderer.render_after_pictures(&gpu.device, &gpu.queue, &gpu_view.target, &frame, || editor.world_scene.pictures_drawn(gpu));
    // Scene Reflections wait for the scene to keep still after an edit, then are drawn again.
    if gpu_view.renderer.stats().scene_waiting {
        ui.ctx().request_repaint_after(bayleaf_render::SCENE_REFLECTION_SETTLE);
    }
    let depth = covering(&mut view.depth_asked, gpu_view, gpu, &frame, ui.ctx());

    // What the selected camera sees, rendered small.
    let preview_camera = editor.selected.and_then(|id| bayleaf_render::object_camera(editor.session.scene(), id, bayleaf_render::Viewport::shape(aspect)));
    let preview_size = egui::vec2((size.x * 0.28).clamp(120.0, 360.0), (size.x * 0.28).clamp(120.0, 360.0) / aspect);
    let preview = preview_camera.map(|camera| {
        let (pw, ph) = ((preview_size.x * ppp).round().max(1.0) as u32, (preview_size.y * ppp).round().max(1.0) as u32);
        if gpu_view.preview.as_ref().is_none_or(|(target, _)| target.size() != (pw, ph)) {
            let target = RenderTarget::new(&gpu.device, pw, ph);
            let mut renderer = gpu.renderer.write();
            let texture = match gpu_view.preview.take() {
                Some((_, id)) => {
                    renderer.update_egui_texture_from_wgpu_texture(&gpu.device, target.view(), bayleaf_render::wgpu::FilterMode::Linear, id);
                    id
                }
                None => renderer.register_native_texture(&gpu.device, target.view(), bayleaf_render::wgpu::FilterMode::Linear),
            };
            gpu_view.preview = Some((target, texture));
        }
        // The selected camera's view, with its own post-processing, and everything the game shows.
        let effects = bayleaf_render::Effects { camera: editor.selected, ..options.effects };
        let options = FrameOptions { time: options.time, shadows: options.shadows, effects, ..FrameOptions::DEFAULT };
        let mut preview_frame = bayleaf_render::extract_with(editor.session.scene(), camera, options, &mut assets);
        graphics.reflect_scene(&mut preview_frame);
        if let Some((target, texture)) = &gpu_view.preview {
            gpu_view.renderer.render(&gpu.device, &gpu.queue, target, &preview_frame);
            *texture
        } else {
            gpu_view.texture
        }
    });

    let image = egui::Image::new(egui::load::SizedTexture::new(gpu_view.texture, size)).sense(egui::Sense::click_and_drag());
    let response = ui.put(picture, image);
    if editor.session.is_playing() {
        // A frame in the accent colour, plus the toolbar text, shows play mode is on.
        let t = crate::theme::tokens(ui);
        ui.painter().rect_stroke(response.rect, 0.0, egui::Stroke::new(3.0, t.accent), egui::StrokeKind::Inside);
    }
    let name = canvas_name(editor, through);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &name));
    // From the Project panel: a prefab is placed in the scene; a script goes to the object under
    // the pointer, which is outlined while the script is over it.
    let ndc_at = |pos: egui::Pos2| {
        let local = (pos - response.rect.min) / response.rect.size();
        Vec2::new(local.x * 2.0 - 1.0, 1.0 - local.y * 2.0)
    };
    view.script_target =
        crate::project::dragged_script(ui.ctx()).is_some().then(|| response.hover_pos()).flatten().and_then(|pos| bayleaf_render::pick(&frame, ndc_at(pos)));
    drop_pointer(ui, &response, view.script_target.is_some());
    if let Some(asset) = response.dnd_release_payload::<crate::project::DraggedAsset>()
        && asset.count() == 1
    {
        if asset.relative.ends_with(".bprefab") {
            let path = editor.session.script_dir().join(&asset.relative);
            editor.place_prefab(&path);
        } else if asset.is_script()
            && let Some(pos) = response.interact_pointer_pos().or_else(|| response.hover_pos())
            && let Some(id) = bayleaf_render::pick(&frame, ndc_at(pos))
        {
            editor.dispatch("scene.script.add", &serde_json::json!({ "id": id, "module": asset.relative }), None);
        }
    }
    // Files from the system: a model or sound lands where the pointer meets the ground, an image
    // on the object under the pointer.
    if let Some(files) = crate::file_drop::take(ui, response.rect) {
        let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| response.rect.contains(*p));
        let at = pointer.map(|p| ground_point(&frame.camera, ndc_at(p), view.orbit.flat));
        let target = pointer.and_then(|p| bayleaf_render::pick(&frame, ndc_at(p)));
        crate::file_drop::bring_in(editor, files, None, crate::file_drop::Place::Scene { at, target });
    }
    if let Some(texture) = preview {
        paint_preview(ui, texture, response.rect, preview_size);
    }

    // Handles on the selected object. Not during play: play-mode changes are thrown away on stop.
    let projector = gizmo::Projector {
        view_proj: frame.camera.view_proj(),
        rect: response.rect,
        eye: frame.camera.position,
        origin: frame.camera.origin,
        depth: depth.as_deref(),
    };
    // Nothing of what the view hides: no handles on it, and it does not follow a drag.
    let target = editor.selected_in_scene_view().filter(|_| !editor.session.is_playing()).and_then(|id| {
        let scene = editor.session.scene();
        let world = scene.world_matrix(id)?;
        let parent = scene.parent(id).and_then(|p| scene.world_matrix(p)).unwrap_or(bayleaf_core::math::DMat4::IDENTITY);
        let local = scene.get::<bayleaf_engine::scene::components::Transform>(id)?.clone();
        Some((id, world, parent, local))
    });
    // Painting the selected tile map, or a ground brush, takes the mouse from the handles and from selecting.
    let tiles = tile_target(view, editor);
    let ground = crate::terrain_brush::target(view, editor);
    end_stroke_without_brush(view, editor, ground.is_some());
    // A plugin's tool in use takes the mouse too.
    let plugin_tool = crate::plugin_parts::tool_for_view(view, editor);
    let painting = tiles.is_some() || ground.is_some() || plugin_tool.is_some();
    // The palette's tool: the handles, or a tool for what the selection has.
    let handles_on = matches!(crate::scene_tools::current(view, editor), crate::scene_tools::Tool::Handles(_));
    let hovered = target.as_ref().filter(|_| !painting && handles_on).and_then(|(_, world, _, _)| {
        // A drag starts once the pointer has moved, maybe off the handle: test where it was pressed.
        let pointer = if response.drag_started() { ui.input(|i| i.pointer.press_origin()) } else { response.hover_pos() }?;
        gizmo::hit(&projector, projector.relative(*world), view.tool, pointer, 7.0)
    });
    if response.drag_started_by(egui::PointerButton::Primary)
        && let (Some(handle), Some((id, world, parent, local))) = (hovered, target.clone())
        && let Some(start) = ui.input(|i| i.pointer.press_origin())
    {
        // The other selected objects follow the primary one (objects inside a selected object move with it).
        let mut objects = vec![gizmo::Start { object: id, local, world, parent }];
        let scene = editor.session.scene();
        for other in editor.selection_roots().into_iter().filter(|o| *o != id && !editor.session.is_hidden_in_scene_view(*o)) {
            if let (Some(world), Some(local)) = (scene.world_matrix(other), scene.get::<bayleaf_engine::scene::components::Transform>(other)) {
                let parent = scene.parent(other).and_then(|p| scene.world_matrix(p)).unwrap_or(bayleaf_core::math::DMat4::IDENTITY);
                objects.push(gizmo::Start { object: other, local: local.clone(), world, parent });
            }
        }
        view.gizmo_drag = Some(gizmo::Drag { handle, objects, start });
    }
    if let Some(drag) = view.gizmo_drag.clone() {
        drag_handles(view, editor, ui, &response, (&projector, &frame), &drag);
    }
    if let Some((id, map, world)) = &tiles {
        paint_tiles(view, editor, ui, &response, &projector, (*id, map, *world));
    }
    if let Some(ground) = ground {
        crate::terrain_brush::stroke(view, editor, ui, &response, &projector, ground);
    }
    crate::plugin_parts::use_tool(view, editor, ui, (&response, &frame, &projector), plugin_tool.as_ref());
    paint_colliders(ui, editor, &mut view.assets, &projector, view.overlays.colliders, response.rect);
    let gripping = tool_grips(view, editor, ui, &response, &projector, &frame);
    crate::spline_tool::paint(ui, view, editor, &projector, response.rect);
    paint_effects_areas(ui, editor, &projector, response.rect);
    paint_light_reaches(ui, editor, &projector, response.rect);
    paint_lights_2d(ui, editor, &projector, response.rect);
    paint_skeletons(ui, &projector, &skeletons, response.rect);
    if view.overlays.navigation {
        paint_navigation(ui, &bayleaf_engine::navigation::overlay(&editor.session), &projector, response.rect);
    }
    if view.overlays.scripts {
        let drawn = crate::script_drawings::this_frame(editor, ui.ctx());
        crate::script_drawings::paint(ui, &drawn, &projector, response.rect, crate::script_drawings::Drawer::Scripts);
    }
    let game =
        editor.game_view.size.map_or(bayleaf_render::Viewport::new(width as f32, height as f32), |(w, h)| bayleaf_render::Viewport::new(w as f32, h as f32));
    if view.overlays.view_lines {
        paint_camera_views(ui, editor, &projector, game, response.rect);
    }
    // Hidden icons cannot be clicked either.
    let icons = if view.overlays.icons { scene_icons(editor, &projector) } else { Vec::new() };
    paint_icons(ui, &icons, editor.selected, &projector, response.rect);
    if let Some((_, world, _, _)) = target.as_ref().filter(|_| !painting && handles_on) {
        let active = view.gizmo_drag.as_ref().map(|d| d.handle).or(hovered);
        paint_handles(ui, &projector, projector.relative(*world), view.tool, active, response.rect);
    }

    // Mouse. The view stays the editor's in play mode too: the game's pointer comes from the Game
    // view, so here the mouse still orbits, pans and selects to look around the running game.
    // While a handle is dragged or a selection rectangle drawn, the view stays put.
    let handled =
        view.gizmo_drag.is_some() || view.collider_drag.is_some() || view.bounds_drag.is_some() || view.slice_drag.is_some() || view.spline_drag.is_some();
    let selecting = area_selection(view, editor, ui, &response, (&projector, &frame), &icons, handled || hovered.is_some() || gripping || painting);
    if !handled && !selecting {
        move_view(view, ui, &response, size, (painting, gripping), !editor.session.is_playing(), editor.personalization.right_drag);
    }
    // A press and release that barely moved is a click, even if egui already counted it as a drag.
    let tiny_drag = response.drag_stopped_by(egui::PointerButton::Primary)
        && ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()).is_some_and(|(a, b)| a.distance(b) < 5.0));
    if (response.clicked() || tiny_drag) && !painting && !gripping {
        response.request_focus();
        if let Some(pos) = response.interact_pointer_pos() {
            click_select(editor, ui, response.rect, pos, &frame, &icons);
        }
    }

    // Keyboard, while the view has focus. During play the keys belong to the scripts.
    if response.has_focus() && !editor.session.is_playing() {
        let step = 0.08;
        ui.input(|i| {
            let held = |key| i.key_down(key);
            let x = f32::from(u8::from(held(egui::Key::ArrowRight))) - f32::from(u8::from(held(egui::Key::ArrowLeft)));
            let y = f32::from(u8::from(held(egui::Key::ArrowDown))) - f32::from(u8::from(held(egui::Key::ArrowUp)));
            if i.modifiers.shift || view.orbit.flat {
                view.orbit.pan(Vec2::new(x, -y) * step * 0.3);
            } else {
                view.orbit.rotate(-x * step, -y * step);
            }
            if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                view.orbit.zoom(0.85);
            }
            if i.key_pressed(egui::Key::Minus) {
                view.orbit.zoom(1.0 / 0.85);
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::F)) {
            view.frame_selection(editor);
        }
        if !view.flying {
            crate::scene_tools::keys(view, editor, ui);
            crate::spline_tool::keys(view, editor, ui);
            if view.gizmo_drag.is_none() {
                crate::view_palette::keys(view, ui);
            }
            crate::placing::keys(view, editor, ui);
        }
        if ui.input(|i| [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown].iter().any(|k| i.key_down(*k))) {
            ui.ctx().request_repaint();
        }
        // Arrows move the camera here instead of moving focus to the next control; Tab still leaves.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false })
        });
    }
    // The tool palette, over the view's left edge, and the view palette, at first over its right.
    let tools = crate::scene_tools::palette(ui, view, editor, response.rect);
    crate::plugin_parts::tool_options(ui, view, editor, response.rect, tools);
    crate::view_palette::palette(ui, view, editor, response.rect, tools);
}

/// A handle drag going on: the dragged objects follow the pointer (snapping as the keys and the
/// Snap menu say), and it ends when the button is let go.
fn drag_handles(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    (projector, frame): (&gizmo::Projector, &bayleaf_render::Frame),
    drag: &gizmo::Drag,
) {
    if let Some(pointer) = response.interact_pointer_pos().or_else(|| response.hover_pos()) {
        // Every changed object, under one merge key: the whole drag is one undo step.
        let key = format!("gizmo {}", editor.gesture);
        let steps = editor.personalization.snap;
        let corner_key = ui.input(|i| i.key_down(crate::placing::CORNER_KEY));
        let snapped = crate::placing::snapped_move(frame, projector, drag, pointer, corner_key, steps, editor.session.scene());
        let moves = snapped.unwrap_or_else(|| gizmo::drag_to(projector, drag, pointer, steps.held(ui.input(|i| i.modifiers))));
        for (object, moved) in moves {
            let current = editor.session.scene().get::<bayleaf_engine::scene::components::Transform>(object).cloned();
            if current.as_ref() != Some(&moved) {
                editor.dispatch("scene.component.set", &serde_json::json!({ "id": object, "component": "transform", "value": moved }), Some(&key));
            }
        }
    }
    if !response.dragged() {
        view.gizmo_drag = None;
        editor.gesture += 1;
    }
}

/// A left drag draws a selection rectangle (see [`crate::area_select`]); true while it is drawn.
fn area_selection(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    (projector, frame): (&gizmo::Projector, &bayleaf_render::Frame),
    icons: &[Icon],
    blocked: bool,
) -> bool {
    let was = view.area_drag.is_some();
    let spots: Vec<(bayleaf_core::StableId, egui::Pos2)> = icons.iter().map(|i| (i.id, i.center)).collect();
    if let Some(count) = crate::area_select::update(&mut view.area_drag, editor, ui, response, (projector, frame), &spots, blocked) {
        let said = crate::i18n::tn(count as u64, "1 object selected", "{n} objects selected");
        view.say(said, ui.input(|i| i.time));
    }
    was || view.area_drag.is_some()
}

/// Selects what a click at `pos` hits: Ctrl + click adds it or takes it out, Shift + click only adds.
fn click_select(editor: &mut Editor, ui: &egui::Ui, rect: egui::Rect, pos: egui::Pos2, frame: &bayleaf_render::Frame, icons: &[Icon]) {
    let local = (pos - rect.min) / rect.size();
    let ndc = Vec2::new(local.x * 2.0 - 1.0, 1.0 - local.y * 2.0);
    // Camera and light icons sit in front of the shapes.
    let icon = icons.iter().filter(|i| i.center.distance(pos) <= ICON_REACH).min_by(|a, b| a.center.distance(pos).total_cmp(&b.center.distance(pos)));
    let picked = icon.map(|i| i.id).or_else(|| bayleaf_render::pick(frame, ndc));
    let modifiers = ui.input(|i| i.modifiers);
    match picked {
        Some(id) if modifiers.command => editor.toggle_selected(id),
        Some(id) if modifiers.shift => editor.add_to_selection(id),
        _ if modifiers.command || modifiers.shift => {}
        picked => editor.select_only(picked),
    }
}

/// The selected tile map, its value and where it is, while the brush paints in the 2D view.
fn tile_target(view: &SceneView, editor: &Editor) -> Option<(bayleaf_core::StableId, bayleaf_engine::scene::components::TileMap, bayleaf_core::math::DMat4)> {
    if !view.orbit.flat || !editor.tiles.brush.painting || editor.session.is_playing() {
        return None;
    }
    let id = editor.selected_in_scene_view()?;
    let scene = editor.session.scene();
    Some((id, scene.get::<bayleaf_engine::scene::components::TileMap>(id)?.clone(), scene.world_matrix(id)?))
}

/// Paints the cells the pointer drags over with the brush's tile, or empties them with the right
/// button or the Erase brush; a stroke is one undo step. The cell under the pointer is outlined.
fn paint_tiles(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &gizmo::Projector,
    (id, map, world): (bayleaf_core::StableId, &bayleaf_engine::scene::components::TileMap, bayleaf_core::math::DMat4),
) {
    use crate::tile_palette::{cell_under, line, paint_cell};
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let cell = pointer.and_then(|p| cell_under(projector, world, map, p));
    let layer = editor.tiles.brush.tile_layer;
    if view.picking_tile {
        // A click takes the cell's tile (on the layer painted) for the brush, and painting goes on with it.
        if response.clicked()
            && let Some(tile) = cell.and_then(|c| map.tile(layer, c[0], c[1]))
        {
            editor.tiles.brush.tile = tile;
            editor.tiles.brush.group = None;
            crate::scene_tools::choose(view, editor, crate::scene_tools::Tool::Paint);
        }
        if let Some(cell) = cell.filter(|_| response.hovered()) {
            let t = crate::theme::tokens(ui);
            paint_cell(&ui.painter().with_clip_rect(response.rect), projector, world, map, cell, egui::Stroke::new(2.0, t.focus));
        }
        return;
    }
    let erases = response.dragged_by(egui::PointerButton::Secondary) || response.secondary_clicked();
    let paints = response.dragged_by(egui::PointerButton::Primary) || response.clicked();
    if (paints || erases)
        && let Some(cell) = cell
    {
        let brush = &editor.tiles.brush;
        let erase = erases || brush.erase;
        let cells = match view.tile_stroke {
            Some(last) if last == cell => Vec::new(),
            Some(last) => line(last, cell),
            None => vec![cell],
        };
        // Cells that already hold what one tile would put there are left out; a joined group
        // paints them again, as its tiles follow the neighbours.
        let tile = if erase { None } else { Some(brush.tile) };
        let cells: Vec<[i32; 2]> = cells.into_iter().filter(|c| brush.group.as_ref().is_some_and(|_| !erase) || map.tile(layer, c[0], c[1]) != tile).collect();
        view.tile_stroke = Some(cell);
        if !cells.is_empty() {
            let key = format!("tiles {}", editor.gesture);
            let (command, params) = brush.paint_command(id, &cells, erase);
            editor.dispatch(command, &params, Some(&key));
        }
    }
    if !response.dragged() && view.tile_stroke.take().is_some() {
        editor.gesture += 1;
    }
    if let Some(cell) = cell.filter(|_| response.hovered()) {
        let t = crate::theme::tokens(ui);
        let painter = ui.painter().with_clip_rect(response.rect);
        paint_cell(&painter, projector, world, map, cell, egui::Stroke::new(2.0, t.accent));
    }
}

/// Draw again while something moves by the view's clock: animated materials at once, Sprite
/// Animations at the fastest one's next frame.
fn repaint_while_moving(ctx: &egui::Context, frame: &bayleaf_render::Frame, editor: &Editor) {
    if frame.items.iter().any(|i| i.material.as_ref().is_some_and(|m| m.animated)) {
        ctx.request_repaint();
    }
    if let Some(rate) = fastest_sprite_clip(editor) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32((1.0 / rate).clamp(0.01, 1.0)));
    }
}

/// Draws the view again when the shortest frame of the scene's animated tiles ends.
fn repaint_for_animated_tiles(ctx: &egui::Context, materials: &mut bayleaf_render::MaterialLibrary, editor: &Editor) {
    if let Some(seconds) = shortest_tile_frame(materials, editor) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(seconds.clamp(0.01, 1.0)));
    }
}

/// The shortest frame of the animated tiles of the scene's Tile Maps' tile sets, in seconds;
/// `None` when none is animated.
fn shortest_tile_frame(materials: &mut bayleaf_render::MaterialLibrary, editor: &Editor) -> Option<f32> {
    let scene = editor.session.scene();
    let base = editor.session.script_dir();
    let mut sets: Vec<String> = scene
        .world_matrices()
        .into_iter()
        .filter_map(|(id, _)| scene.get::<bayleaf_engine::scene::components::TileMap>(id).map(|m| m.tile_set.clone()))
        .filter(|s| !s.is_empty())
        .collect();
    sets.sort_unstable();
    sets.dedup();
    sets.iter().filter_map(|set| materials.tile_set(&base.join(set)).ok()?.shortest_frame()).reduce(f32::min)
}

/// The rate of the fastest clip a Sprite Animation of the scene plays on its own, in frames a
/// second; `None` when none moves.
fn fastest_sprite_clip(editor: &Editor) -> Option<f32> {
    let scene = editor.session.scene();
    scene
        .world_matrices()
        .into_iter()
        .filter_map(|(id, _)| {
            let animation = scene.get::<bayleaf_engine::scene::components::SpriteAnimation>(id)?;
            let clip = animation.clip_named(&animation.clip).filter(|c| animation.playing && c.frames.len() > 1)?;
            Some(clip.rate * animation.speed.max(0.01))
        })
        .max_by(f32::total_cmp)
}

/// Orbit, pan and zoom with the mouse. While `paints`, only the middle button moves the view.
/// The grips of the palette's collider and Bounds tools; returns whether one is held or under the
/// pointer, which takes the mouse from moving the view and selecting.
fn tool_grips(
    view: &mut SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    projector: &gizmo::Projector,
    frame: &bayleaf_render::Frame,
) -> bool {
    let collider = match crate::scene_tools::collider_target(view, editor) {
        Some(collider) => crate::scene_tools::edit_collider(view, editor, ui, response, projector, collider),
        None => {
            view.collider_drag = None;
            false
        }
    };
    // A sprite's border lines lie inside its bounds: near one, its grip goes first.
    let slices = match crate::slice_tool::target(view, editor) {
        Some(sprite) if view.bounds_drag.is_none() => crate::slice_tool::edit(view, editor, ui, response, projector, sprite),
        _ => {
            view.slice_drag = None;
            false
        }
    };
    let bounds = match crate::bounds_tool::target(view, editor, frame, projector) {
        Some(face) if !slices => crate::bounds_tool::edit(view, editor, ui, response, projector, face),
        _ => {
            view.bounds_drag = None;
            false
        }
    };
    let spline = match crate::spline_tool::target(view, editor) {
        Some(spline) => crate::spline_tool::edit(view, editor, ui, response, projector, spline),
        None => {
            view.spline_drag = None;
            view.spline_lit = None;
            false
        }
    };
    collider || slices || bounds || spline
}

/// The mouse moves the view: the left button with Alt orbits (or pans with Shift, and in 2D), the
/// middle one pans, the wheel zooms, and the right one flies (with the keys when `keys`) or, as a
/// turntable, orbits (or pans with Shift, and in 2D), as `right` says. While `paints`, the left and
/// right buttons are the brush's; while a tool's grip is under the pointer (`grips`), the left
/// button is the grip's, and the right one goes on over it.
fn move_view(
    view: &mut SceneView,
    ui: &egui::Ui,
    response: &egui::Response,
    size: egui::Vec2,
    (paints, grips): (bool, bool),
    keys: bool,
    right: crate::personalization::RightDrag,
) {
    let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
    let first_person = right == crate::personalization::RightDrag::FirstPerson;
    if !paints && response.hovered() && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary)) {
        view.flying = first_person;
        response.request_focus();
    }
    if paints || !first_person || !ui.input(|i| i.pointer.secondary_down()) {
        view.flying = false;
    }
    if view.flying {
        fly(view, ui, size, keys);
        return;
    }
    let delta = response.drag_delta() / size.y;
    // In 2D every drag that moves the view pans it.
    let pans = shift || view.orbit.flat;
    let left = !paints && !grips && alt && response.dragged_by(egui::PointerButton::Primary);
    let turntable = !paints && !first_person && response.dragged_by(egui::PointerButton::Secondary);
    let orbits = left || turntable;
    if response.dragged_by(egui::PointerButton::Middle) || (orbits && pans) {
        view.orbit.pan(Vec2::new(delta.x, delta.y));
    } else if orbits {
        view.orbit.rotate(-delta.x * 3.0, delta.y * 3.0);
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            view.orbit.zoom((-scroll * 0.0025).exp());
        }
    }
}

/// While the right button is held: the mouse turns the view where it stands (pans it in 2D), the
/// wheel sets the speed and, when `keys`, W, A, S, D, Q and E move it.
fn fly(view: &mut SceneView, ui: &egui::Ui, size: egui::Vec2, keys: bool) {
    let (delta, scroll, dt, shift) = ui.input(|i| (i.pointer.delta() / size.y, i.smooth_scroll_delta.y, i.stable_dt.min(0.1), i.modifiers.shift));
    if view.orbit.flat {
        view.orbit.pan(Vec2::new(delta.x, delta.y));
    } else {
        view.orbit.look(-delta.x * 3.0, delta.y * 3.0);
    }
    if view.fly_speed <= 0.0 {
        view.fly_speed = 1.0;
    }
    if scroll != 0.0 {
        view.fly_speed = (view.fly_speed * (scroll * 0.002).exp()).clamp(0.01, 200.0);
    }
    if !keys {
        return;
    }
    let by = ui.input(|i| {
        let axis = |plus: egui::Key, minus: egui::Key| f32::from(u8::from(i.key_down(plus))) - f32::from(u8::from(i.key_down(minus)));
        Vec3::new(axis(egui::Key::D, egui::Key::A), axis(egui::Key::E, egui::Key::Q), axis(egui::Key::W, egui::Key::S))
    });
    if by != Vec3::ZERO {
        let speed = FLY_SPEED * view.fly_speed * if shift { FLY_FAST } else { 1.0 };
        view.orbit.fly(by.normalize() * speed * dt);
        ui.ctx().request_repaint();
    }
}

/// The selected camera's view in the bottom-right corner, framed and labelled.
fn paint_preview(ui: &egui::Ui, texture: egui::TextureId, view: egui::Rect, size: egui::Vec2) {
    let t = crate::theme::tokens(ui);
    let rect = egui::Rect::from_min_size(view.right_bottom() - size - egui::vec2(12.0, 12.0), size);
    let painter = ui.painter_at(view);
    painter.rect_filled(rect.expand(3.0), crate::theme::RADIUS, t.backdrop);
    painter.image(texture, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    let label = egui::Rect::from_min_size(rect.min, egui::vec2(112.0, 18.0));
    painter.rect_filled(label, egui::CornerRadius { nw: 2, ne: 0, sw: 0, se: crate::theme::RADIUS }, t.backdrop);
    painter.text(label.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, "Camera preview", egui::FontId::proportional(12.0), t.text);
}

/// How close a click must be to a camera or light icon to pick it, in points.
const ICON_REACH: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Camera,
    Light,
    /// Point and spot lights.
    Bulb,
}

/// An object without a shape, drawn as an icon so it can be seen and clicked.
struct Icon {
    id: bayleaf_core::StableId,
    kind: IconKind,
    center: egui::Pos2,
    /// Where it is in the world, measured from the view's origin.
    at: Vec3,
    /// Where the object looks or shines, in the world, when that point is in front of the camera.
    toward: Option<Vec3>,
}

/// Every object's world matrix in hierarchy order, without what the view hides (Hidden in Scene
/// View) and what is under it.
fn shown_worlds(editor: &Editor) -> Vec<(bayleaf_core::StableId, bayleaf_core::math::DMat4)> {
    let mut worlds = editor.session.scene().world_matrices();
    if !editor.session.hidden_in_scene_view().is_empty() {
        worlds.retain(|(id, _)| !editor.session.is_hidden_in_scene_view(*id));
    }
    worlds
}

fn scene_icons(editor: &Editor, projector: &gizmo::Projector) -> Vec<Icon> {
    use bayleaf_engine::scene::components::{Camera, DirectionalLight, Light2d, LightKind2d, PointLight, SpotLight};
    let scene = editor.session.scene();
    shown_worlds(editor)
        .into_iter()
        .filter_map(|(id, world)| {
            let kind = if scene.get::<Camera>(id).is_some() {
                IconKind::Camera
            } else if scene.get::<DirectionalLight>(id).is_some() {
                IconKind::Light
            } else if scene.get::<PointLight>(id).is_some() || scene.get::<SpotLight>(id).is_some() || scene.get::<Light2d>(id).is_some() {
                IconKind::Bulb
            } else {
                return None;
            };
            let world = projector.relative(world);
            let origin = world.w_axis.truncate();
            let center = projector.project(origin)?;
            // A 2D spot shines along its own X; other 2D lights along no way in particular. A
            // camera's view lines show where it looks.
            let forward = match scene.get::<Light2d>(id).map(|l| l.kind) {
                _ if kind == IconKind::Camera => None,
                Some(LightKind2d::Spot) => Some(world.transform_vector3(Vec3::X).normalize_or(Vec3::X)),
                Some(_) => None,
                None => Some(world.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z)),
            };
            let toward = forward.map(|f| origin + f * gizmo::handle_length(projector, origin) * 1.2).filter(|p| projector.project(*p).is_some());
            Some(Icon { id, kind, center, at: origin, toward })
        })
        .collect()
}

/// What each camera sees, as thin lines: faint, and the selected camera's in the accent colour;
/// the parts behind a surface in the covered look ([`crate::overlay`]).
/// `game` is the Game view's picture, whose proportions (and pixels, for pixel art) shape them.
fn paint_camera_views(ui: &egui::Ui, editor: &Editor, projector: &gizmo::Projector, game: bayleaf_render::Viewport, clip: egui::Rect) {
    use bayleaf_engine::scene::components::Camera;
    let t = crate::theme::tokens(ui);
    let scene = editor.session.scene();
    let painter = ui.painter().with_clip_rect(clip);
    for (id, world) in shown_worlds(editor) {
        let Some(camera) = scene.get::<Camera>(id) else { continue };
        // A size in the scene, the same at any zoom, like the objects around it.
        let reach = CAMERA_VIEW_REACH;
        let selected = editor.selected == Some(id) || editor.also_selected.contains(&id);
        let stroke = if selected { egui::Stroke::new(1.5, t.accent) } else { egui::Stroke::new(1.0, t.text_muted) };
        for line in camera_view_lines(world, camera, game, reach, projector.origin) {
            crate::overlay::line(&painter, projector, line, stroke);
        }
    }
}

/// How far from a camera its view lines reach at most, in scene units: a far plane thousands of
/// units away would fill the view.
const CAMERA_VIEW_REACH: f32 = 10.0;

/// The edges of what a camera placed by `world` sees in a picture of `viewport`, measured from
/// `origin`: its near plane's outline, its far plane's, and the four lines between their corners
/// (a box for an orthographic camera). The far plane comes no further than `reach` from the
/// camera, so one that sees thousands of units does not fill the view.
fn camera_view_lines(
    world: bayleaf_core::math::DMat4,
    camera: &bayleaf_engine::scene::components::Camera,
    viewport: bayleaf_render::Viewport,
    reach: f32,
    origin: DVec3,
) -> Vec<(Vec3, Vec3)> {
    use bayleaf_engine::scene::components::Projection;
    let view = CameraView::from_camera(world, camera, viewport);
    let inverse = view.view_proj().inverse();
    let shift = (view.origin - origin).as_vec3();
    let (near, far) = (camera.near, camera.far.max(camera.near + 1e-3));
    let shown = far.min(reach.max(near * 2.0));
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let outline = |depth: f32| corners.map(|(x, y)| inverse.project_point3(Vec3::new(x, y, depth)));
    let (near_corners, far_corners) = (outline(0.0), outline(1.0));
    let cut = |n: Vec3, f: Vec3| match camera.projection {
        // Along the line from the eye through the corner.
        Projection::Perspective => view.position + (f - view.position) * (shown / far),
        Projection::Orthographic => n + (f - n) * ((shown - near) / (far - near)),
    };
    let far_corners: [Vec3; 4] = std::array::from_fn(|i| cut(near_corners[i], far_corners[i]));
    let mut lines = Vec::with_capacity(12);
    for i in 0..4 {
        let j = (i + 1) % 4;
        lines.push((near_corners[i], near_corners[j]));
        lines.push((far_corners[i], far_corners[j]));
        lines.push((near_corners[i], far_corners[i]));
    }
    lines.into_iter().map(|(a, b)| (a + shift, b + shift)).collect()
}

/// The selected objects' Effects Areas, Sound Areas, Baked Light Areas, Decals and Reflection
/// Volumes as their boxes' edges, in the accent colour, with the edge where an Effects or Sound
/// Area's fade ends as a dashed box around it, and where a Reflection Volume's starts inside it.
fn paint_effects_areas(ui: &egui::Ui, editor: &Editor, projector: &gizmo::Projector, clip: egui::Rect) {
    use bayleaf_engine::scene::components::{BakedLightArea, Decal, EffectsArea, ReflectionVolume, SoundArea};
    let t = crate::theme::tokens(ui);
    let scene = editor.session.scene();
    let painter = ui.painter().with_clip_rect(clip);
    for (id, world) in shown_worlds(editor) {
        if editor.selected != Some(id) && !editor.also_selected.contains(&id) {
            continue;
        }
        let (size, fade) = if let Some(area) = scene.get::<EffectsArea>(id) {
            (area.size, area.fade_distance)
        } else if let Some(area) = scene.get::<SoundArea>(id) {
            (area.size, area.fade_distance)
        } else if let Some(area) = scene.get::<BakedLightArea>(id) {
            (area.size, 0.0)
        } else if let Some(decal) = scene.get::<Decal>(id) {
            (decal.size, 0.0)
        } else if let Some(volume) = scene.get::<ReflectionVolume>(id) {
            // Its blend distance lies inside the box: the dashed box is where the fade starts.
            (volume.size, -volume.blend_distance)
        } else {
            continue;
        };
        let (scale, rotation, translation) = world.to_scale_rotation_translation();
        let m = projector.relative(bayleaf_core::math::DMat4::from_rotation_translation(rotation, translation));
        let half = Vec3::from(size) * scale.abs().as_vec3() * 0.5;
        for (grow, dashed) in [(0.0, false), (fade, true)] {
            if dashed && grow == 0.0 {
                continue;
            }
            let h = (half + Vec3::splat(grow)).max(Vec3::ZERO);
            let corner = |i: usize| Vec3::new(if i & 1 == 0 { -h.x } else { h.x }, if i & 2 == 0 { -h.y } else { h.y }, if i & 4 == 0 { -h.z } else { h.z });
            for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                let line = (m.transform_point3(corner(a)), m.transform_point3(corner(b)));
                let stroke = egui::Stroke::new(1.5, t.accent);
                if dashed {
                    crate::overlay::dashed(&painter, projector, line, stroke, (6.0, 4.0));
                } else {
                    crate::overlay::line(&painter, projector, line, stroke);
                }
            }
        }
    }
}

/// The selected objects' point and spot lights as how far they reach, in the accent colour: a
/// point light's three rings, a spot's cone ([`bayleaf_render::overlay::light_reach`]).
fn paint_light_reaches(ui: &egui::Ui, editor: &Editor, projector: &gizmo::Projector, clip: egui::Rect) {
    let t = crate::theme::tokens(ui);
    let scene = editor.session.scene();
    let painter = ui.painter().with_clip_rect(clip);
    for (id, world) in shown_worlds(editor) {
        if editor.selected != Some(id) && !editor.also_selected.contains(&id) {
            continue;
        }
        let Some(wire) = bayleaf_render::overlay::light_reach(scene, id, world) else { continue };
        let m = projector.relative(wire.place);
        for (a, b) in &wire.lines {
            crate::overlay::line(&painter, projector, (m.transform_point3(*a), m.transform_point3(*b)), egui::Stroke::new(1.5, t.accent));
        }
    }
}

/// The selected objects' 2D lights as how far they reach on their XY plane, in the accent colour: a
/// point light's circle, a spot's cone. A global light reaches everywhere and draws nothing.
fn paint_lights_2d(ui: &egui::Ui, editor: &Editor, projector: &gizmo::Projector, clip: egui::Rect) {
    use bayleaf_engine::scene::components::{Light2d, LightKind2d};
    let t = crate::theme::tokens(ui);
    let scene = editor.session.scene();
    let painter = ui.painter().with_clip_rect(clip);
    for (id, world) in shown_worlds(editor) {
        if editor.selected != Some(id) && !editor.also_selected.contains(&id) {
            continue;
        }
        let Some(light) = scene.get::<Light2d>(id).filter(|l| l.kind != LightKind2d::Global) else { continue };
        let world = projector.relative(world);
        let origin = world.w_axis.truncate();
        let along = world.transform_vector3(Vec3::X).truncate();
        let aim = if along.length_squared() > 1e-12 { along.y.atan2(along.x) } else { 0.0 };
        let (from, to) = if light.kind == LightKind2d::Spot {
            (aim - light.angle.to_radians() * 0.5, aim + light.angle.to_radians() * 0.5)
        } else {
            (0.0, std::f32::consts::TAU)
        };
        let edge = (0..=64).map(|i| {
            let a = from + (to - from) * i as f32 / 64.0;
            origin + Vec3::new(a.cos(), a.sin(), 0.0) * light.radius
        });
        let outline: Vec<Vec3> =
            if light.kind == LightKind2d::Spot { std::iter::once(origin).chain(edge).chain(std::iter::once(origin)).collect() } else { edge.collect() };
        crate::overlay::path(&painter, projector, &outline, egui::Stroke::new(1.5, t.accent));
    }
}

/// Physics shapes drawn as lines ([`bayleaf_render::overlay::collider_wire`]): every object's with
/// `all`, else the selected objects'; triggers in the warning colour (the Inspector's Trigger
/// switch says which they are without colour).
fn paint_colliders(ui: &egui::Ui, editor: &Editor, models: &mut bayleaf_render::assets::AssetCache, projector: &gizmo::Projector, all: bool, clip: egui::Rect) {
    use bayleaf_engine::scene::components::{Collider, Mesh};
    let base = editor.session.script_dir();
    let mut model_box = |c: &Collider, mesh: Option<&Mesh>| -> Option<(Vec3, Vec3)> {
        let model = models.model_node(&base.join(c.model_path(mesh)?), c.model_node(mesh)).ok()?;
        let (lo, hi) = (Vec3::from(model.min), Vec3::from(model.max));
        Some((hi - lo, (lo + hi) * 0.5))
    };
    let t = crate::theme::tokens(ui);
    let scene = editor.session.scene();
    let painter = ui.painter().with_clip_rect(clip);
    for (id, world) in shown_worlds(editor) {
        if !all && editor.selected != Some(id) && !editor.also_selected.contains(&id) {
            continue;
        }
        let Some(wire) = bayleaf_render::overlay::collider_wire(scene, id, world, &mut model_box) else { continue };
        let m = projector.relative(wire.place);
        let color = if wire.trigger { t.warning } else { t.axis_y };
        for (a, b) in &wire.lines {
            crate::overlay::line(&painter, projector, (m.transform_point3(*a), m.transform_point3(*b)), egui::Stroke::new(1.5, color));
        }
    }
}

/// Cameras as a body with a lens, lights as a sun or a bulb; the selected one in the accent colour
/// with a line toward where it looks or shines. An icon behind a surface is hollow and fainter.
fn paint_icons(ui: &egui::Ui, icons: &[Icon], selected: Option<bayleaf_core::StableId>, projector: &gizmo::Projector, clip: egui::Rect) {
    let t = crate::theme::tokens(ui);
    let painter = ui.painter_at(clip);
    for icon in icons {
        let is_selected = selected == Some(icon.id);
        let color = if is_selected { t.accent } else { t.text };
        let c = icon.center;
        if is_selected && let Some(toward) = icon.toward {
            crate::overlay::line(&painter, projector, (icon.at, toward), egui::Stroke::new(3.0, t.backdrop));
            crate::overlay::line(&painter, projector, (icon.at, toward), egui::Stroke::new(1.5, color));
        }
        let hidden = projector.covered(icon.at);
        let (fill, edge) = crate::overlay::mark(color, egui::Stroke::new(1.5, t.backdrop), hidden);
        match icon.kind {
            IconKind::Camera => {
                let body = egui::Rect::from_center_size(c - egui::vec2(3.0, 0.0), egui::vec2(16.0, 11.0));
                painter.rect(body, 2.0, fill, edge, egui::StrokeKind::Outside);
                let lens = vec![body.right_center(), body.right_center() + egui::vec2(7.0, -6.0), body.right_center() + egui::vec2(7.0, 6.0)];
                painter.add(egui::Shape::convex_polygon(lens, fill, edge));
            }
            IconKind::Bulb => {
                // A bulb: a round glass on a small base.
                painter.circle(c - egui::vec2(0.0, 2.0), 6.5, fill, edge);
                painter.rect(egui::Rect::from_center_size(c + egui::vec2(0.0, 6.5), egui::vec2(6.0, 4.0)), 1.0, fill, edge, egui::StrokeKind::Outside);
            }
            IconKind::Light => {
                for i in 0..8 {
                    let a = i as f32 / 8.0 * std::f32::consts::TAU;
                    let d = egui::vec2(a.cos(), a.sin());
                    let ray = [c + d * 8.0, c + d * 12.0];
                    if hidden {
                        painter.line_segment(ray, egui::Stroke::new(1.5, crate::overlay::faint(color)));
                    } else {
                        painter.line_segment(ray, egui::Stroke::new(3.5, t.backdrop));
                        painter.line_segment(ray, egui::Stroke::new(2.0, color));
                    }
                }
                painter.circle(c, 5.5, fill, edge);
            }
        }
    }
}

/// Draws the handles of `tool` for an object at `world`; `active` is drawn thicker. They are
/// controls drawn on top, so they show whole whatever covers them, unlike the overlays.
fn paint_handles(
    ui: &egui::Ui,
    projector: &gizmo::Projector,
    world: bayleaf_core::math::Mat4,
    tool: gizmo::Tool,
    active: Option<gizmo::Handle>,
    clip: egui::Rect,
) {
    let t = crate::theme::tokens(ui);
    let painter = ui.painter_at(clip);
    // Squares that move in a plane, in the colour of the axis across it, under the arrows.
    if tool == gizmo::Tool::Move {
        for (axis, color) in [t.axis_x, t.axis_y, t.axis_z].into_iter().enumerate() {
            let Some(corners) = gizmo::plane_points(projector, world, axis) else { continue };
            let hot = active == Some(gizmo::Handle::plane(axis));
            let fill = color.gamma_multiply(if hot { 0.8 } else { 0.35 });
            painter.add(egui::Shape::convex_polygon(corners.clone(), fill, egui::Stroke::NONE));
            let mut outline = corners;
            if let Some(&first) = outline.first() {
                outline.push(first);
            }
            painter.add(egui::Shape::line(outline.clone(), egui::Stroke::new(if hot { 3.5 } else { 2.5 }, t.backdrop.gamma_multiply(0.7))));
            painter.add(egui::Shape::line(outline, egui::Stroke::new(if hot { 2.0 } else { 1.0 }, color)));
        }
    }
    for (axis, color) in [t.axis_x, t.axis_y, t.axis_z].into_iter().enumerate() {
        let handle = gizmo::Handle::new(tool, axis);
        let along = gizmo::handle_world_points(projector, world, handle);
        let points: Vec<egui::Pos2> = along.iter().filter_map(|p| projector.project(*p)).collect();
        if points.len() < 2 {
            continue;
        }
        let hot = active == Some(handle);
        let stroke = egui::Stroke::new(if hot { 4.5 } else { 2.5 }, color);
        // A dark edge under each handle keeps it visible on light and dark surfaces alike.
        let under = egui::Stroke::new(stroke.width + 2.0, t.backdrop.gamma_multiply(0.7));
        painter.add(egui::Shape::line(points.clone(), under));
        painter.add(egui::Shape::line(points.clone(), stroke));
        let (Some(&end), Some(&before)) = (points.last(), points.get(points.len().saturating_sub(2))) else { continue };
        let dir = (end - before).normalized();
        let side = egui::vec2(-dir.y, dir.x);
        let size = if hot { 9.0 } else { 7.0 };
        let (fill, edge) = (color, egui::Stroke::new(1.0, t.backdrop));
        match tool {
            gizmo::Tool::Move => {
                let tip = end + dir * size * 1.6;
                painter.add(egui::Shape::convex_polygon(vec![tip, end + side * size, end - side * size], fill, edge));
            }
            gizmo::Tool::Scale => {
                painter.rect(egui::Rect::from_center_size(end, egui::vec2(size, size) * 1.4), 1.0, fill, edge, egui::StrokeKind::Outside);
            }
            gizmo::Tool::Rotate => {}
        }
    }
    // The middle dot; with the Move tool it moves across the view (or over surfaces).
    if let Some(center) = projector.project(world.w_axis.truncate()) {
        let free = tool == gizmo::Tool::Move;
        let hot = free && active == Some(gizmo::Handle::free());
        let radius = if hot {
            6.0
        } else if free {
            4.5
        } else {
            3.5
        };
        painter.circle(center, radius, t.text, egui::Stroke::new(1.0, t.backdrop));
    }
}

/// Draws each skeleton: a line from every joint to its parent, in the model's place (`world`), with
/// a dot at each joint.
fn paint_skeletons(ui: &egui::Ui, projector: &gizmo::Projector, skeletons: &[(bayleaf_core::math::DMat4, Vec<(Vec3, Vec3)>)], clip: egui::Rect) {
    let t = crate::theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(clip);
    for (world, lines) in skeletons {
        let m = projector.relative(*world);
        for (a, b) in lines {
            let (a, b) = (m.transform_point3(*a), m.transform_point3(*b));
            if projector.project(a).is_none() || projector.project(b).is_none() {
                continue;
            }
            // A dark edge under the line keeps it visible over light and dark surfaces alike.
            crate::overlay::line(&painter, projector, (a, b), egui::Stroke::new(3.0, t.backdrop));
            crate::overlay::line(&painter, projector, (a, b), egui::Stroke::new(1.5, t.accent));
            crate::overlay::dot(&painter, projector, b, 2.5, (t.accent, egui::Stroke::NONE));
        }
    }
}

/// The baked walkable ground as a see-through floor with its edges drawn, and each moving agent's way ahead.
fn paint_navigation(ui: &egui::Ui, overlay: &bayleaf_engine::navigation::Overlay, projector: &gizmo::Projector, clip: egui::Rect) {
    let t = crate::theme::tokens(ui);
    let painter = ui.painter().with_clip_rect(clip);
    // A cell's fill, fainter where a surface covers its middle.
    let cell_fill = |corners: &[Vec3], fill: egui::Color32| {
        let middle = corners.iter().copied().sum::<Vec3>() / corners.len().max(1) as f32;
        if projector.covered(middle) { crate::overlay::faint(fill) } else { fill }
    };
    let fill = t.accent.gamma_multiply(0.3);
    for area in overlay.areas.iter() {
        let m = projector.relative(bayleaf_core::math::DMat4::from_translation(area.origin));
        let mut mesh = egui::Mesh::default();
        for cell in &area.cells {
            let world: Vec<Vec3> = cell.iter().map(|c| m.transform_point3(*c)).collect();
            let corners: Option<Vec<egui::Pos2>> = world.iter().map(|c| projector.project(*c)).collect();
            let Some(corners) = corners else { continue };
            let color = cell_fill(&world, fill);
            let first = mesh.vertices.len() as u32;
            for p in corners {
                mesh.colored_vertex(p, color);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
        painter.add(mesh);
        for [a, b] in &area.edges {
            crate::overlay::line(&painter, projector, (m.transform_point3(*a), m.transform_point3(*b)), egui::Stroke::new(1.5, t.accent));
        }
    }
    // The cells Navigation Obstacles cut out of paths: filled in the warning colour and crossed, so
    // they differ from the walkable ground by more than colour.
    let cut_fill = t.warning.gamma_multiply(0.45);
    for area in &overlay.cut {
        let m = projector.relative(bayleaf_core::math::DMat4::from_translation(area.origin));
        let mut mesh = egui::Mesh::default();
        let mut crosses = Vec::with_capacity(area.cells.len());
        for cell in &area.cells {
            let world: Vec<Vec3> = cell.iter().map(|c| m.transform_point3(*c)).collect();
            let corners: Option<Vec<egui::Pos2>> = world.iter().map(|c| projector.project(*c)).collect();
            let Some(corners) = corners else { continue };
            let color = cell_fill(&world, cut_fill);
            let first = mesh.vertices.len() as u32;
            for p in &corners {
                mesh.colored_vertex(*p, color);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
            crosses.push((world[0], world[2]));
        }
        painter.add(mesh);
        for line in crosses {
            crate::overlay::line(&painter, projector, line, egui::Stroke::new(1.0, t.warning));
        }
    }
    for path in &overlay.paths {
        let points: Vec<Vec3> = path.iter().map(|p| projector.relative(bayleaf_core::math::DMat4::from_translation(*p)).transform_point3(Vec3::ZERO)).collect();
        // A dark edge under the line keeps it visible over the floor and over light surfaces.
        crate::overlay::path(&painter, projector, &points, egui::Stroke::new(3.5, t.backdrop));
        crate::overlay::path(&painter, projector, &points, egui::Stroke::new(2.0, t.warning));
        for p in &points {
            crate::overlay::dot(&painter, projector, *p, 3.0, (t.warning, egui::Stroke::NONE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Orbit, camera_view_lines};
    use bayleaf_core::math::{DMat4, DVec3, Vec2};
    use bayleaf_engine::scene::components::{Camera, Projection};
    use bayleaf_render::Viewport;

    /// The near and far outlines' widths and heights, and how far the far one is from the camera.
    fn planes(camera: &Camera, viewport: Viewport, reach: f32) -> ([f32; 2], [f32; 2], f32) {
        let lines = camera_view_lines(DMat4::from_translation(DVec3::new(100.0, 0.0, 0.0)), camera, viewport, reach, DVec3::new(100.0, 0.0, 0.0));
        let size = |pick: usize| {
            let corners: Vec<_> = (0..4).map(|i| lines[i * 3 + pick].0).collect();
            let (lo, hi) = corners.iter().fold((corners[0], corners[0]), |(lo, hi), c| (lo.min(*c), hi.max(*c)));
            [hi.x - lo.x, hi.y - lo.y]
        };
        (size(0), size(1), -lines[1].0.z)
    }

    #[test]
    fn a_camera_s_view_lines_open_out_stop_short_of_a_far_plane_and_take_the_game_s_shape() {
        let wide = Viewport::new(1600.0, 900.0);
        let lens = Camera { far: 5000.0, ..Camera::default() };
        let (near, far, distance) = planes(&lens, wide, 40.0);
        assert!(far[0] > near[0] * 10.0, "a perspective camera's view opens out: {near:?} {far:?}");
        assert!(distance <= 40.0 + 1e-3, "cut at the reach given, not at 5000: {distance}");
        assert!((far[0] / far[1] - 16.0 / 9.0).abs() < 1e-3, "as wide as the Game view for its height");

        let ortho = Camera { projection: Projection::Orthographic, size: 5.0, ..Camera::default() };
        let (near, far, _) = planes(&ortho, wide, 40.0);
        assert!((near[0] - far[0]).abs() < 1e-3 && (near[1] - 10.0).abs() < 1e-3, "an orthographic camera sees a box: {near:?} {far:?}");
        let (tall, _, _) = planes(&ortho, Viewport::new(900.0, 1600.0), 40.0);
        assert!(tall[0] < tall[1] && near[0] > near[1], "its shape follows the picture's");
        let pixels = Camera { pixels_per_unit: 16.0, ..ortho };
        let (whole, _, _) = planes(&pixels, Viewport::new(320.0, 180.0), 40.0);
        assert!((whole[1] - 180.0 / 16.0).abs() < 1e-3, "pixel art shows what whole pixels give: {whole:?}");
    }

    #[test]
    fn looking_turns_the_view_where_the_eye_stands_and_flying_moves_it_where_it_looks() {
        let mut orbit = Orbit::default();
        let eye = orbit.eye();
        let target = orbit.target;
        orbit.look(0.4, -0.2);
        assert!(orbit.eye().distance(eye) < 1e-5, "the eye stays");
        assert!(orbit.target.distance(target) > 0.1, "the view turned");
        let forward = (orbit.target - orbit.eye()).normalize();
        orbit.fly(bayleaf_core::math::Vec3::new(0.0, 0.0, 2.0));
        let went = orbit.eye() - eye;
        assert!((went.length() - 2.0).abs() < 1e-4 && went.normalize().dot(forward) > 0.999, "forward is where it looks: {went:?}");
        let before = orbit.eye();
        orbit.fly(bayleaf_core::math::Vec3::new(0.0, 1.0, 0.0));
        assert!((orbit.eye() - before - DVec3::Y).length() < 1e-5, "up is the world's");
    }

    #[test]
    fn orbit_keeps_its_distance_and_never_flips_over_the_pole() {
        let mut orbit = Orbit::default();
        let before = orbit.eye().distance(orbit.target);
        orbit.rotate(1.0, 10.0);
        assert!((orbit.eye().distance(orbit.target) - before).abs() < 1e-3);
        assert!(orbit.pitch < std::f32::consts::FRAC_PI_2);
    }

    #[test]
    fn panning_moves_target_and_eye_together() {
        let mut orbit = Orbit::default();
        let offset = orbit.eye() - orbit.target;
        orbit.pan(Vec2::new(0.3, 0.2));
        assert!(orbit.target.distance(DVec3::ZERO) > 0.1);
        assert!(((orbit.eye() - orbit.target) - offset).length() < 1e-4);
    }

    #[test]
    fn in_2d_the_view_faces_the_plane_and_pans_along_it() {
        let mut orbit = Orbit { flat: true, ..Orbit::default() };
        orbit.rotate(1.0, 0.5);
        let forward = (orbit.target - orbit.eye()).normalize();
        assert!(forward.z < -0.999, "it looks straight along -Z");
        orbit.pan(Vec2::new(0.3, 0.2));
        assert!(orbit.target.x.abs() > 0.1 && orbit.target.y.abs() > 0.1 && orbit.target.z.abs() < 1e-9);
    }

    #[test]
    fn framing_a_larger_object_moves_further_away() {
        let mut small = Orbit::default();
        small.frame(DVec3::ZERO, 1.0);
        let mut large = Orbit::default();
        large.frame(DVec3::ZERO, 10.0);
        assert!(large.distance > small.distance);
    }
}

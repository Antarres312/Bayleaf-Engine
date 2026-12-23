//! Game interfaces drawn over the game, in the Game view and in the player: every visible
//! Interface component's layout, lowest order first. While the game plays, buttons, toggles,
//! sliders and text fields answer the pointer and the keyboard (Tab moves the focus, Space or
//! Enter presses, arrow keys move a slider), and what the player does goes to the object's
//! scripts. Each element is a node in the accessibility tree with its role and its text, so the
//! game's interface reads like the editor's. Outside play mode the interface shows as it is
//! written, as a preview.
//!
//! On-screen controls (virtual sticks and on-screen buttons) show on touch devices, or always when
//! they say so. A finger that starts on one holds it (and the game does not get that finger), as
//! does the mouse; with the focus, the arrow keys lean a stick and Space or Enter holds a button.
//! What they hold goes to the session for the Input Map's `screen:` bindings.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_core::StableId;
use bayleaf_engine::Session;
use bayleaf_engine::interface::{Input, Loaded};
use bayleaf_engine::scene::components::Interface;
use bayleaf_interface::{Color, Kind, Placed, TextAlign, TextMeasure};

/// Layout and style files read, images on the GPU, and what is being typed into text fields.
#[derive(Default)]
pub struct GameInterfaces {
    /// By layout path: when the layout and its style files last changed, and what they read as.
    files: HashMap<PathBuf, Cached>,
    /// By image path: when it changed, and its picture (or `None` when it could not be read).
    images: HashMap<PathBuf, (Option<SystemTime>, Option<egui::TextureHandle>)>,
    /// Camera Pictures' sizes by their file's path: when it changed, and its size (or `None` when
    /// it could not be read).
    picture_sizes: HashMap<PathBuf, (Option<SystemTime>, Option<[u32; 2]>)>,
    /// The Camera Pictures the program drew this frame, by their file as the cameras name them
    /// (see [`GameInterfaces::set_pictures`]): the texture egui draws.
    pictures: HashMap<String, egui::TextureId>,
    /// An image drawn since [`GameInterfaces::with_pictures`] began names a Camera Picture.
    names_picture: bool,
    /// A text field's text while the player types, by object and element name.
    typing: HashMap<(StableId, String), String>,
    /// How far each list is scrolled, in points, by object and the list's name (or its place
    /// among the elements, for a list without one).
    scroll: HashMap<(StableId, String), f32>,
    /// The gamepad's buttons last frame and this frame (bits as `PAD_BUTTONS`).
    pad_before: u32,
    pad_now: u32,
    /// Fingers holding an on-screen control, by the window's number for each: the control's name
    /// and where the finger is.
    held: HashMap<u64, (String, egui::Pos2)>,
    /// Fingers the game has (they started on the game view, not on a control).
    game_fingers: HashSet<u64>,
    /// Fingers that started on a world panel where an element takes the pointer: the panel's,
    /// not the game's.
    pub(crate) world_fingers: HashSet<u64>,
    /// While a world panel is drawn: the boxes of its elements that take the pointer.
    pub(crate) taking: Option<Vec<egui::Rect>>,
    /// While a world panel is drawn: its object (each panel is a context of its own, with its own
    /// focus).
    pub(crate) panel: Option<StableId>,
    /// The mouse stands in for a finger now (the Input Map's `touchFromMouse`).
    mouse_finger: bool,
    /// The on-screen controls drawn in the last frame and this one: name and box.
    screen_rects: Vec<(String, egui::Rect)>,
    screen_rects_next: Vec<(String, egui::Rect)>,
    /// The on-screen controls as the player holds them this frame.
    screen_next: BTreeMap<String, bayleaf_engine::script::ScreenControl>,
    /// The project's fonts, registered with egui.
    fonts: crate::game_fonts::GameFonts,
    /// By object: how many times scripts and commands had moved its interface's focus when it
    /// was last followed here (`InterfaceState::focus_asked`).
    focus_followed: HashMap<StableId, u64>,
    /// The named element the focus was on last frame (by object and name), in the screen's
    /// interfaces (`None`) and in each world panel, to tell the scripts when the player moves it.
    focus_before: HashMap<Option<StableId>, (StableId, String)>,
}

/// The finger number the mouse takes when it stands in for one.
const MOUSE_FINGER: u64 = u64::MAX;

/// Gamepad buttons the interface answers, as bits of `bayleaf_script::PAD_BUTTONS`.
const PAD_SOUTH: u32 = 1 << 0;
const PAD_UP: u32 = 1 << 12;
const PAD_DOWN: u32 = 1 << 13;
const PAD_LEFT: u32 = 1 << 14;
const PAD_RIGHT: u32 = 1 << 15;

impl GameInterfaces {
    /// The project's fonts as egui draws them.
    pub(crate) fn fonts_mut(&mut self) -> &mut crate::game_fonts::GameFonts {
        &mut self.fonts
    }

    /// Whether a script or a command moved `object`'s interface's focus to an element since it
    /// was last followed (so the keyboard and the gamepad go where it was moved).
    pub(crate) fn focus_moved(&self, object: StableId, state: &bayleaf_engine::interface::InterfaceState) -> bool {
        state.focus.is_some() && state.focus_asked != self.focus_followed.get(&object).copied().unwrap_or(0)
    }

    /// The gamepad this frame: the D-pad moves the focus between the interface's controls, and the
    /// bottom face button presses the one with the focus.
    pub fn set_pad(&mut self, pad: Option<&bayleaf_engine::script::Pad>) {
        self.pad_before = self.pad_now;
        self.pad_now = pad.map_or(0, |p| p.buttons);
    }

    /// Buttons that went down this frame.
    fn pad_pressed(&self) -> u32 {
        self.pad_now & !self.pad_before
    }

    /// Runs `draw` with no gamepad, for an interface the gamepad is not driving now.
    /// Shows the Camera Pictures `pictures` (each one's file as its camera names it, and the
    /// texture egui draws of it, valid in the context the interfaces are drawn in) in the images
    /// that name them, until set again. An image naming a picture not among them shows black, as
    /// the picture's stand-in does in the scene.
    pub fn set_pictures(&mut self, pictures: impl IntoIterator<Item = (String, egui::TextureId)>) {
        self.pictures = pictures.into_iter().map(|(path, id)| (picture_key(&path), id)).collect();
    }

    /// Draws with the Camera Pictures `pictures` in place of those set (a world panel draws in a
    /// context of its own, where the program's textures are not), then gives those back. Says too
    /// whether an image named a Camera Picture.
    pub(crate) fn with_pictures<T>(&mut self, pictures: impl IntoIterator<Item = (String, egui::TextureId)>, draw: impl FnOnce(&mut Self) -> T) -> (T, bool) {
        let before = std::mem::take(&mut self.pictures);
        self.set_pictures(pictures);
        self.names_picture = false;
        let out = draw(self);
        self.pictures = before;
        (out, self.names_picture)
    }

    pub fn without_pad<T>(&mut self, draw: impl FnOnce(&mut Self) -> T) -> T {
        let (before, now) = (self.pad_before, self.pad_now);
        self.pad_before = 0;
        self.pad_now = 0;
        let out = draw(self);
        self.pad_before = before;
        self.pad_now = now;
        out
    }
}

/// A list's key in [`GameInterfaces::scroll`]: its name, else its place in the tree.
fn list_key(element: &bayleaf_interface::Element, index: usize) -> String {
    if element.name.is_empty() { format!("#{index}") } else { element.name.clone() }
}

struct Cached {
    /// The layout's, then its style and part files'.
    stamps: Vec<bayleaf_core::files::Stamp>,
    styles: Vec<PathBuf>,
    loaded: Result<Arc<Loaded>, String>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    bayleaf_core::files::modified(path)
}

impl GameInterfaces {
    /// A layout and its styles, read again when any of the files changed.
    fn load(&mut self, base: &Path, layout: &str) -> Result<Arc<Loaded>, String> {
        let path = base.join(layout);
        if let Some(cached) = self.files.get(&path)
            && std::iter::once(&path).chain(&cached.styles).zip(&cached.stamps).all(|(p, stamp)| stamp.unchanged(p))
        {
            return cached.loaded.clone();
        }
        let stamp = bayleaf_core::files::Stamp::of(&path);
        let loaded = bayleaf_engine::interface::load(base, layout).map(Arc::new);
        // Its style and part files: a change to any of them reads it again.
        let styles: Vec<PathBuf> = loaded.as_ref().map(|l| l.files.iter().map(|s| base.join(s)).collect()).unwrap_or_default();
        // A style read before its stamp was taken and written in between is near its stamp's time,
        // so it is read again too.
        let stamps = std::iter::once(stamp).chain(styles.iter().map(bayleaf_core::files::Stamp::of)).collect();
        self.files.insert(path, Cached { stamps, styles, loaded: loaded.clone() });
        loaded
    }

    /// Puts every image the tree shows on the GPU, once each (again when the file changes). An image
    /// with a stand-in in the language the game plays in is kept by the stand-in's path, so a
    /// change of language shows the other picture at once.
    fn load_images(&mut self, ctx: &egui::Context, base: &Path, root: &bayleaf_interface::Element) {
        for element in root.walk().into_iter().filter(|e| !e.image.is_empty()) {
            let path = bayleaf_core::files::stand_in(&base.join(&element.image)).into_owned();
            let stamp = modified(&path);
            // A Camera Picture's pixels come from its camera: only its size is read.
            if element.shows_picture() {
                if !self.picture_sizes.get(&path).is_some_and(|(seen, _)| *seen == stamp) {
                    let size = bayleaf_render::assets::picture::PictureFile::load(&path).ok().map(|p| [p.width, p.height]);
                    self.picture_sizes.insert(path, (stamp, size));
                }
                continue;
            }
            if self.images.get(&path).is_some_and(|(seen, _)| *seen == stamp) {
                continue;
            }
            let texture = bayleaf_render::assets::load_image(&path).ok().map(|image| {
                let picture = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
                ctx.load_texture(path.display().to_string(), picture, egui::TextureOptions::LINEAR)
            });
            self.images.insert(path, (stamp, texture));
        }
    }
}

/// Text sizes from egui's fonts (the project's, see `crate::game_fonts`), image sizes from the
/// pictures loaded.
struct Measure<'a> {
    painter: &'a egui::Painter,
    images: &'a HashMap<PathBuf, (Option<SystemTime>, Option<egui::TextureHandle>)>,
    picture_sizes: &'a HashMap<PathBuf, (Option<SystemTime>, Option<[u32; 2]>)>,
    base: &'a Path,
    fonts: std::cell::RefCell<&'a mut crate::game_fonts::GameFonts>,
    /// The language the game plays in, which chooses the game's font.
    language: &'a str,
}

impl TextMeasure for Measure<'_> {
    fn text(&self, text: &str, style: &bayleaf_interface::Style, wrap: Option<f32>) -> [f32; 2] {
        if text.is_empty() {
            return [0.0, 0.0];
        }
        let family = self.fonts.borrow_mut().family(self.painter.ctx(), self.base, style, self.language);
        let galley = self.painter.layout(text.to_owned(), egui::FontId::new(style.font_size, family), egui::Color32::WHITE, wrap.unwrap_or(f32::INFINITY));
        [galley.size().x.ceil(), galley.size().y.ceil()]
    }

    fn image(&self, path: &str) -> Option<[f32; 2]> {
        if bayleaf_render::assets::picture::is_picture(path) {
            let size = self.picture_sizes.get(&*bayleaf_core::files::stand_in(&self.base.join(path)))?.1?;
            return Some([size[0] as f32, size[1] as f32]);
        }
        let texture = self.images.get(&*bayleaf_core::files::stand_in(&self.base.join(path)))?.1.as_ref()?;
        let size = texture.size_vec2();
        Some([size.x, size.y])
    }
}

fn color32(color: Color, opacity: f32) -> egui::Color32 {
    let [r, g, b, a] = color.0;
    egui::Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * opacity.clamp(0.0, 1.0)).round() as u8)
}

/// Passes this frame's fingers on the game view `area` to the session, for gestures and `touch:`
/// bindings, except those that start on an on-screen control (drawn in the last frame): those hold
/// the control. With the Input Map's `touchFromMouse`, the left mouse button acts as a finger too.
/// Returns whether the pointer comes from a finger now while the Input Map says touch does not
/// stand in for the mouse (`mouseFromTouch` off): the game then sees no pointer.
pub fn feed_touches(ui: &egui::Ui, area: egui::Rect, session: &mut Session, cache: &mut GameInterfaces) -> bool {
    feed_touches_scaled(ui, area, 1.0, session, cache)
}

/// [`feed_touches`] for a game shown `scale` times its size (points of `area` per game point):
/// the game hears where fingers are in its own points.
pub fn feed_touches_scaled(ui: &egui::Ui, area: egui::Rect, scale: f32, session: &mut Session, cache: &mut GameInterfaces) -> bool {
    use bayleaf_engine::script::touch::{Phase, TouchEvent};
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let settings = session.touch_settings();
    let (touches, touching) = ui.input(|i| {
        let touches: Vec<(u64, egui::TouchPhase, egui::Pos2)> = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Touch { id, phase, pos, .. } => Some((id.0, *phase, *pos)),
                _ => None,
            })
            .collect();
        (touches, i.any_touches())
    });
    let at = |pos: egui::Pos2| [(pos.x - area.left()) / scale, (pos.y - area.top()) / scale];
    let mut events = Vec::new();
    for (finger, phase, pos) in &touches {
        let finger = *finger;
        match phase {
            egui::TouchPhase::Start => {
                if let Some((name, _)) = cache.screen_rects.iter().find(|(_, r)| r.contains(*pos)) {
                    // The screen's controls are over the world's panels.
                    cache.world_fingers.remove(&finger);
                    cache.held.insert(finger, (name.clone(), *pos));
                } else if cache.world_fingers.contains(&finger) {
                    // A world panel has it (see `WorldInterfaces::prepare`).
                } else if area.contains(*pos) {
                    cache.game_fingers.insert(finger);
                    events.push(TouchEvent { finger, phase: Phase::Start, position: at(*pos) });
                }
            }
            egui::TouchPhase::Move => {
                if let Some(held) = cache.held.get_mut(&finger) {
                    held.1 = *pos;
                } else if cache.game_fingers.contains(&finger) {
                    events.push(TouchEvent { finger, phase: Phase::Move, position: at(*pos) });
                }
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                cache.held.remove(&finger);
                cache.world_fingers.remove(&finger);
                if cache.game_fingers.remove(&finger) {
                    let phase = if *phase == egui::TouchPhase::End { Phase::End } else { Phase::Cancel };
                    events.push(TouchEvent { finger, phase, position: at(*pos) });
                }
            }
        }
    }
    // The mouse as a finger, while no real finger touches.
    let (down, pointer) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
    if settings.touch_from_mouse && touches.is_empty() && !touching {
        match (down, cache.mouse_finger, pointer) {
            (true, false, Some(pos)) if area.contains(pos) && !cache.screen_rects.iter().any(|(_, r)| r.contains(pos)) => {
                cache.mouse_finger = true;
                events.push(TouchEvent { finger: MOUSE_FINGER, phase: Phase::Start, position: at(pos) });
            }
            (true, true, Some(pos)) => events.push(TouchEvent { finger: MOUSE_FINGER, phase: Phase::Move, position: at(pos) }),
            (false, true, _) => {
                cache.mouse_finger = false;
                let pos = pointer.unwrap_or(area.center());
                events.push(TouchEvent { finger: MOUSE_FINGER, phase: Phase::End, position: at(pos) });
            }
            _ => {}
        }
    } else if cache.mouse_finger {
        cache.mouse_finger = false;
        events.push(TouchEvent { finger: MOUSE_FINGER, phase: Phase::Cancel, position: [0.0, 0.0] });
    }
    session.add_touch_events(&events, [area.width() / scale, area.height() / scale]);
    !settings.mouse_from_touch && (touching || !touches.is_empty())
}

/// Draws every visible Interface of the scene inside `area`. With `interactive`, its controls
/// answer the player and the session hears about it. Returns whether the pointer is over an
/// element that takes it, so the game does not also get its clicks.
pub fn show(ui: &mut egui::Ui, area: egui::Rect, session: &mut Session, cache: &mut GameInterfaces, interactive: bool) -> bool {
    show_scaled(ui, area, 1.0, session, cache, interactive)
}

/// [`show`] for a game shown `scale` times its size (points of `area` per game point): the
/// interfaces lay out as on a screen `area / scale` points large, then shrink or grow by `scale`.
pub fn show_scaled(ui: &mut egui::Ui, area: egui::Rect, scale: f32, session: &mut Session, cache: &mut GameInterfaces, interactive: bool) -> bool {
    let blocked = show_screen(ui, area, scale, session, cache, interactive);
    if interactive {
        // The on-screen controls as held this frame, and where they are for the next.
        cache.screen_rects = std::mem::take(&mut cache.screen_rects_next);
        session.set_screen_controls(std::mem::take(&mut cache.screen_next));
    } else {
        cache.held.clear();
        cache.game_fingers.clear();
        cache.world_fingers.clear();
        cache.screen_rects.clear();
        cache.screen_rects_next.clear();
        cache.screen_next.clear();
    }
    blocked
}

fn show_screen(ui: &mut egui::Ui, area: egui::Rect, scale: f32, session: &mut Session, cache: &mut GameInterfaces, interactive: bool) -> bool {
    let scene = session.scene();
    let mut list: Vec<(StableId, Interface)> = scene
        .active_world_matrices()
        .into_iter()
        .filter_map(|(id, _)| scene.get::<Interface>(id).cloned().map(|c| (id, c)))
        .filter(|(_, c)| !c.layout.is_empty() && c.space != "world")
        .collect();
    list.sort_by_key(|(_, c)| c.order);
    show_list(ui, area, scale, session, cache, interactive, list)
}

/// Draws `list` (interfaces, lowest order first) inside `area`, `scale` times their size; see
/// [`show_scaled`].
pub(crate) fn show_list(
    ui: &mut egui::Ui,
    area: egui::Rect,
    scale: f32,
    session: &mut Session,
    cache: &mut GameInterfaces,
    interactive: bool,
    list: Vec<(StableId, Interface)>,
) -> bool {
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p));
    let mut blocked = false;
    let base = session.script_dir();
    let game = session.game_state();
    let text = session.game_text();
    cache.fonts.refresh(session);
    let language = text.as_ref().map_or_else(|| cache.fonts.default_language(), |t| t.language());
    let mut inputs: Vec<(StableId, String, Input)> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let painter = ui.painter_at(area);
    // The controls drawn, in order, for the D-pad to move the focus between.
    let mut controls: Vec<(egui::Id, egui::Rect)> = Vec::new();
    // The named elements the focus can be on, by object, and the focus scripts asked for.
    let mut focusable: Vec<(StableId, String, egui::Id)> = Vec::new();
    let mut asked: Vec<(StableId, Option<String>, u64)> = Vec::new();
    let touch_device = session.touch_device();
    for (object, component) in list {
        let state = session.interface_state(object);
        if !state.and_then(|s| s.visible).unwrap_or(component.visible) {
            continue;
        }
        if let Some(state) = state.filter(|s| interactive && s.focus_asked != cache.focus_followed.get(&object).copied().unwrap_or(0)) {
            asked.push((object, state.focus.clone(), state.focus_asked));
        }
        let loaded = match cache.load(&base, &component.layout) {
            Ok(loaded) => loaded,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let mut root = bayleaf_engine::interface::shown(&loaded.root, state, game.as_ref(), text.as_deref());
        // Lists show where the player scrolled them.
        {
            let mut index = 0;
            let mut pending = vec![&mut root];
            while let Some(element) = pending.pop() {
                if element.kind == bayleaf_interface::Kind::List
                    && let Some(offset) = cache.scroll.get(&(object, list_key(element, index)))
                {
                    element.value = f64::from(*offset);
                }
                // A language menu's button names its language in the language's own font.
                if let Some(code) = element.name.strip_prefix(bayleaf_interface::LANGUAGE_MESSAGE)
                    && element.kind == bayleaf_interface::Kind::Button
                    && let Some(font) = cache.fonts.own_font(code)
                {
                    element.style.entry("fontFamily".to_owned()).or_insert(font);
                }
                index += 1;
                pending.extend(element.children.iter_mut().rev());
            }
        }
        let list_index: HashMap<*const bayleaf_interface::Element, usize> =
            root.walk().into_iter().enumerate().map(|(i, e)| (std::ptr::from_ref(e), i)).collect();
        cache.load_images(ui.ctx(), &base, &root);
        let right_to_left = bayleaf_engine::scene::text::right_to_left(&language);
        let placed = {
            let measure = Measure {
                painter: &painter,
                images: &cache.images,
                picture_sizes: &cache.picture_sizes,
                base: &base,
                fonts: std::cell::RefCell::new(&mut cache.fonts),
                language: &language,
            };
            let mut placed = bayleaf_interface::layout(&root, &loaded.styles, [area.width(), area.height()], scale, &measure);
            // A language read from right to left reads the interface from the right too.
            if right_to_left {
                bayleaf_interface::mirror(&mut placed, area.width());
            }
            placed
        };
        for (index, item) in placed.iter().enumerate() {
            // An on-screen control shown on touch devices, on another, neither shows nor takes the pointer.
            if item.element.kind.is_on_screen() && item.element.shown == bayleaf_interface::Shown::Touch && !touch_device {
                continue;
            }
            let takes = bayleaf_interface::blocks_pointer(item.element, &item.style);
            if let Some(p) = pointer
                && !blocked
                && to_screen(item.clip, area).contains(p)
                && takes
            {
                blocked = true;
            }
            if let Some(taking) = cache.taking.as_mut()
                && takes
            {
                taking.push(to_screen(item.clip, area));
            }
            let drawing = Drawing { painter: &painter, area, object, base: &base, interactive, language: &language, right_to_left };
            draw(ui, &drawing, index, item, cache, &mut inputs);
            let answers = (item.element.kind.is_control() || !item.element.on_click.is_empty()) && item.element.kind != bayleaf_interface::Kind::TextField;
            let id = ui.scope_id().with(("game interface", object, index));
            if interactive && answers && item.clip.w > 0.0 && item.clip.h > 0.0 {
                controls.push((id, to_screen(item.clip, area)));
            }
            if interactive && !item.element.name.is_empty() && (answers || item.element.kind == bayleaf_interface::Kind::TextField) {
                focusable.push((object, item.element.name.clone(), id));
            }
            // A list that holds more than it shows scrolls under the wheel, with a bar along its side.
            if let Some([offset, most]) = item.scroll {
                let clip = to_screen(item.clip, area);
                if interactive && pointer.is_some_and(|p| clip.contains(p)) {
                    let wheel = ui.input(|i| i.smooth_scroll_delta.y);
                    if wheel != 0.0 {
                        let key = list_key(item.element, list_index.get(&std::ptr::from_ref(item.element)).copied().unwrap_or(index));
                        cache.scroll.insert((object, key), (offset - wheel).clamp(0.0, most));
                    }
                }
                let rect = to_screen(item.rect, area);
                let shown = rect.height() / (rect.height() + most);
                // On the side the reading ends on.
                let side = if right_to_left { rect.left() + 1.0 } else { rect.right() - 5.0 };
                let bar = egui::Rect::from_min_size(
                    egui::pos2(side, rect.top() + (rect.height() - rect.height() * shown) * (offset / most)),
                    egui::vec2(4.0, rect.height() * shown),
                );
                painter.with_clip_rect(clip).rect_filled(bar, 2.0, color32(item.style.accent, item.style.opacity * 0.8));
            }
        }
    }
    pad_focus(ui, cache.pad_pressed(), &controls);
    follow_focus(ui, cache, &focusable, &asked, |object, name| session.interface_state(object).and_then(|s| s.focus.as_deref()) == Some(name), &mut inputs);
    for (object, element, input) in inputs {
        if let Err(problem) = session.interface_input(object, &element, input) {
            problems.push(problem);
        }
    }
    // A layout or style that does not read says so over the game, instead of showing nothing.
    if !problems.is_empty() {
        let t = crate::theme::tokens(ui);
        let text = crate::i18n::tf("Interface: {problem}", &[("problem", &problems.join("; "))]);
        let galley = painter.layout(text, egui::FontId::proportional(13.0), t.on_warning, area.width() - 16.0);
        let at = area.left_top() + egui::vec2(8.0, 8.0);
        painter.rect_filled(egui::Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, t.warning);
        painter.galley(at, galley, t.on_warning);
    }
    blocked
}

/// Keeps the focus and the interfaces' own say of it together: the focus moves to the element a
/// script or a command asked for (`asked`: by object, the element and how many times it was asked),
/// and when the player moves it to a named element (`focusable`) that the interface does not yet
/// say has it (`said`), its scripts hear `focused:<name>`.
fn follow_focus(
    ui: &egui::Ui,
    cache: &mut GameInterfaces,
    focusable: &[(StableId, String, egui::Id)],
    asked: &[(StableId, Option<String>, u64)],
    said: impl Fn(StableId, &str) -> bool,
    inputs: &mut Vec<(StableId, String, Input)>,
) {
    let focused = ui.memory(|m| m.focused());
    let now = focused.and_then(|f| focusable.iter().find(|(_, _, id)| *id == f)).map(|(object, name, _)| (*object, name.clone()));
    let before = cache.focus_before.get(&cache.panel);
    if now.as_ref() != before {
        if let Some((object, name)) = &now
            && !said(*object, name)
        {
            inputs.push((*object, name.clone(), Input::Focused));
        }
        match now {
            Some(now) => cache.focus_before.insert(cache.panel, now),
            None => cache.focus_before.remove(&cache.panel),
        };
    }
    for (object, name, count) in asked {
        if let Some((_, _, id)) = focusable.iter().find(|(o, n, _)| o == object && Some(n) == name.as_ref()) {
            ui.memory_mut(|m| m.request_focus(*id));
        }
        cache.focus_followed.insert(*object, *count);
    }
}

/// Moves the focus to the control the D-pad points at from the focused one (the nearest along
/// that way, preferring ones in line), or to the first control when none has it.
fn pad_focus(ui: &egui::Ui, pressed: u32, controls: &[(egui::Id, egui::Rect)]) {
    let direction = match () {
        () if pressed & PAD_UP != 0 => egui::vec2(0.0, -1.0),
        () if pressed & PAD_DOWN != 0 => egui::vec2(0.0, 1.0),
        () if pressed & PAD_LEFT != 0 => egui::vec2(-1.0, 0.0),
        () if pressed & PAD_RIGHT != 0 => egui::vec2(1.0, 0.0),
        () => return,
    };
    let focused = ui.memory(|m| m.focused());
    let Some(from) = controls.iter().find(|(id, _)| Some(*id) == focused).map(|(_, r)| r.center()) else {
        if let Some((first, _)) = controls.first() {
            ui.memory_mut(|m| m.request_focus(*first));
        }
        return;
    };
    let best = controls
        .iter()
        .filter_map(|(id, rect)| {
            let delta = rect.center() - from;
            let along = delta.dot(direction);
            (along > 1.0).then(|| (*id, along + (delta - direction * along).length() * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = best {
        ui.memory_mut(|m| m.request_focus(id));
    }
}

/// Screen sizes the preview offers: a name and width by height in points.
pub(crate) const PREVIEW_SCREENS: [(&str, [f32; 2]); 4] =
    [("1280 x 720", [1280.0, 720.0]), ("1920 x 1080", [1920.0, 1080.0]), ("800 x 600", [800.0, 600.0]), ("Phone, upright (390 x 844)", [390.0, 844.0])];

/// A preview drawn: its box, and where each element landed with its place in the tree (child
/// indices from the root).
pub(crate) struct Previewed {
    pub area: egui::Rect,
    pub elements: Vec<(egui::Rect, Vec<usize>)>,
}

/// The layout file `layout` (relative to `base`) read, again when it or its style files change.
pub(crate) fn loaded(cache: &mut GameInterfaces, base: &Path, layout: &str) -> Result<Arc<Loaded>, String> {
    cache.load(base, layout)
}

/// Every element of `shown` (the layout with its parts in place) by its address, with its place
/// in `file`'s tree (as the file holds it): everything a part put in place is the part's.
fn places(file: &bayleaf_interface::Element, shown: &bayleaf_interface::Element) -> HashMap<*const bayleaf_interface::Element, Vec<usize>> {
    let mut out = HashMap::new();
    let mut pending = vec![(file, shown, Vec::new())];
    while let Some((file, shown, at)) = pending.pop() {
        if file.kind == bayleaf_interface::Kind::Part {
            for inner in shown.walk() {
                out.insert(std::ptr::from_ref(inner), at.clone());
            }
            continue;
        }
        for (i, (f, s)) in file.children.iter().zip(&shown.children).enumerate() {
            let mut child_at = at.clone();
            child_at.push(i);
            pending.push((f, s, child_at));
        }
        out.insert(std::ptr::from_ref(shown), at);
    }
    out
}

/// The layout file `layout` (relative to `base`) as a game `screen` points wide and high shows it,
/// made smaller to fit `room`. It does not answer the pointer: it is a picture of the layout.
pub(crate) fn preview(
    ui: &mut egui::Ui,
    room: egui::Vec2,
    screen: [f32; 2],
    base: &Path,
    layout: &str,
    cache: &mut GameInterfaces,
) -> Result<Previewed, String> {
    let loaded = cache.load(base, layout)?;
    let fit = (room.x / screen[0]).min(room.y / screen[1]).min(1.0);
    // Centred across the room it has.
    let size = egui::vec2(screen[0] * fit, screen[1] * fit);
    let (room_rect, _) = ui.allocate_exact_size(egui::vec2(room.x.min(ui.available_width()).max(size.x), size.y), egui::Sense::hover());
    let area = egui::Rect::from_center_size(egui::pos2(room_rect.center().x, room_rect.center().y), size);
    let painter = ui.painter_at(area);
    // A dark backdrop stands for the game behind the interface.
    painter.rect_filled(area, 2.0, egui::Color32::from_rgb(28, 32, 40));
    // Its edge, so the screen's size shows against the panel.
    ui.painter().rect_stroke(area, 2.0, egui::Stroke::new(1.0, crate::theme::tokens(ui).text_muted), egui::StrokeKind::Outside);
    let root = loaded.root.clone();
    cache.load_images(ui.ctx(), base, &root);
    let language = cache.fonts.default_language();
    let right_to_left = bayleaf_engine::scene::text::right_to_left(&language);
    let placed = {
        let measure = Measure {
            painter: &painter,
            images: &cache.images,
            picture_sizes: &cache.picture_sizes,
            base,
            fonts: std::cell::RefCell::new(&mut cache.fonts),
            language: &language,
        };
        let mut placed = bayleaf_interface::layout(&root, &loaded.styles, [area.width(), area.height()], fit, &measure);
        if right_to_left {
            bayleaf_interface::mirror(&mut placed, area.width());
        }
        placed
    };
    let drawing = Drawing { painter: &painter, area, object: StableId::from_u128(0), base, interactive: false, language: &language, right_to_left };
    let mut inputs = Vec::new();
    for (index, item) in placed.iter().enumerate() {
        draw(ui, &drawing, index, item, cache, &mut inputs);
    }
    let at = places(&loaded.layout.root, &root);
    let elements = placed.iter().filter_map(|p| Some((to_screen(p.rect, area), at.get(&std::ptr::from_ref(p.element))?.clone()))).collect();
    Ok(Previewed { area, elements })
}

fn to_screen(rect: bayleaf_interface::Rect, area: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(area.min + egui::vec2(rect.x, rect.y), egui::vec2(rect.w, rect.h))
}

/// Where one interface is drawn, and whether it answers the player.
struct Drawing<'a> {
    painter: &'a egui::Painter,
    area: egui::Rect,
    object: StableId,
    base: &'a Path,
    interactive: bool,
    /// The language the game plays in, which chooses the game's font.
    language: &'a str,
    /// Whether that language reads from right to left: the layout is mirrored, text starts on the
    /// right and bars fill from it.
    right_to_left: bool,
}

/// An image element's picture filling `inner`: cut in nine when its style gives slices, whole
/// otherwise; as in a mirror when `mirrored` (a pointing image, while the game plays in a language
/// read from right to left).
pub(crate) fn draw_image(painter: &egui::Painter, texture: &egui::TextureHandle, inner: egui::Rect, style: &bayleaf_interface::Style, mirrored: bool) {
    draw_texture(painter, (texture.id(), texture.size_vec2()), inner, style, mirrored);
}

/// [`draw_image`] for the texture `id` of `size` pixels (a Camera Picture's).
fn draw_texture(painter: &egui::Painter, (id, size): (egui::TextureId, egui::Vec2), inner: egui::Rect, style: &bayleaf_interface::Style, mirrored: bool) {
    let tint = color32(Color([255, 255, 255, 255]), style.opacity);
    let into = bayleaf_interface::Rect { x: inner.left(), y: inner.top(), w: inner.width(), h: inner.height() };
    let mut parts = bayleaf_interface::nine_slices(into, [size.x, size.y], style.slices, style.slice_size);
    if mirrored {
        bayleaf_interface::mirror_slices(&mut parts, into);
    }
    for (place, shows) in parts {
        let place = egui::Rect::from_min_size(egui::pos2(place.x, place.y), egui::vec2(place.w, place.h));
        let uv = egui::Rect::from_min_size(egui::pos2(shows.x, shows.y), egui::vec2(shows.w, shows.h));
        painter.image(id, place, uv, tint);
    }
}

/// A Camera Picture's path as the layouts and the cameras name it, the same either way.
fn picture_key(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

/// What an on-screen control holds now: from a finger on it, else the mouse held on it, else the
/// keyboard while it has the focus (arrow keys lean a stick, Space or Enter holds a button).
fn on_screen_state(
    ui: &egui::Ui,
    rect: egui::Rect,
    element: &bayleaf_interface::Element,
    response: Option<&egui::Response>,
    cache: &GameInterfaces,
) -> bayleaf_engine::script::ScreenControl {
    let finger = cache.held.values().find(|(name, _)| !name.is_empty() && *name == element.name).map(|(_, at)| *at);
    let mouse = response.filter(|r| r.is_pointer_button_down_on()).and_then(|_| ui.input(|i| i.pointer.interact_pos()));
    let focused = response.is_some_and(egui::Response::has_focus);
    if let Some(r) = response.filter(|_| focused) {
        // The arrow keys lean the stick (or are the button's), not move the focus.
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    }
    let touched = finger.or(mouse);
    match element.kind {
        Kind::Stick => {
            let box_ = bayleaf_interface::Rect { x: rect.left(), y: rect.top(), w: rect.width(), h: rect.height() };
            let mut value = touched.map_or([0.0, 0.0], |p| bayleaf_interface::stick_value(box_, [p.x, p.y]));
            if focused && touched.is_none() {
                let held = |k: egui::Key| f32::from(u8::from(ui.input(|i| i.key_down(k))));
                let keyed = [held(egui::Key::ArrowRight) - held(egui::Key::ArrowLeft), held(egui::Key::ArrowUp) - held(egui::Key::ArrowDown)];
                let length = keyed[0].hypot(keyed[1]);
                if length > 0.0 {
                    value = [keyed[0] / length, keyed[1] / length];
                }
            }
            bayleaf_engine::script::ScreenControl { value, pressed: touched.is_some() || value != [0.0, 0.0] }
        }
        _ => {
            let keyed = focused && ui.input(|i| i.key_down(egui::Key::Space) || i.key_down(egui::Key::Enter));
            bayleaf_engine::script::ScreenControl { value: [0.0, 0.0], pressed: touched.is_some() || keyed }
        }
    }
}

/// An on-screen control's state now, kept for the session with the box it is drawn in.
fn keep_on_screen(
    ui: &egui::Ui,
    rect: egui::Rect,
    clip: egui::Rect,
    element: &bayleaf_interface::Element,
    response: Option<&egui::Response>,
    cache: &mut GameInterfaces,
) -> bayleaf_engine::script::ScreenControl {
    let state = on_screen_state(ui, rect, element, response, cache);
    if !element.name.is_empty() {
        cache.screen_next.insert(element.name.clone(), state);
        cache.screen_rects_next.push((element.name.clone(), clip));
    }
    state
}

/// A stick's knob, where it leans (y up).
fn draw_knob(painter: &egui::Painter, rect: egui::Rect, lean: [f32; 2], fill: egui::Color32, edge: egui::Color32) {
    let reach = rect.width().min(rect.height()) / 2.0;
    let knob = rect.center() + egui::vec2(lean[0], -lean[1]) * reach * 0.6;
    painter.circle(knob, reach * 0.4, fill, egui::Stroke::new(2.0, edge));
}

/// A pressable box's fill: darker while held down, lighter while hovered or focused.
fn box_fill(ui: &egui::Ui, fill: egui::Color32, pressable: Option<&egui::Response>) -> egui::Color32 {
    let Some(r) = pressable else { return fill };
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if r.is_pointer_button_down_on() {
        fill.gamma_multiply(0.75)
    } else if r.hovered() || r.has_focus() {
        lighter(fill, 24, 0)
    } else {
        fill
    }
}

/// A colour lighter by `by` in each part, and more opaque by `opaque`.
fn lighter(color: egui::Color32, by: u8, opaque: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        color.r().saturating_add(by),
        color.g().saturating_add(by),
        color.b().saturating_add(by),
        color.a().saturating_add(opaque),
    )
}

/// The part `share` (0 to 1) of a bar `rect` that is filled, from its left, or from its right for
/// a language read from right to left.
fn filled(rect: egui::Rect, share: f32, right_to_left: bool) -> egui::Rect {
    let width = rect.width() * share;
    if right_to_left {
        egui::Rect::from_min_max(egui::pos2(rect.right() - width, rect.top()), rect.max)
    } else {
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + width, rect.bottom()))
    }
}

/// The value a slider's pointer or arrow keys give it, when it changes: along it from its start
/// (its right for a language read from right to left).
fn slider_value(ui: &egui::Ui, r: &egui::Response, rect: egui::Rect, element: &bayleaf_interface::Element, right_to_left: bool) -> Option<f64> {
    let range = (element.max - element.min).max(f64::EPSILON);
    let mut value = None;
    if (r.dragged() || r.clicked())
        && let Some(pointer) = r.interact_pointer_pos()
    {
        let from_start = if right_to_left { rect.right() - pointer.x } else { pointer.x - rect.left() };
        let share = (from_start / rect.width().max(1.0)).clamp(0.0, 1.0);
        value = Some(element.min + range * f64::from(share));
    }
    if r.has_focus() {
        // The arrow keys move the slider, not the focus: toward its end, more.
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let step = range / 20.0;
        let (more, less) = if right_to_left { (egui::Key::ArrowLeft, egui::Key::ArrowRight) } else { (egui::Key::ArrowRight, egui::Key::ArrowLeft) };
        if ui.input(|i| i.key_pressed(more)) {
            value = Some((element.value + step).min(element.max));
        }
        if ui.input(|i| i.key_pressed(less)) {
            value = Some((element.value - step).max(element.min));
        }
    }
    value.filter(|v| (v - element.value).abs() > f64::EPSILON)
}

/// Draws one element.
fn draw(ui: &mut egui::Ui, drawing: &Drawing<'_>, index: usize, item: &Placed<'_>, cache: &mut GameInterfaces, inputs: &mut Vec<(StableId, String, Input)>) {
    let Drawing { painter, area, object, base, interactive, language, right_to_left } = *drawing;
    let style = &item.style;
    let element = item.element;
    let pad_press = cache.pad_pressed() & PAD_SOUTH != 0;
    let pressed = |r: &egui::Response| r.clicked() || (pad_press && r.has_focus());
    let rect = to_screen(item.rect, area);
    let clip = to_screen(item.clip, area).intersect(area);
    if clip.width() <= 0.0 || clip.height() <= 0.0 {
        return;
    }
    let painter = painter.with_clip_rect(clip);
    let fade = |c: Color| color32(c, style.opacity);
    let id = ui.scope_id().with(("game interface", object, index));
    let label = element_label(element);
    // Any element with On Click answers the pointer and the keyboard, as a button does.
    let clickable = interactive && !element.on_click.is_empty() && element.kind != Kind::TextField;
    let control = clickable || (interactive && element.kind.is_control() && element.kind != Kind::TextField);
    let response = if control {
        let sense = if matches!(element.kind, Kind::Slider | Kind::Stick) { egui::Sense::click_and_drag() } else { egui::Sense::click() };
        Some(ui.interact(clip, id, sense))
    } else if matches!(element.kind, Kind::Text | Kind::Image | Kind::Progress) || (element.kind.is_control() && element.kind != Kind::TextField) {
        // Read by screen readers even when it does not answer the pointer.
        Some(ui.interact(clip, id, egui::Sense::hover()))
    } else {
        None
    };

    // An on-screen control's state, kept for the Input Map's `screen:` bindings.
    let held = (control && element.kind.is_on_screen()).then(|| keep_on_screen(ui, rect, clip, element, response.as_ref(), cache));
    // The box: its fill, lighter while hovered and darker while held, and its border.
    let held_fill = if held.is_some_and(|h| h.pressed) { lighter(fade(style.background), 40, 60) } else { fade(style.background) };
    let fill = box_fill(ui, held_fill, response.as_ref().filter(|_| control && (element.kind == Kind::Button || clickable)));
    painter.rect_filled(rect, style.radius, fill);
    if style.border_width > 0.0 {
        painter.rect_stroke(rect, style.radius, egui::Stroke::new(style.border_width, fade(style.border_color)), egui::StrokeKind::Inside);
    }
    let inset = style.border_width;
    let inner = egui::Rect::from_min_max(
        rect.min + egui::vec2(style.padding[3] + inset, style.padding[0] + inset),
        rect.max - egui::vec2(style.padding[1] + inset, style.padding[2] + inset),
    );
    let font = egui::FontId::new(style.font_size, cache.fonts.family(ui.ctx(), base, style, language));
    let text_at = |galley: &egui::Galley, within: egui::Rect, centred: bool| {
        let x = match (style.text_align, right_to_left) {
            (TextAlign::Start, false) | (TextAlign::End, true) => within.left(),
            (TextAlign::Center, _) => within.center().x - galley.size().x / 2.0,
            (TextAlign::End, false) | (TextAlign::Start, true) => within.right() - galley.size().x,
        };
        let y = if centred { within.center().y - galley.size().y / 2.0 } else { within.top() };
        egui::pos2(x, y)
    };
    let range = (element.max - element.min).max(f64::EPSILON);
    match element.kind {
        Kind::Text | Kind::Button => {
            // A little room over the measured width, so rounding never wraps a line that fits.
            let galley = painter.layout(element.text.clone(), font, fade(style.color), inner.width().max(1.0) + 1.0);
            let at = text_at(&galley, inner, element.kind == Kind::Button);
            painter.galley(at, galley, fade(style.color));
            if let Some(r) = response.as_ref().filter(|_| control)
                && pressed(r)
            {
                inputs.push((object, element.name.clone(), Input::Pressed));
            }
        }
        Kind::Toggle => {
            let side = inner.height().min(style.font_size * 1.25);
            // The box at the start of the line, its words after it.
            let left = if right_to_left { inner.right() - side } else { inner.left() };
            let mark = egui::Rect::from_min_size(egui::pos2(left, inner.center().y - side / 2.0), egui::vec2(side, side));
            let on = element.value != 0.0;
            if on {
                painter.rect_filled(mark, 4.0, fade(style.accent));
                // A tick, so the state does not rest on colour alone.
                let tick = [
                    mark.left_center() + egui::vec2(side * 0.22, 0.0),
                    mark.center_bottom() + egui::vec2(-side * 0.08, -side * 0.25),
                    mark.right_top() + egui::vec2(-side * 0.2, side * 0.25),
                ];
                painter.line(tick.to_vec(), egui::Stroke::new(2.0, egui::Color32::WHITE));
            } else {
                painter.rect_stroke(mark, 4.0, egui::Stroke::new(2.0, fade(style.color)), egui::StrokeKind::Inside);
            }
            let text = if right_to_left {
                egui::Rect::from_min_max(inner.min, egui::pos2(mark.left() - style.gap, inner.bottom()))
            } else {
                egui::Rect::from_min_max(egui::pos2(mark.right() + style.gap, inner.top()), inner.max)
            };
            let galley = painter.layout(element.text.clone(), font, fade(style.color), text.width().max(1.0) + 1.0);
            painter.galley(text_at(&galley, text, true), galley, fade(style.color));
            if let Some(r) = response.as_ref().filter(|_| control)
                && pressed(r)
            {
                inputs.push((object, element.name.clone(), Input::Changed(if on { 0.0 } else { 1.0 })));
            }
        }
        Kind::Slider => {
            let share = ((element.value - element.min) / range).clamp(0.0, 1.0) as f32;
            let fill_rect = filled(rect, share, right_to_left);
            painter.rect_filled(fill_rect, style.radius, fade(style.accent));
            let knob = egui::pos2(if right_to_left { fill_rect.left() } else { fill_rect.right() }, rect.center().y);
            painter.circle(knob, rect.height() * 0.5, egui::Color32::WHITE, egui::Stroke::new(1.0, fade(style.accent)));
            if let Some(r) = response.as_ref().filter(|_| control)
                && let Some(value) = slider_value(ui, r, rect, element, right_to_left)
            {
                inputs.push((object, element.name.clone(), Input::Changed(value)));
            }
        }
        Kind::Progress => {
            let share = element.value.clamp(0.0, 1.0) as f32;
            painter.rect_filled(filled(rect, share, right_to_left), style.radius, fade(style.accent));
        }
        Kind::Image if element.shows_picture() => {
            cache.names_picture = true;
            let size = cache.picture_sizes.get(&*bayleaf_core::files::stand_in(&base.join(&element.image))).and_then(|(_, size)| *size);
            match (cache.pictures.get(&picture_key(&element.image)), size) {
                (Some(id), Some([w, h])) => draw_texture(&painter, (*id, egui::vec2(w as f32, h as f32)), inner, style, right_to_left && style.mirror_in_rtl),
                // Not drawn here: its stand-in, black.
                _ => {
                    painter.rect_filled(inner, 0.0, color32(Color([0, 0, 0, 255]), style.opacity));
                }
            }
        }
        Kind::Image => {
            if let Some((_, Some(texture))) = cache.images.get(&*bayleaf_core::files::stand_in(&base.join(&element.image))) {
                draw_image(&painter, texture, inner, style, right_to_left && style.mirror_in_rtl);
            }
        }
        Kind::TextField => {
            if interactive {
                let key = (object, element.name.clone());
                let text = cache.typing.entry(key).or_insert_with(|| element.text.clone());
                // Its id is the element's, so the focus scripts move reaches it.
                let edit =
                    egui::TextEdit::singleline(text).id(id).frame(egui::Frame::NONE).font(font).text_color(fade(style.color)).desired_width(inner.width());
                let typed = ui.put(inner, edit);
                ui.ctx().accesskit_node_builder(typed.id, |node| node.set_label(label.clone()));
                if typed.changed() {
                    inputs.push((object, element.name.clone(), Input::Typed(text.clone())));
                }
                if typed.has_focus() {
                    painter.rect_stroke(rect.expand(2.0), style.radius, egui::Stroke::new(2.0, fade(style.accent)), egui::StrokeKind::Outside);
                }
            } else {
                let galley = painter.layout_no_wrap(element.text.clone(), font, fade(style.color));
                painter.galley(text_at(&galley, inner, true), galley, fade(style.color));
            }
        }
        Kind::Stick => draw_knob(&painter, rect, held.map_or([0.0, 0.0], |h| h.value), fade(style.accent), fade(style.border_color)),
        Kind::ScreenButton => {
            let galley = painter.layout(element.text.clone(), font, fade(style.color), inner.width().max(1.0) + 1.0);
            let at = text_at(&galley, inner, true);
            painter.galley(at, galley, fade(style.color));
        }
        Kind::Panel | Kind::Row | Kind::Column | Kind::List | Kind::Part => {}
    }

    // A click on an element with On Click: `pressed:<name>` for one with a name (a button already
    // sent it, a toggle sent its change), then its own message.
    if let Some(r) = response.as_ref().filter(|_| clickable)
        && pressed(r)
    {
        if !element.name.is_empty() && !matches!(element.kind, Kind::Button | Kind::Toggle) {
            inputs.push((object, element.name.clone(), Input::Pressed));
        }
        inputs.push((object, element.name.clone(), Input::Clicked(element.on_click.clone())));
    }
    let Some(response) = response else { return };
    if control && response.has_focus() {
        painter.rect_stroke(rect.expand(2.0), style.radius, egui::Stroke::new(2.0, fade(style.accent)), egui::StrokeKind::Outside);
    }
    response.widget_info(|| widget_info(element, &label, control, clickable, held));
}

/// What an element reads as in the accessibility tree: its text, else its name, else (an
/// on-screen control) what it is.
fn element_label(element: &bayleaf_interface::Element) -> String {
    match (element.text.is_empty(), element.name.is_empty(), element.kind) {
        (false, _, _) => element.text.clone(),
        (true, false, _) => element.name.clone(),
        (true, true, Kind::Stick) => crate::i18n::tl("Virtual Stick").to_owned(),
        (true, true, Kind::ScreenButton) => crate::i18n::tl("On-Screen Button").to_owned(),
        (true, true, _) => String::new(),
    }
}

/// An element's role, name and state for assistive technology; `enabled` while it answers the
/// player, `held` an on-screen control's state.
fn widget_info(
    element: &bayleaf_interface::Element,
    label: &str,
    enabled: bool,
    clickable: bool,
    held: Option<bayleaf_engine::script::ScreenControl>,
) -> egui::WidgetInfo {
    match element.kind {
        Kind::Button => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
        // A clickable panel, image or text reads as the button it acts as.
        _ if clickable && !matches!(element.kind, Kind::Toggle | Kind::Slider) => egui::WidgetInfo::labeled(egui::Role::Button, true, label),
        Kind::Toggle => egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, element.value != 0.0, label),
        Kind::Slider => egui::WidgetInfo::slider(enabled, element.value, label),
        Kind::Progress => egui::WidgetInfo::slider(false, element.value, label),
        Kind::Image => egui::WidgetInfo::labeled(egui::Role::Image, true, label),
        // A stick tells how far it leans each way.
        Kind::Stick => {
            let lean = held.map_or([0.0, 0.0], |h| h.value);
            let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, enabled, label);
            info.current_text_value = Some(crate::i18n::tf("{x} across, {y} up", &[("x", &format!("{:.2}", lean[0])), ("y", &format!("{:.2}", lean[1]))]));
            info
        }
        // An on-screen button tells whether it is held.
        Kind::ScreenButton => egui::WidgetInfo::selected(egui::Role::Button, enabled, held.is_some_and(|h| h.pressed), label),
        _ => egui::WidgetInfo::labeled(egui::Role::Label, true, label),
    }
}

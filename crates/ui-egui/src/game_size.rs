//! Game view sizes: the game's screen at a chosen aspect ratio or resolution, so interfaces and
//! cameras can be checked as a player at that size sees them. Free fills the view, as before. An
//! aspect ratio takes the largest box of that shape the view holds; a resolution draws the game at
//! exactly that many pixels and shows it scaled to fit (or at a chosen scale, never larger than
//! fits), with bars around it. Interfaces lay out at the game's size, a point a pixel as
//! `scene.render` draws them, then shrink or grow with the picture; the pointer and fingers reach
//! the game through the same scaling.
//!
//! The chosen size, the scale and the person's own sizes are kept with the editor's layout (as the
//! Frame Readout and the view palette are), not in the project: they are how this person looks at
//! the game, whatever project is open.

use serde::{Deserialize, Serialize};

use crate::i18n::{tf, tl};
use crate::theme;

/// The largest side of a size of one's own, in pixels (as `scene.render` writes to a file).
pub(crate) const MAX_SIDE: u32 = 8192;
/// The most sizes of one's own kept.
const MAX_OWN: usize = 32;
/// How long a change of size is said, in seconds.
const SAID_FOR: f64 = 3.0;

/// The game's screen in the Game view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Size {
    /// The whole view.
    #[default]
    Free,
    /// The largest box of this shape the view holds.
    Aspect { width: u32, height: u32 },
    /// This many pixels, scaled to show.
    Pixels { width: u32, height: u32 },
}

impl Size {
    /// The same size with sides the editor can draw: at least 1, at most [`MAX_SIDE`].
    fn sane(self) -> Self {
        let side = |v: u32| v.clamp(1, MAX_SIDE);
        match self {
            Size::Free => Size::Free,
            Size::Aspect { width, height } => Size::Aspect { width: side(width), height: side(height) },
            Size::Pixels { width, height } => Size::Pixels { width: side(width), height: side(height) },
        }
    }

    /// Its numbers as people write them: `16:9`, `1920 × 1080`.
    fn numbers(self) -> String {
        match self {
            Size::Free => tl("Free").to_owned(),
            Size::Aspect { width, height } => format!("{width}:{height}"),
            Size::Pixels { width, height } => format!("{width} × {height}"),
        }
    }
}

/// How large a resolution shows: as large as fits, or this many screen pixels per hundred of the
/// game's (never larger than fits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Scale {
    #[default]
    Fit,
    Percent(u32),
}

impl Scale {
    const CHOICES: [Scale; 5] = [Scale::Fit, Scale::Percent(200), Scale::Percent(100), Scale::Percent(50), Scale::Percent(25)];

    fn label(self) -> String {
        match self {
            Scale::Fit => tl("Fit").to_owned(),
            Scale::Percent(p) => format!("{p}%"),
        }
    }
}

/// A size of one's own: a name and the size.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OwnSize {
    pub name: String,
    pub size: Size,
}

/// What the layout keeps of the Game view's sizes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Remembered {
    pub size: Size,
    pub scale: Scale,
    pub own: Vec<OwnSize>,
}

/// The sizes offered, with a name or none.
const ASPECTS: [(&str, u32, u32); 7] = [("", 16, 9), ("", 16, 10), ("", 4, 3), ("", 3, 2), ("", 21, 9), ("Square", 1, 1), ("Upright", 9, 16)];
const RESOLUTIONS: [(&str, u32, u32); 11] = [
    ("", 1280, 720),
    ("", 1366, 768),
    ("", 1920, 1080),
    ("", 2560, 1440),
    ("", 3840, 2160),
    ("Handheld", 1280, 800),
    ("", 800, 600),
    ("Phone, upright", 390, 844),
    ("Phone, lying", 844, 390),
    ("Tablet, upright", 820, 1180),
    ("Tablet, lying", 1180, 820),
];

/// A size's label in the menu: its name and numbers.
fn named(name: &str, size: Size) -> String {
    if name.is_empty() { size.numbers() } else { tf("{name} ({size})", &[("name", tl(name)), ("size", &size.numbers())]) }
}

/// Every size the menu offers, with its label: Free, the aspect ratios and the resolutions.
pub(crate) fn offered() -> Vec<(String, Size)> {
    std::iter::once((tl("Free").to_owned(), Size::Free))
        .chain(ASPECTS.iter().map(|&(name, width, height)| (named(name, Size::Aspect { width, height }), Size::Aspect { width, height })))
        .chain(RESOLUTIONS.iter().map(|&(name, width, height)| (named(name, Size::Pixels { width, height }), Size::Pixels { width, height })))
        .collect()
}

/// Where the game's picture goes in the Game view and how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    /// The room the view has, on whole screen pixels; the picture is centred in it.
    pub room: egui::Rect,
    /// The picture's box, on whole screen pixels.
    pub rect: egui::Rect,
    /// The game's size in pixels: what it draws, cameras shape their view by and scripts see.
    pub pixels: (u32, u32),
    /// Screen pixels per game pixel.
    pub zoom: f32,
    /// Points of the view per interface point: interfaces lay out at the game's size and shrink or
    /// grow by this. 1 when the game is as large as its box.
    pub interface_scale: f32,
}

/// Places the game's picture in the room that starts at `start` and is `room` points large, with
/// `ppp` screen pixels per point. It starts on a whole screen pixel and covers whole pixels, so a
/// picture as large as it shows is one to one: between pixels (as at 150% scaling) every edge of
/// the game would blur.
pub(crate) fn place(start: egui::Pos2, room: egui::Vec2, ppp: f32, size: Size, scale: Scale) -> Placement {
    let ppp = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    let min = egui::pos2((start.x * ppp).ceil() / ppp, (start.y * ppp).ceil() / ppp);
    let room = (room - (min - start)).max(egui::vec2(16.0, 16.0));
    let room_px = egui::vec2((room.x * ppp).floor().max(1.0), (room.y * ppp).floor().max(1.0));
    let (shown, pixels, zoom) = match size.sane() {
        Size::Free => (room_px, (room_px.x as u32, room_px.y as u32), 1.0),
        Size::Aspect { width, height } => {
            let ratio = width as f32 / height as f32;
            let w = room_px.x.min(room_px.y * ratio).floor().max(1.0);
            let h = (w / ratio).round().clamp(1.0, room_px.y);
            (egui::vec2(w, h), (w as u32, h as u32), 1.0)
        }
        Size::Pixels { width, height } => {
            let game = egui::vec2(width as f32, height as f32);
            let fit = (room_px.x / game.x).min(room_px.y / game.y);
            let zoom = match scale {
                Scale::Fit => fit,
                Scale::Percent(p) => (p as f32 / 100.0).min(fit),
            };
            let shown = egui::vec2((game.x * zoom).round().clamp(1.0, room_px.x), (game.y * zoom).round().clamp(1.0, room_px.y));
            (shown, (width, height), zoom)
        }
    };
    let offset = ((room_px - shown) / 2.0).floor();
    let rect = egui::Rect::from_min_size(min + offset / ppp, shown / ppp);
    let interface_scale = match size {
        Size::Pixels { .. } => rect.width() / pixels.0 as f32,
        _ => 1.0,
    };
    Placement { room: egui::Rect::from_min_size(min, room_px / ppp), rect, pixels, zoom, interface_scale }
}

/// The Game view's sizes: the chosen one and the scale, the person's own, and the size being added.
pub(crate) struct Sizes {
    pub kept: Remembered,
    /// The size being added in the menu: its name, whether it is a resolution, and its sides.
    adding: (String, bool, u32, u32),
    /// What was said last about a change, and when.
    said: Option<(String, f64)>,
}

impl Default for Sizes {
    fn default() -> Self {
        Self { kept: Remembered::default(), adding: (String::new(), true, 1920, 1080), said: None }
    }
}

impl Sizes {
    pub fn size(&self) -> Size {
        self.kept.size
    }

    pub fn scale(&self) -> Scale {
        self.kept.scale
    }

    /// Takes back what the layout kept, leaving out what this editor cannot draw.
    pub fn restore(&mut self, kept: Remembered) {
        let mut kept = kept;
        kept.size = kept.size.sane();
        kept.own.retain(|own| own.size != Size::Free);
        kept.own.truncate(MAX_OWN);
        for own in &mut kept.own {
            own.size = own.size.sane();
        }
        self.kept = kept;
    }

    /// The chosen size's label: its name where the menu has one.
    fn label(&self) -> String {
        let size = self.kept.size;
        if let Some(own) = self.kept.own.iter().find(|own| own.size == size) {
            return named(&own.name, size);
        }
        offered().into_iter().find(|(_, s)| *s == size).map_or_else(|| size.numbers(), |(label, _)| label)
    }

    fn choose(&mut self, ui: &egui::Ui, size: Size) {
        self.kept.size = size.sane();
        self.say(ui, tf("Game size: {size}", &[("size", &self.label())]));
    }

    fn say(&mut self, ui: &egui::Ui, text: String) {
        self.said = Some((text, ui.input(|i| i.time)));
    }

    /// Adds the size being added, unless it is there already, and chooses it.
    fn add(&mut self, ui: &egui::Ui) {
        let (name, pixels, width, height) = self.adding.clone();
        let (width, height) = (width.clamp(1, MAX_SIDE), height.clamp(1, MAX_SIDE));
        let size = if pixels { Size::Pixels { width, height } } else { Size::Aspect { width, height } };
        let name = name.trim().to_owned();
        if !self.kept.own.iter().any(|own| own.size == size && own.name == name) {
            if self.kept.own.len() >= MAX_OWN {
                self.say(ui, tf("At most {count} sizes of your own are kept", &[("count", &MAX_OWN.to_string())]));
                return;
            }
            self.kept.own.push(OwnSize { name, size });
        }
        self.adding.0.clear();
        self.choose(ui, size);
    }
}

/// The toolbar's size and scale menus and the readout of the game's size. `last` is where the
/// picture went the last time the view was drawn.
pub(crate) fn toolbar(ui: &mut egui::Ui, sizes: &mut Sizes, last: Option<&Placement>) {
    let mut chosen = None;
    let mut remove = None;
    let mut add = false;
    let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let menu =
        egui::containers::menu::MenuButton::from_button(egui::Button::new(tf("Size: {size}", &[("size", &sizes.label())]))).config(config).ui(ui, |ui| {
            let t = theme::tokens(ui);
            // The sizes scroll in a short window; adding one stays in view below them.
            let most = ui.ctx().content_rect().height() * 0.5;
            egui::ScrollArea::vertical().max_height(most).show(ui, |ui| {
                let current = sizes.kept.size;
                let mut item = |ui: &mut egui::Ui, label: String, size: Size| {
                    if ui.selectable_label(current == size, label).clicked() {
                        chosen = Some(size);
                        ui.close();
                    }
                };
                let offered = offered();
                let mut offered = offered.into_iter();
                if let Some((label, size)) = offered.next() {
                    item(ui, label, size);
                }
                ui.separator();
                ui.label(egui::RichText::new(tl("Aspect ratios")).color(t.text_muted));
                for (label, size) in offered.by_ref().take(ASPECTS.len()) {
                    item(ui, label, size);
                }
                ui.separator();
                ui.label(egui::RichText::new(tl("Resolutions")).color(t.text_muted));
                for (label, size) in offered {
                    item(ui, label, size);
                }
                if !sizes.kept.own.is_empty() {
                    ui.separator();
                    ui.label(egui::RichText::new(tl("Your sizes")).color(t.text_muted));
                    for (index, own) in sizes.kept.own.iter().enumerate() {
                        let label = named(&own.name, own.size);
                        ui.horizontal(|ui| {
                            if ui.selectable_label(current == own.size, &label).clicked() {
                                chosen = Some(own.size);
                                ui.close();
                            }
                            let gone = ui.small_button(tl("Remove")).on_hover_text(tf("Remove {size} from your sizes", &[("size", &label)]));
                            let name = tf("Remove {size}", &[("size", &label)]);
                            ui.ctx().accesskit_node_builder(gone.id, |node| node.set_label(name));
                            if gone.clicked() {
                                remove = Some(index);
                            }
                        });
                    }
                }
            });
            ui.separator();
            ui.label(egui::RichText::new(tl("Add a size")).color(t.text_muted));
            let (name, pixels, width, height) = &mut sizes.adding;
            ui.horizontal(|ui| {
                let label = ui.label(tl("Name"));
                ui.add(egui::TextEdit::singleline(name).hint_text(tl("Optional")).desired_width(140.0)).labelled_by(label.id);
            });
            ui.horizontal(|ui| {
                ui.radio_value(pixels, true, tl("Resolution"));
                ui.radio_value(pixels, false, tl("Aspect ratio"));
            });
            ui.horizontal(|ui| {
                let label = ui.label(tl("Width"));
                ui.add(crate::number::whole(width, |d| d.range(1..=MAX_SIDE))).labelled_by(label.id);
                let label = ui.label(tl("Height"));
                ui.add(crate::number::whole(height, |d| d.range(1..=MAX_SIDE))).labelled_by(label.id);
            });
            add = ui.button(tl("Add Size")).on_hover_text(tl("Keep this size in the menu and show the game at it")).clicked();
            if add {
                ui.close();
            }
        });
    menu.0.on_hover_text(tl("The game's screen: the whole view, an aspect ratio or a resolution"));
    if let Some(size) = chosen {
        sizes.choose(ui, size);
    }
    if let Some(index) = remove.filter(|i| *i < sizes.kept.own.len()) {
        let gone = sizes.kept.own.remove(index);
        sizes.say(ui, tf("Removed {size}", &[("size", &named(&gone.name, gone.size))]));
    }
    if add {
        sizes.add(ui);
    }
    // A resolution shows as large as fits, or smaller.
    if matches!(sizes.kept.size, Size::Pixels { .. }) {
        let mut scale = None;
        let menu =
            egui::containers::menu::MenuButton::from_button(egui::Button::new(tf("Scale: {scale}", &[("scale", &sizes.kept.scale.label())]))).ui(ui, |ui| {
                for choice in Scale::CHOICES {
                    if ui.selectable_label(sizes.kept.scale == choice, choice.label()).clicked() {
                        scale = Some(choice);
                    }
                }
            });
        menu.0.on_hover_text(tl("How large the game shows: as large as fits, or a share of its pixels (never larger than fits)"));
        if let Some(scale) = scale {
            sizes.kept.scale = scale;
            sizes.say(ui, tf("Scale: {scale}", &[("scale", &scale.label())]));
        }
    }
    if let Some(last) = last {
        let (width, height) = last.pixels;
        let text = if matches!(sizes.kept.size, Size::Pixels { .. }) {
            let percent = (last.zoom * 100.0).round().to_string();
            tf("{width} × {height} px at {percent}%", &[("width", &width.to_string()), ("height", &height.to_string()), ("percent", &percent)])
        } else {
            tf("{width} × {height} px", &[("width", &width.to_string()), ("height", &height.to_string())])
        };
        ui.label(egui::RichText::new(text).color(theme::tokens(ui).text_muted))
            .on_hover_text(tl("The game's size in pixels, and how large it shows: interfaces and cameras lay out at this size"));
    }
    // A change is said for a few seconds, and screen readers hear it.
    let now = ui.input(|i| i.time);
    sizes.said = sizes.said.take().filter(|(_, when)| now - when < SAID_FOR);
    if let Some((said, when)) = &sizes.said {
        let label = ui.add(egui::Label::new(egui::RichText::new(said.as_str()).weak()).truncate());
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_live(egui::accesskit::Live::Polite));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((SAID_FOR - (now - when)).max(0.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: egui::Pos2 = egui::pos2(10.3, 20.7);
    const ROOM: egui::Vec2 = egui::vec2(900.0, 500.0);

    #[test]
    fn every_size_lies_inside_the_room_and_keeps_its_shape() {
        for ppp in [1.0, 1.5, 2.0] {
            for (_, size) in offered() {
                for scale in Scale::CHOICES {
                    let p = place(START, ROOM, ppp, size, scale);
                    assert!(p.room.expand(1e-3).contains_rect(p.rect), "{size:?} at {ppp}: {p:?}");
                    let (w, h) = match size {
                        Size::Free => continue,
                        Size::Aspect { width, height } | Size::Pixels { width, height } => (width as f32, height as f32),
                    };
                    let shape = p.rect.width() / p.rect.height();
                    assert!((shape - w / h).abs() / (w / h) < 0.02, "{size:?} keeps its shape: {shape}");
                    // On whole screen pixels, so the picture does not blur.
                    let px = p.rect.min * ppp;
                    assert!((px.x - px.x.round()).abs() < 1e-3 && (px.y - px.y.round()).abs() < 1e-3, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn a_resolution_draws_its_pixels_and_shrinks_its_interface_with_the_picture() {
        let big = Size::Pixels { width: 3840, height: 2160 };
        let p = place(START, ROOM, 1.0, big, Scale::Fit);
        assert_eq!(p.pixels, (3840, 2160), "drawn at the chosen size, not the view's");
        assert!(p.zoom < 1.0, "shown smaller than it is");
        assert!(p.interface_scale < 1.0, "its interface shrinks with it");
        // A scale larger than fits shows as large as fits.
        assert_eq!(place(START, ROOM, 1.0, big, Scale::Percent(100)).rect, p.rect);
        // A smaller scale shows smaller.
        let small = place(START, ROOM, 1.0, Size::Pixels { width: 390, height: 844 }, Scale::Percent(25));
        assert!(small.rect.height() < p.rect.height() && small.interface_scale < 0.5);
        // Free and aspect ratios lay interfaces out at the size they show.
        assert_eq!(place(START, ROOM, 1.5, Size::Free, Scale::Fit).interface_scale, 1.0);
        assert_eq!(place(START, ROOM, 1.5, Size::Aspect { width: 4, height: 3 }, Scale::Fit).interface_scale, 1.0);
    }

    #[test]
    fn kept_sizes_read_back_and_what_cannot_be_drawn_is_mended() {
        let kept = Remembered {
            size: Size::Pixels { width: 0, height: 99_999 },
            scale: Scale::Percent(50),
            own: vec![OwnSize { name: "Kiosk".to_owned(), size: Size::Pixels { width: 1080, height: 1920 } }],
        };
        let text = ron::to_string(&kept).unwrap();
        let mut sizes = Sizes::default();
        sizes.restore(ron::from_str(&text).unwrap());
        assert_eq!(sizes.kept.own, kept.own, "the person's own sizes come back");
        assert_eq!(sizes.kept.scale, kept.scale);
        let Size::Pixels { width, height } = sizes.size() else { panic!("still a resolution") };
        assert!(width >= 1 && height <= MAX_SIDE, "a size the editor cannot draw is brought within reach");
        let empty: Remembered = ron::from_str("()").unwrap();
        assert_eq!(empty, Remembered::default(), "a layout from before keeps Free");
    }
}

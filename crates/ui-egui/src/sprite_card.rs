//! The Sprite Animation card's own rows: which clip plays, and the clips themselves (their names,
//! rates, frames picked from the sheet's tiles, and the events their frames mark), with a moving
//! picture of the clip being edited.

use bayleaf_engine::scene::components::{FrameEvent, MAX_CLIP_FRAMES, MAX_FRAME_RATE, MAX_SPRITE_CLIPS, SpriteAnimation, SpriteClip};

use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};
use crate::tile_palette::Shown;

/// Side of a frame's picture in the strip, in points.
const FRAME_SIZE: f32 = 36.0;
/// Side of the clip's moving picture, in points.
const PREVIEW_SIZE: f32 = 96.0;

/// Where the card is: the clip and frame being edited, and the tile the palette chose.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClipEditing {
    pub clip: usize,
    pub frame: Option<usize>,
    pub tile: u32,
    /// What the card last did, read out by screen readers.
    pub said: String,
}

/// The card's rows for `animation`, whose sheet is `shown`. Returns the Sprite Animation as edited,
/// when it changed, and whether the edit ended (for one undo step a gesture).
pub(crate) fn clip_card(
    ui: &mut egui::Ui,
    animation: &SpriteAnimation,
    shown: Option<&Result<Shown, String>>,
    editing: &mut ClipEditing,
) -> (Option<SpriteAnimation>, bool) {
    let t = theme::tokens(ui);
    let mut edited = animation.clone();
    let (mut changed, mut ended) = (false, false);
    // A sheet made from frames names its clips; the animation plays them while it has none of its own.
    let sheet_clips: &[SpriteClip] = shown.and_then(|s| s.as_ref().ok()).map_or(&[], |s| s.set.clips.as_slice());
    let playable = animation.clips_with(sheet_clips);

    // Which clip plays on its own.
    crate::value_editor::row(ui, t, "Plays", |ui, label, width| {
        let first = tl("The first clip");
        let current = if edited.clip.is_empty() { first.to_owned() } else { edited.clip.clone() };
        craft_ui::ComboBox::from_id_salt("sprite animation plays")
            .width(width)
            .truncate()
            .selected_text(egui::RichText::new(current).color(t.text))
            .show_ui(ui, |ui| {
                if ui.selectable_label(edited.clip.is_empty(), first).clicked() && !edited.clip.is_empty() {
                    edited.clip.clear();
                    (changed, ended) = (true, true);
                }
                for clip in playable {
                    if ui.selectable_label(edited.clip == clip.name, &clip.name).clicked() && edited.clip != clip.name {
                        edited.clip = clip.name.clone();
                        (changed, ended) = (true, true);
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(tl("The clip the sprite plays when no animation states run"));
    });
    if animation.clips.is_empty() && !sheet_clips.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let names = sheet_clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
            ui.add(egui::Label::new(egui::RichText::new(tf("Plays the sheet's clips: {names}", &[("names", &names)])).color(t.text_muted)).wrap());
            if ui
                .button(tl("Edit Here"))
                .on_hover_text(tl("Copy the sheet's clips into this animation, to change them; they then stay as they are when the sheet is made again"))
                .clicked()
            {
                edited.clips = sheet_clips.to_vec();
                (changed, ended) = (true, true);
            }
        });
    }

    // The clip being edited.
    editing.clip = editing.clip.min(edited.clips.len().saturating_sub(1));
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(tl("Edit Clip"));
        let names: Vec<String> = edited.clips.iter().map(|c| c.name.clone()).collect();
        let shown_name = names.get(editing.clip).cloned().unwrap_or_else(|| tl("No clips").to_owned());
        craft_ui::ComboBox::from_id_salt("sprite animation editing")
            .width(140.0)
            .truncate()
            .selected_text(egui::RichText::new(shown_name).color(t.text))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(i == editing.clip, name).clicked() {
                        editing.clip = i;
                        editing.frame = None;
                    }
                }
            })
            .response
            .labelled_by(label.id);
        let room = edited.clips.len() < MAX_SPRITE_CLIPS;
        if ui.add_enabled(room, egui::Button::new(tl("Add Clip"))).on_hover_text(tl("A new clip showing the tile chosen below")).clicked() {
            let name = (1..).map(|n| format!("Clip {n}")).find(|n| !edited.clips.iter().any(|c| &c.name == n)).unwrap_or_default();
            edited.clips.push(SpriteClip { name: name.clone(), frames: vec![editing.tile], rate: 8.0, events: Vec::new() });
            editing.clip = edited.clips.len() - 1;
            editing.frame = Some(0);
            editing.said = tf("Added {clip}", &[("clip", &name)]);
            (changed, ended) = (true, true);
        }
        if ui.add_enabled(!edited.clips.is_empty(), egui::Button::new(tl("Remove Clip"))).clicked() && editing.clip < edited.clips.len() {
            let gone = edited.clips.remove(editing.clip);
            if edited.clip == gone.name {
                edited.clip.clear();
            }
            editing.clip = editing.clip.saturating_sub(1);
            editing.frame = None;
            editing.said = tf("Removed {clip}", &[("clip", &gone.name)]);
            (changed, ended) = (true, true);
        }
    });

    let sheet = shown.and_then(|s| s.as_ref().ok());
    if let Some(clip) = edited.clips.get_mut(editing.clip) {
        let before = clip.name.clone();
        crate::value_editor::row(ui, t, "Name", |ui, label, width| {
            let mut name = clip.name.clone();
            let response = ui.add_sized([width, ROW_HEIGHT], egui::TextEdit::singleline(&mut name)).labelled_by(label);
            ended |= response.lost_focus();
            // A name is kept only while it is one of its own; the field shows the last that was.
            if response.changed() && !name.is_empty() && name.len() <= 256 && !animation.clips.iter().any(|c| c.name == name) {
                clip.name = name;
                changed = true;
            }
        });
        if clip.name != before && edited.clip == before {
            edited.clip = clip.name.clone();
        }
        crate::value_editor::row(ui, t, "Rate", |ui, label, _| {
            let response =
                ui.add(egui::DragValue::new(&mut clip.rate).range(0.1..=MAX_FRAME_RATE).speed(0.1).suffix(tl(" frames a second"))).labelled_by(label);
            changed |= response.changed();
            ended |= response.drag_stopped() || response.lost_focus();
        });

        // The frames, each a picture of its tile; the chosen one is what Remove Frame takes out.
        ui.label(egui::RichText::new(tl("Frames")).small().color(t.text_muted));
        ui.horizontal_wrapped(|ui| {
            for (i, tile) in clip.frames.iter().enumerate() {
                let chosen = editing.frame == Some(i);
                let (rect, response) = ui.allocate_exact_size(egui::vec2(FRAME_SIZE, FRAME_SIZE), egui::Sense::click());
                paint_tile(ui, rect, sheet, *tile);
                let stroke = if chosen { egui::Stroke::new(3.0, t.accent) } else { egui::Stroke::new(1.0, t.guide) };
                ui.painter().rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
                if response.has_focus() {
                    ui.painter().rect_stroke(rect.expand(2.0), 2.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
                }
                let label = tf("Frame {frame}: tile {tile}", &[("frame", &(i + 1).to_string()), ("tile", &tile.to_string())]);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &label));
                if response.clicked() {
                    editing.frame = Some(i);
                }
            }
            if clip.frames.is_empty() {
                ui.weak(tl("No frames"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let room = clip.frames.len() < MAX_CLIP_FRAMES;
            let add = ui.add_enabled(room, egui::Button::new(tl("Add Frame"))).on_hover_text(tl("Add the tile chosen below after the chosen frame"));
            if add.clicked() {
                let at = editing.frame.map_or(clip.frames.len(), |f| (f + 1).min(clip.frames.len()));
                clip.frames.insert(at, editing.tile);
                editing.frame = Some(at);
                editing.said = tf("Frame {frame} shows tile {tile}", &[("frame", &(at + 1).to_string()), ("tile", &editing.tile.to_string())]);
                (changed, ended) = (true, true);
            }
            let can_remove = editing.frame.is_some_and(|f| f < clip.frames.len());
            if ui.add_enabled(can_remove, egui::Button::new(tl("Remove Frame"))).clicked()
                && let Some(f) = editing.frame
            {
                clip.frames.remove(f);
                // Events of later frames keep to theirs; one on the removed frame goes.
                clip.events.retain(|e| e.frame as usize != f);
                for event in &mut clip.events {
                    if event.frame as usize > f {
                        event.frame -= 1;
                    }
                }
                editing.frame = (!clip.frames.is_empty()).then(|| f.min(clip.frames.len() - 1));
                editing.said = tf("Removed frame {frame}", &[("frame", &(f + 1).to_string())]);
                (changed, ended) = (true, true);
            }
        });

        // The tiles new frames take.
        if let Some(sheet) = sheet {
            crate::tile_palette::palette(ui, sheet, &mut editing.tile, tl("Sheet tiles"));
        }

        // Events of frames.
        ui.label(egui::RichText::new(tl("Events")).small().color(t.text_muted));
        let last = clip.frames.len().saturating_sub(1) as u32;
        let mut remove = None;
        for (i, event) in clip.events.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let frame = ui.label(tl("Frame"));
                let mut shown_frame = event.frame + 1;
                let response = ui.add(crate::number::whole(&mut shown_frame, |d| d.range(1..=last + 1))).labelled_by(frame.id);
                if response.changed() {
                    event.frame = shown_frame.saturating_sub(1).min(last);
                    changed = true;
                }
                ended |= response.drag_stopped() || response.lost_focus();
                let name = ui.label(tl("Event"));
                let mut text = event.event.clone();
                let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(120.0)).labelled_by(name.id);
                if field.changed() && !text.is_empty() && text.len() <= 64 {
                    event.event = text;
                    changed = true;
                }
                ended |= field.lost_focus();
                let hint = tf("Remove event {number}", &[("number", &(i + 1).to_string())]);
                if ui.button(tl("Remove")).on_hover_text(hint).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            clip.events.remove(i);
            (changed, ended) = (true, true);
        }
        let can_add = !clip.frames.is_empty() && clip.events.len() < MAX_CLIP_FRAMES;
        if ui.add_enabled(can_add, egui::Button::new(tl("Add Event"))).on_hover_text(tl("Scripts get this event when the chosen frame shows")).clicked() {
            let frame = editing.frame.unwrap_or(0).min(last as usize) as u32;
            clip.events.push(FrameEvent { frame, event: "frame".to_owned() });
            (changed, ended) = (true, true);
        }

        // The clip moving, at its rate.
        if let Some(sheet) = sheet
            && !clip.frames.is_empty()
        {
            let time = ui.input(|i| i.time) as f32;
            let index = clip.frame_index(time.rem_euclid(clip.duration().max(1e-3)));
            let (rect, response) = ui.allocate_exact_size(egui::vec2(PREVIEW_SIZE, PREVIEW_SIZE), egui::Sense::hover());
            paint_tile(ui, rect, Some(sheet), clip.frames[index]);
            ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(1.0, t.guide), egui::StrokeKind::Inside);
            let label = tf(
                "Preview of {clip}: frame {frame} of {count}",
                &[("clip", &clip.name), ("frame", &(index + 1).to_string()), ("count", &clip.frames.len().to_string())],
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32((1.0 / clip.rate).clamp(0.01, 1.0)));
        }
    } else {
        ui.add(egui::Label::new(egui::RichText::new(tl("No clips yet. Choose a tile below and press Add Clip.")).small().color(t.text_muted)).wrap());
        if let Some(sheet) = sheet {
            crate::tile_palette::palette(ui, sheet, &mut editing.tile, tl("Sheet tiles"));
        }
    }
    let said = ui.add(egui::Label::new(egui::RichText::new(editing.said.clone()).small().color(t.text_muted)));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    (changed.then_some(edited), ended)
}

/// Tile `tile` of `sheet` in `rect`, or its number when the sheet or its image is missing.
fn paint_tile(ui: &egui::Ui, rect: egui::Rect, sheet: Option<&Shown>, tile: u32) {
    let t = theme::tokens(ui);
    ui.painter().rect_filled(rect, 2.0, t.field);
    match sheet.and_then(|s| Some((s.texture.as_ref()?, s.set.uv_rect(tile)?))) {
        Some((texture, [u, v, du, dv])) => {
            let uv = egui::Rect::from_min_max(egui::pos2(u, v), egui::pos2(u + du, v + dv));
            ui.painter().image(texture.id(), rect.shrink(2.0), uv, egui::Color32::WHITE);
        }
        None => {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, tile.to_string(), egui::FontId::proportional(11.0), t.text_muted);
        }
    }
}

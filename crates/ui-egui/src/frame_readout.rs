//! The Frame Readout: a small panel over a corner of the Game view's picture with the frame rate
//! and the frame's time over the last half second, the slowest frame beside them, and the rows
//! chosen in its menu. The engine gathers its numbers only while it shows (`profile.readout`); the
//! editor draws it over the picture, so it is never part of a rendered image. The player shows it
//! too, with every row, when started with `--frame-readout`.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Editor;
use crate::i18n::tl;
use crate::theme;

/// Seconds between refreshes of the numbers shown, so they can be read.
const REFRESH: f64 = 0.5;

/// The rows besides the frame rate and time, each switched on in the button's menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rows {
    pub draw_calls: bool,
    pub triangles: bool,
    pub gpu: bool,
    pub scripts: bool,
    pub physics: bool,
    pub sound: bool,
    pub memory: bool,
}

/// What the layout remembers of the Frame Readout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Remembered {
    pub shown: bool,
    pub rows: Rows,
}

/// The Game view's Frame Readout: its rows, and the numbers as last refreshed.
#[derive(Default)]
pub struct FrameReadout {
    pub rows: Rows,
    showing: Option<(f64, bayleaf_engine::profiler::Readout)>,
}

impl FrameReadout {
    /// A readout showing every row, as the player's `--frame-readout` shows it.
    pub fn every_row() -> Self {
        let rows = Rows { draw_calls: true, triangles: true, gpu: true, scripts: true, physics: true, sound: true, memory: true };
        FrameReadout { rows, showing: None }
    }
}

/// The toolbar's button that shows or hides the readout, and its menu of rows.
pub(crate) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor, readout: &mut FrameReadout) {
    let shown = editor.session.profiler().is_watching();
    let button =
        ui.add(egui::Button::selectable(shown, tl("Frame Readout"))).on_hover_text(tl("Show the frame rate and what a frame takes over the game's picture"));
    if button.clicked() {
        editor.dispatch("profile.readout", &json!({ "show": !shown }), None);
        readout.showing = None;
    }
    ui.menu_button(tl("Readout Rows"), |ui| {
        let rows = &mut readout.rows;
        for (on, label) in [
            (&mut rows.draw_calls, "Draw calls"),
            (&mut rows.triangles, "Triangles"),
            (&mut rows.gpu, "GPU time"),
            (&mut rows.scripts, "Scripts"),
            (&mut rows.physics, "Physics"),
            (&mut rows.sound, "Sound"),
            (&mut rows.memory, "Memory"),
        ] {
            ui.checkbox(on, tl(label));
        }
    })
    .response
    .on_hover_text(tl("Choose the Frame Readout's rows"));
}

/// Draws the readout over the top right corner of `picture` while `session`'s shows.
pub fn paint(ui: &mut egui::Ui, session: &bayleaf_engine::Session, readout: &mut FrameReadout, picture: egui::Rect) {
    let now = ui.input(|i| i.time);
    let Some(latest) = session.profiler().readout() else {
        readout.showing = None;
        return;
    };
    // The numbers change every half second, and the view draws at least that often to refresh them.
    if readout.showing.as_ref().is_none_or(|(when, _)| now - when >= REFRESH) {
        readout.showing = Some((now, latest));
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(REFRESH));
    let Some((_, numbers)) = &readout.showing else { return };
    let lines = lines(numbers, readout.rows);
    let t = theme::tokens(ui);
    // Painted over the picture, measured row by row: name on the left, value on the right.
    let small = egui::TextStyle::Small.resolve(ui.style());
    let mono = egui::FontId::monospace(small.size);
    let painter = ui.painter_at(picture);
    let laid: Vec<(std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>)> = lines
        .iter()
        .map(|(name, value)| (painter.layout_no_wrap(name.clone(), small.clone(), t.text), painter.layout_no_wrap(value.clone(), mono.clone(), t.text)))
        .collect();
    let (gap, margin, line_gap) = (10.0, 6.0, 2.0);
    let names = laid.iter().map(|(n, _)| n.size().x).fold(0.0, f32::max);
    let values = laid.iter().map(|(_, v)| v.size().x).fold(0.0, f32::max);
    let heights: Vec<f32> = laid.iter().map(|(n, v)| n.size().y.max(v.size().y)).collect();
    let size =
        egui::vec2(names + gap + values, heights.iter().sum::<f32>() + line_gap * (heights.len().saturating_sub(1)) as f32) + egui::vec2(margin, margin) * 2.0;
    let rect = egui::Rect::from_min_size(egui::pos2(picture.right() - 8.0 - size.x, picture.top() + 8.0), size);
    painter.rect(rect, theme::RADIUS, t.panel.gamma_multiply(0.92), egui::Stroke::new(1.0, t.divider), egui::StrokeKind::Inside);
    let mut y = rect.top() + margin;
    for ((name, value), height) in laid.into_iter().zip(heights) {
        painter.galley(egui::pos2(rect.left() + margin, y), name, t.text);
        painter.galley(egui::pos2(rect.right() - margin - value.size().x, y), value, t.text);
        y += height + line_gap;
    }
    // Read as one group with every value, when a screen reader reaches it (not every frame).
    let said = lines.iter().map(|(name, value)| format!("{name} {value}")).collect::<Vec<_>>().join(", ");
    let label = format!("{}: {said}", tl("Frame Readout"));
    let group = ui.interact(rect, ui.scope_id().with("frame readout"), egui::Sense::hover());
    group.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, &label));
}

/// The rows to show: name and value, in the editor's language.
fn lines(numbers: &bayleaf_engine::profiler::Readout, rows: Rows) -> Vec<(String, String)> {
    let ms = |v: f32| crate::i18n::tf("{ms} ms", &[("ms", &format!("{v:.1}"))]);
    let none = || "—".to_owned();
    let mut lines = vec![
        (tl("Frame rate").to_owned(), numbers.fps.map_or_else(none, |fps| crate::i18n::tf("{fps} per second", &[("fps", &format!("{fps:.0}"))]))),
        (
            tl("Frame time").to_owned(),
            match (numbers.frame_ms, numbers.slowest_ms) {
                (Some(frame), Some(slowest)) => crate::i18n::tf("{frame}, slowest {slowest}", &[("frame", &ms(frame)), ("slowest", &ms(slowest))]),
                _ => none(),
            },
        ),
    ];
    let megabytes = |bytes: u64| crate::i18n::tf("{mb} MB", &[("mb", &format!("{:.1}", bytes as f64 / 1_048_576.0))]);
    for (on, name, value) in [
        (rows.draw_calls, "Draw calls", numbers.draw_calls.to_string()),
        (rows.triangles, "Triangles", numbers.triangles.to_string()),
        (rows.gpu, "GPU time", numbers.gpu_ms.map_or_else(|| tl("not measured here").to_owned(), ms)),
        (rows.scripts, "Scripts", ms(numbers.scripts_ms)),
        (rows.physics, "Physics", ms(numbers.physics_ms)),
        (rows.sound, "Sound", ms(numbers.sound_ms)),
        (
            rows.memory,
            "Memory",
            crate::i18n::tf("meshes {meshes}, images {images}", &[("meshes", &megabytes(numbers.mesh_bytes)), ("images", &megabytes(numbers.image_bytes))]),
        ),
    ] {
        if on {
            lines.push((tl(name).to_owned(), value));
        }
    }
    lines
}

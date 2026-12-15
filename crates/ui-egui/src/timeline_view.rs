//! The Keyframes panel: the open keyframe animation's tracks under a time ruler.
//!
//! Each animated part of the prefab has a row, its tracks are grouped by component (each part and
//! group folds), and each track has a lane of keys; a key's shape says how it eases to the next (a
//! square steps, a diamond goes evenly, a circle goes smoothly, a triangle follows its own curve).
//! The ruler moves the playhead, which poses the prefab without play mode. The ruler and the track
//! names stay in place while the lanes scroll; Ctrl and the wheel zoom along time, Shift and the
//! wheel, a middle drag or the bar under the lanes scroll along it. A drag on the lanes draws a box
//! that selects keys; the selected keys move together, and the brackets on the ruler stretch them.
//! Dragged keys snap to frames, other keys and the playhead (Shift: freely). The selected key's
//! time, value and ease show beside the lanes in a wide panel and under Key in the toolbar in a
//! narrow one, and in place after a double-click or Enter. Curves shows the track in use as a
//! graph, with handles that shape a key's curve. Every edit goes through the `timeline.*`
//! commands, so it undoes as one step.
//!
//! Keyboard: Tab reaches the ruler, the track rows, the keys and the bar under the lanes. On the
//! ruler, Left and Right move the playhead (Shift: by a second, Ctrl: by a frame), Home and End to
//! the start and end, + and - zoom and 0 shows the whole length. On a track row, Up and Down go
//! between tracks, Right goes to its keys, Enter or K places a key at the playhead. On a key, Left
//! and Right go to the next keys, Alt+Left and Alt+Right move the selected keys in time
//! (Alt+Shift: finely), [ and ] squeeze and stretch them, Space adds or drops it from the
//! selection, E changes how it eases (step, linear, smooth), Enter edits it in place, Delete
//! deletes the selected keys and Escape goes back to its track row. On a curve's handle the arrows
//! move it. Ctrl+C and Ctrl+V copy and paste keys (at the playhead).
//!
//! A cutscene shows its scene tracks too (`cutscene`): camera cuts, sounds and events above the
//! parts, and each part's On/Off and clip tracks under its own.

use bayleaf_core::StableId;
use bayleaf_engine::scene::timeline::{CURVE_REACH, Ease, Key, SAME_TIME, Target, Timeline, Track};
use bayleaf_engine::timeline_cmds::{KeyRef, TimelineDoc};
use egui::{Rect, Sense, pos2, vec2};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT};

mod cutscene;

pub(crate) use cutscene::new_cutscene;

/// Widest the track names on the left get.
const NAMES: f32 = 200.0;
/// Narrowest they get.
const MIN_NAMES: f32 = 110.0;
/// Height of the time ruler.
const RULER: f32 = 24.0;
/// Size of a key's shape.
const KEY: f32 = 11.0;
/// Height of the bar under the lanes that scrolls along time.
const SCROLLBAR: f32 = 10.0;
/// Seconds an arrow nudges a key (Alt), and finely (Alt+Shift).
const NUDGE: f32 = 0.1;
const FINE: f32 = 0.01;
/// Seconds an arrow moves the playhead on the ruler (Shift: one second).
const STEP: f32 = 0.1;
/// Points within which a dragged key snaps to another key or the playhead.
const SNAP: f32 = 8.0;
/// From this width the key's settings sit beside the lanes; narrower, they open from the toolbar.
const WIDE: f32 = 620.0;
/// Most the lanes zoom in: the whole length this many times as wide.
const MAX_ZOOM: f32 = 500.0;
/// How much + and - on the ruler zoom.
const ZOOM_STEP: f32 = 1.5;
/// How much [ and ] squeeze and stretch the selected keys.
const STRETCH_STEP: f32 = 1.25;
/// Least height of the curve view.
const CURVE_HEIGHT: f32 = 160.0;
/// How far an arrow moves a curve's handle (Shift: finely).
const HANDLE_STEP: f32 = 0.05;
const HANDLE_FINE: f32 = 0.01;

/// What the keyboard works on next frame.
#[derive(Clone, Debug, PartialEq)]
enum Focus {
    Ruler,
    Track(StableId, Target),
    Key(StableId, Target, f32),
}

/// The selected keys being stretched by one end of the selection.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    /// The other end, which stays.
    pivot: f32,
    /// Where the dragged end was.
    edge: f32,
    /// Where it is now.
    to: f32,
}

impl Stretch {
    fn scale(self) -> f32 {
        let from = self.edge - self.pivot;
        if from.abs() <= SAME_TIME { 1.0 } else { ((self.to - self.pivot) / from).clamp(0.001, 1000.0) }
    }

    fn apply(self, time: f32) -> f32 {
        self.pivot + (time - self.pivot) * self.scale()
    }
}

/// The panel's own state.
#[derive(Default)]
pub(crate) struct KeyframesView {
    /// Selected keys.
    selected: Vec<KeyRef>,
    /// The track the keyboard, paste and the curve view work on.
    track: Option<(StableId, Target)>,
    /// A widget of the panel has the keyboard: plain keys belong to the panel.
    pub(crate) focused: bool,
    /// A key or a curve's handle has the keyboard.
    on_key: bool,
    /// Where the focus goes next frame.
    focus: Option<Focus>,
    /// The key the pointer drags (its moment) and the seconds it has dragged it by, before snapping.
    dragging: Option<(f32, f32)>,
    /// The selected keys being stretched.
    stretching: Option<Stretch>,
    /// Where a box drawn over the lanes to select keys started.
    boxing: Option<egui::Pos2>,
    /// The playhead runs with time, showing the animation as it plays.
    previewing: bool,
    /// The pose stays on show: it comes back after other edits put the values back.
    show_pose: bool,
    /// The lanes scroll to the playhead when it leaves them.
    follow: bool,
    /// How many times wider than the lanes the whole length is drawn (1 and less: all of it shows).
    zoom: f32,
    /// The moment at the lanes' left edge.
    start: f32,
    /// Parts, and parts' components, whose tracks are folded away.
    folded: Vec<(StableId, Option<String>)>,
    /// Keys move freely instead of snapping.
    free: bool,
    /// The curve view instead of the lanes.
    curves: bool,
    /// The selected key's settings show in place, here.
    editing: Option<egui::Pos2>,
    /// The last change, said to screen readers.
    announcement: String,
    /// The selected key of a cutscene's scene track: its track and moment.
    scene_key: Option<(bayleaf_engine::cutscene_cmds::TrackRef, f32)>,
    /// Where the keyboard goes next frame among the scene tracks.
    scene_focus: Option<cutscene::SceneFocus>,
    /// Seconds the selected scene key has been dragged by.
    scene_drag: Option<f32>,
}

/// One row of the panel.
enum Row {
    Part {
        id: StableId,
        name: String,
        folded: bool,
        times: Vec<f32>,
    },
    Group {
        part: StableId,
        group: String,
        label: String,
        folded: bool,
        times: Vec<f32>,
    },
    Track {
        part: StableId,
        target: Target,
        label: String,
    },
    /// A cutscene's scene track.
    Scene {
        track: bayleaf_engine::cutscene_cmds::TrackRef,
        label: String,
    },
}

/// Something the panel asks for, run once it is drawn.
enum Ask {
    Seek(f32),
    Run(&'static str, Value),
    /// A command whose runs share one undo step.
    Merged(&'static str, Value, String),
    Select(Vec<KeyRef>),
    Copy,
    TogglePreview,
}

fn same_key(a: &KeyRef, part: StableId, target: &Target, time: f32) -> bool {
    a.part == part && &a.track == target && (a.time - time).abs() <= SAME_TIME
}

/// A track's name: Position, Rotation and Scale for the transform, else the component and field.
fn track_label(editor: &Editor, target: &Target) -> String {
    match target {
        Target::Field { component, field } if component == "transform" => match field.as_str() {
            "position" => tl("Position").to_owned(),
            "rotation" => tl("Rotation").to_owned(),
            "scale" => tl("Scale").to_owned(),
            other => other.to_owned(),
        },
        Target::Field { component, field } => {
            let label = editor.session.scene().registry().find(component).map_or(component.as_str(), |k| k.label);
            tf("{component}: {field}", &[("component", tl(label)), ("field", field)])
        }
        Target::Property { script, property } => tf("{component}: {field}", &[("component", &script_name(script)), ("field", property)]),
    }
}

fn script_name(module: &str) -> String {
    bayleaf_engine::scene::components::ScriptRef { module: module.to_owned(), properties: Default::default() }.display_name()
}

/// The group a track folds with: its component, or its script; with the group's name.
fn group_of(editor: &Editor, target: &Target) -> (String, String) {
    match target {
        Target::Field { component, .. } => {
            let label = editor.session.scene().registry().find(component).map_or(component.as_str(), |k| k.label);
            (component.clone(), tl(label).to_owned())
        }
        Target::Property { script, .. } => (script.clone(), script_name(script)),
    }
}

/// The moments of the tracks' keys, each once.
fn key_times<'a>(tracks: impl Iterator<Item = &'a Track>) -> Vec<f32> {
    let mut times: Vec<f32> = tracks.flat_map(|t| t.keys.iter().map(|k| k.time)).collect();
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() <= SAME_TIME);
    times
}

fn rows(editor: &Editor, timeline: &Timeline) -> Vec<Row> {
    let names = editor.session.timeline_prefab_objects();
    let folded = &editor.keyframes_view.folded;
    let mut rows = cutscene::scene_rows(editor, timeline);
    for part in &timeline.parts {
        let name = names.iter().find(|(id, _, _)| *id == part.id).map_or_else(|| tl("Missing part").to_owned(), |(_, _, n)| n.clone());
        let part_folded = folded.contains(&(part.id, None));
        rows.push(Row::Part { id: part.id, name, folded: part_folded, times: key_times(part.tracks.iter()) });
        if part_folded {
            continue;
        }
        let mut groups: Vec<(String, String, Vec<&Track>)> = Vec::new();
        for track in &part.tracks {
            let (group, label) = group_of(editor, &track.target);
            match groups.iter_mut().find(|(g, _, _)| *g == group) {
                Some((_, _, tracks)) => tracks.push(track),
                None => groups.push((group, label, vec![track])),
            }
        }
        for (group, label, tracks) in groups {
            let group_folded = folded.contains(&(part.id, Some(group.clone())));
            rows.push(Row::Group { part: part.id, group, label, folded: group_folded, times: key_times(tracks.iter().copied()) });
            if !group_folded {
                rows.extend(tracks.into_iter().map(|track| Row::Track {
                    part: part.id,
                    target: track.target.clone(),
                    label: track_label(editor, &track.target),
                }));
            }
        }
        rows.extend(cutscene::part_rows(editor, timeline, part.id));
    }
    rows
}

/// The tracks a part could get: its transform, the number and true/false fields of its other
/// components, and its scripts' properties set on it.
fn track_choices(editor: &Editor, object: Option<StableId>) -> Vec<Target> {
    let mut out: Vec<Target> = ["position", "rotation", "scale"].into_iter().map(|f| Target::field("transform", f)).collect();
    let Some(object) = object else { return out };
    let scene = editor.session.scene();
    for (component, value) in scene.components(object).unwrap_or_default() {
        if matches!(component, "name" | "transform" | "prefab" | "scripts" | "tags") {
            continue;
        }
        let Some(fields) = value.as_object() else { continue };
        for (field, v) in fields {
            if keyable(v) {
                out.push(Target::field(component, field));
            }
        }
    }
    if let Some(scripts) = scene.get::<bayleaf_engine::scene::components::Scripts>(object) {
        for script in &scripts.0 {
            for name in script.properties.keys() {
                out.push(Target::property(&script.module, name));
            }
        }
    }
    out
}

/// Whether a field's value can be keyed: a number, true/false or a short list of numbers.
pub(crate) fn keyable(value: &Value) -> bool {
    value.is_number() || value.is_boolean() || value.as_array().is_some_and(|a| !a.is_empty() && a.len() <= 16 && a.iter().all(Value::is_number))
}

/// Makes a keyframe animation beside the prefab at `prefab` (a path in the project) and opens it.
pub(crate) fn new_for_prefab(editor: &mut Editor, prefab: &std::path::Path) {
    let folder = prefab.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let stem = prefab.file_stem().map_or_else(|| "Animation".to_owned(), |s| s.to_string_lossy().into_owned());
    let mut path = folder.join(format!("{stem}.{}", bayleaf_engine::scene::timeline::EXTENSION));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} {n}.{}", bayleaf_engine::scene::timeline::EXTENSION));
        n += 1;
    }
    if editor.dispatch("timeline.new", &json!({ "prefab": prefab, "path": path }), None).is_some() {
        editor.keyframes_view = KeyframesView { show_pose: true, ..KeyframesView::default() };
        editor.project.rescan_soon();
    }
}

/// Opens the keyframe animation at `path` in the panel.
pub(crate) fn open(editor: &mut Editor, path: &std::path::Path) {
    if editor.dispatch("timeline.open", &json!({ "path": path }), None).is_some() {
        editor.keyframes_view = KeyframesView { show_pose: true, ..KeyframesView::default() };
    }
}

/// Saves the open keyframe animation (Ctrl+S while the panel has the keyboard).
pub(crate) fn save(editor: &mut Editor) {
    if editor.session.timeline().is_some() {
        editor.dispatch("timeline.save", &json!({}), None);
    }
}

/// Ctrl+C and Ctrl+V while the panel has the keyboard.
pub(crate) fn clipboard_keys(editor: &mut Editor, copy: bool, paste: Option<String>) {
    if copy {
        copy_selected(editor);
    }
    if let Some(text) = paste {
        paste_text(editor, &text);
    }
}

fn copy_selected(editor: &mut Editor) {
    let keys = editor.keyframes_view.selected.clone();
    if keys.is_empty() {
        return;
    }
    if let Some(text) = editor.dispatch("timeline.key.copy", &json!({ "keys": keys }), None).and_then(|r| r["text"].as_str().map(str::to_owned)) {
        editor.copy_out = Some(text);
        editor.keyframes_view.announcement = tf("{count} copied", &[("count", &tn(keys.len() as u64, "1 key", "{n} keys"))]);
    }
}

fn paste_text(editor: &mut Editor, text: &str) {
    // Keys copied from one track go onto the track in use; from several, onto their own.
    let one_track = serde_json::from_str::<Value>(text).ok().and_then(|v| {
        let keys = v["keys"].as_array()?.clone();
        let first = keys.first()?.clone();
        keys.iter().all(|k| k["part"] == first["part"] && k["track"] == first["track"]).then_some(())
    });
    let mut params = json!({ "text": text });
    if let (Some(()), Some((part, target))) = (one_track, editor.keyframes_view.track.clone()) {
        params["part"] = json!(part);
        params["track"] = json!(target);
    }
    if let Some(result) = editor.dispatch("timeline.key.paste", &params, None) {
        let keys: Vec<KeyRef> = serde_json::from_value(result["keys"].clone()).unwrap_or_default();
        editor.keyframes_view.announcement = tf("{count} pasted", &[("count", &tn(keys.len() as u64, "1 key", "{n} keys"))]);
        editor.keyframes_view.selected = keys;
    }
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    editor.keyframes_view.focused = false;
    editor.keyframes_view.on_key = false;
    let Some(doc) = editor.session.timeline().cloned() else {
        empty(editor, ui);
        return;
    };
    let posable = editor.session.timeline_binding().is_some();
    // The pose comes back after another edit put the values back.
    if editor.keyframes_view.show_pose && posable && !doc.is_posed() && !editor.session.is_playing() {
        let _ = editor.registry.execute(&mut editor.session, "timeline.seek", &json!({ "time": doc.playhead }));
    }
    let mut asks: Vec<Ask> = Vec::new();
    let wide = ui.available_width() >= WIDE;
    toolbar(editor, ui, &doc, wide, &mut asks);
    if !posable {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tf(
                    "Open {prefab} (double-click it in the Project panel) or place a copy of it in the scene to see the pose and record keys.",
                    &[("prefab", &doc.timeline.prefab)],
                ))
                .color(t.warning),
            )
            .wrap(),
        );
    }
    ui.separator();
    let rows = rows(editor, &doc.timeline);
    let choices: Vec<(StableId, Option<StableId>, String)> = editor.session.timeline_prefab_objects();
    if rows.is_empty() {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tl("No parts yet: add one with Add Part, or turn on Record and move a part in the scene view.")).color(t.text_muted),
            )
            .wrap(),
        );
    }
    // In a wide panel the selected key's settings sit beside the lanes, always there so the
    // lanes keep their width.
    if wide && !rows.is_empty() {
        egui::Panel::right("keyframes key settings").resizable(true).default_size(240.0).min_size(180.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("keyframes key settings").auto_shrink([false, false]).show(ui, |ui| {
                key_settings(editor, ui, &doc, &mut asks);
            });
        });
    }
    egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
        timeline_area(editor, ui, &doc, &rows, &choices, &mut asks);
        let said = ui.add(egui::Label::new(egui::RichText::new(editor.keyframes_view.announcement.clone()).small().color(t.text_muted)));
        ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    });
    key_popup(editor, ui, &doc, &mut asks);
    preview(editor, ui, &doc, &mut asks);
    run(editor, asks);
}

/// No keyframe animation is open: say how to make one.
fn empty(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    ui.add(
        egui::Label::new(
            egui::RichText::new(tl("No keyframe animation is open. Right-click a prefab in the Project panel and choose New Keyframe Animation, or double-click a .btimeline file."))
                .color(t.text_muted),
        )
        .wrap(),
    );
    if let Some(prefab) = editor.session.open_prefabs().last().cloned()
        && ui.button(tf("New Keyframe Animation for {prefab}", &[("prefab", &prefab)])).clicked()
    {
        let path = editor.session.script_dir().join(&prefab);
        new_for_prefab(editor, &path);
    }
    let scene_saved = editor.session.scene_path().is_some() && editor.session.open_prefabs().is_empty();
    if ui
        .add_enabled(scene_saved, egui::Button::new(tl("New Cutscene")))
        .on_hover_text(tl("A cutscene for the open scene: camera cuts, objects' animations, sounds and events on tracks"))
        .on_disabled_hover_text(tl("Save the scene first: a cutscene is kept beside it"))
        .clicked()
    {
        new_cutscene(editor);
    }
}

fn toolbar(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, wide: bool, asks: &mut Vec<Ask>) {
    ui.horizontal_wrapped(|ui| {
        file_tools(editor, ui, doc, asks);
        ui.separator();
        timing_tools(editor, ui, doc, asks);
        ui.separator();
        view_tools(editor, ui);
        ui.separator();
        part_tools(editor, ui, doc, asks);
        if !wide && !doc.timeline.parts.is_empty() {
            ui.menu_button(tl("Key"), |ui| {
                ui.set_min_width(240.0);
                key_settings(editor, ui, doc, asks);
            })
            .response
            .on_hover_text(tl("The selected key's time, value and ease"));
        }
    });
}

/// The file's name, Save and Close.
fn file_tools(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let name = doc.path.as_deref().and_then(|p| p.file_name()).map_or_else(|| tl("Untitled").to_owned(), |n| n.to_string_lossy().into_owned());
    let shown = if doc.dirty { format!("{name} •") } else { name.clone() };
    let title = ui.label(egui::RichText::new(shown).strong());
    if doc.dirty {
        ui.ctx().accesskit_node_builder(title.id, |node| node.set_label(tf("{file}, not saved", &[("file", &name)])));
    }
    if ui.button(tl("Save")).on_hover_text(tl("Save the keyframe animation (Ctrl+S)")).clicked() {
        asks.push(Ask::Run("timeline.save", json!({})));
    }
    if doc.dirty {
        ui.menu_button(tl("Close"), |ui| {
            if ui.button(tl("Save and Close")).clicked() {
                asks.push(Ask::Run("timeline.save", json!({})));
                asks.push(Ask::Run("timeline.close", json!({})));
                ui.close();
            }
            if ui.button(tl("Discard Changes")).clicked() {
                asks.push(Ask::Run("timeline.close", json!({ "discard": true })));
                ui.close();
            }
        });
    } else if ui.button(tl("Close")).clicked() {
        asks.push(Ask::Run("timeline.close", json!({})));
    }
    ui.separator();
    let mut previewing = editor.keyframes_view.previewing;
    if ui.toggle_value(&mut previewing, tl("Play Preview")).on_hover_text(tl("Run the playhead to show the animation, without play mode (Space)")).changed() {
        asks.push(Ask::TogglePreview);
    }
    let mut recording = doc.recording;
    if ui
        .toggle_value(&mut recording, tl("Record"))
        .on_hover_text(tl("While on, changing a part in the scene view or the Inspector places a key at the playhead"))
        .changed()
    {
        asks.push(Ask::Run("timeline.record", json!({ "on": recording })));
    }
    if recording {
        ui.label(egui::RichText::new(tl("Recording")).color(t.error).strong());
    }
}

/// Length, looping and the frame rate keys snap to.
fn timing_tools(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    ui.label(tl("Length"));
    let mut length = doc.timeline.length;
    let drag = ui.add(egui::DragValue::new(&mut length).range(0.05..=bayleaf_engine::scene::timeline::MAX_LENGTH).speed(0.05).suffix(" s").max_decimals(2));
    ui.ctx().accesskit_node_builder(drag.id, |node| node.set_label(tl("Length in seconds")));
    if drag.changed() && (length - doc.timeline.length).abs() > f32::EPSILON {
        asks.push(Ask::Merged("timeline.set", json!({ "length": length }), format!("keyframes length {}", editor.gesture)));
    }
    let mut looping = doc.timeline.looping;
    if ui.checkbox(&mut looping, tl("Loops")).on_hover_text(tl("Starts over at its end; otherwise it plays once and stays at its end")).changed() {
        asks.push(Ask::Run("timeline.set", json!({ "looping": looping })));
    }
    let mut rate = doc.timeline.frame_rate;
    let drag = ui
        .add(crate::number::whole(&mut rate, |d| d.range(1..=bayleaf_engine::scene::timeline::MAX_FRAME_RATE).speed(0.2).suffix(tl(" frames/s"))))
        .on_hover_text(tl("Frames a second: dragged keys snap to them"));
    ui.ctx().accesskit_node_builder(drag.id, |node| node.set_label(tl("Frame rate, frames a second")));
    if drag.changed() && rate != doc.timeline.frame_rate {
        asks.push(Ask::Merged("timeline.set", json!({ "frameRate": rate }), format!("keyframes frame rate {}", editor.gesture)));
    }
}

/// Snapping, the curve view and zooming along time.
fn view_tools(editor: &mut Editor, ui: &mut egui::Ui) {
    let view = &mut editor.keyframes_view;
    let mut snap = !view.free;
    if ui
        .toggle_value(&mut snap, tl("Snap"))
        .on_hover_text(tl("Dragged keys snap to frames, other keys and the playhead; hold Shift to move them freely"))
        .changed()
    {
        view.free = !snap;
    }
    ui.toggle_value(&mut view.curves, tl("Curves"))
        .on_hover_text(tl("Show how the track in use changes between its keys, with handles that shape a key's curve"));
    for (text, label, factor) in [("-", "Zoom Out", 1.0 / ZOOM_STEP), ("+", "Zoom In", ZOOM_STEP)] {
        let button = ui.button(text).on_hover_text(tl(label));
        ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tl(label)));
        if button.clicked() {
            view.zoom = (view.zoom.max(1.0) * factor).clamp(1.0, MAX_ZOOM);
        }
    }
    if ui.button(tl("Show All")).on_hover_text(tl("Zoom out to the whole length (0 on the ruler)")).clicked() {
        view.zoom = 1.0;
        view.start = 0.0;
    }
}

/// Add Part, and Show Without Animation.
fn part_tools(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let objects = editor.session.timeline_prefab_objects();
    ui.menu_button(tl("Add Part"), |ui| {
        let mut any = false;
        for (part, _, name) in objects.iter().filter(|(id, _, _)| doc.timeline.part(*id).is_none()) {
            any = true;
            if ui.button(name).clicked() {
                asks.push(Ask::Run("timeline.part.add", json!({ "part": part })));
                ui.close();
            }
        }
        if !any {
            ui.label(egui::RichText::new(tl("Every object of the prefab takes part")).color(t.text_muted));
        }
    });
    if doc.timeline.is_cutscene() {
        cutscene::tools(editor, ui, doc, asks);
    }
    if doc.is_posed() && ui.button(tl("Show Without Animation")).on_hover_text(tl("Put back the values the pose replaced")).clicked() {
        editor.keyframes_view.show_pose = false;
        editor.keyframes_view.previewing = false;
        asks.push(Ask::Run("timeline.pose.end", json!({})));
    }
}

/// The time axis of the lanes.
#[derive(Clone, Copy)]
struct Axis {
    left: f32,
    right: f32,
    per_second: f32,
    start: f32,
    length: f32,
}

impl Axis {
    fn x_of(&self, time: f32) -> f32 {
        self.left + (time - self.start) * self.per_second
    }

    fn time_of(&self, x: f32) -> f32 {
        (self.start + (x - self.left) / self.per_second).clamp(0.0, self.length)
    }

    /// Seconds the lanes show at once.
    fn visible(&self) -> f32 {
        (self.right - self.left) / self.per_second
    }

    fn shows(&self, x: f32) -> bool {
        x >= self.left - KEY && x <= self.right + KEY
    }
}

/// Where dragged keys snap to.
struct Snap {
    /// One frame, in seconds.
    frame: f32,
    /// The playhead and the keys that are not moving.
    times: Vec<f32>,
    per_second: f32,
    free: bool,
}

impl Snap {
    fn new(editor: &Editor, ui: &egui::Ui, doc: &TimelineDoc, axis: &Axis) -> Self {
        let view = &editor.keyframes_view;
        let mut times = vec![doc.playhead];
        for part in &doc.timeline.parts {
            for track in &part.tracks {
                times.extend(track.keys.iter().filter(|k| !view.selected.iter().any(|s| same_key(s, part.id, &track.target, k.time))).map(|k| k.time));
            }
        }
        let free = view.free || ui.input(|i| i.modifiers.shift);
        Self { frame: 1.0 / doc.timeline.frame_rate.max(1) as f32, times, per_second: axis.per_second, free }
    }

    /// The moment `time` snaps to: a key or the playhead within [`SNAP`] points, else the nearest
    /// frame.
    fn at(&self, time: f32) -> f32 {
        if self.free {
            return time;
        }
        let near =
            self.times.iter().copied().filter(|t| (t - time).abs() * self.per_second <= SNAP).min_by(|a, b| (a - time).abs().total_cmp(&(b - time).abs()));
        near.unwrap_or_else(|| (time / self.frame).round() * self.frame)
    }
}

/// The ruler, the names on the left, the lanes (or the curve view) and the bar under them.
fn timeline_area(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    rows: &[Row],
    choices: &[(StableId, Option<StableId>, String)],
    asks: &mut Vec<Ask>,
) {
    let width = ui.available_width().max(160.0);
    let names = (width * 0.3).clamp(MIN_NAMES, NAMES);
    let length = doc.timeline.length.max(0.05);
    let zoom = editor.keyframes_view.zoom.clamp(1.0, MAX_ZOOM);
    let (header, _) = ui.allocate_exact_size(vec2(width, RULER), Sense::hover());
    let left = header.left() + names;
    let right = (header.right() - KEY).max(left + 20.0);
    let per_second = (right - left) * zoom / length;
    let visible = length / zoom;
    let view = &mut editor.keyframes_view;
    let mut start = view.start.clamp(0.0, (length - visible).max(0.0));
    // The lanes go to the playhead when it leaves them while it runs or the keyboard moves it.
    if view.follow || view.previewing {
        if doc.playhead < start || doc.playhead > start + visible {
            start = (doc.playhead - visible * 0.25).clamp(0.0, (length - visible).max(0.0));
        }
        view.follow = false;
    }
    view.start = start;
    view.zoom = zoom;
    let axis = Axis { left, right, per_second, start, length };
    let snap = Snap::new(editor, ui, doc, &axis);
    names_header(ui, doc, Rect::from_min_max(header.min, pos2(left - 4.0, header.bottom())));
    ruler(editor, ui, doc, Rect::from_min_max(pos2(left - KEY / 2.0, header.top()), header.max), &axis, asks);
    stretch_handles(editor, ui, Rect::from_min_max(pos2(left - KEY / 2.0, header.top()), header.max), &axis, &snap, asks);
    let below = SCROLLBAR + 8.0 + 20.0;
    let rows_height = (ui.available_height() - below).max(ROW_HEIGHT * 2.0);
    if editor.keyframes_view.curves {
        curve_area(editor, ui, doc, rows, choices, (&axis, names, rows_height), asks);
    } else {
        egui::ScrollArea::vertical().id_salt("keyframes rows").max_height(rows_height).auto_shrink([false, true]).show(ui, |ui| {
            rows_area(editor, ui, doc, rows, choices, (&axis, names, &snap), asks);
        });
    }
    let bar = time_scrollbar(editor, ui, &axis);
    wheel(editor, ui, Rect::from_min_max(pos2(left, header.top()), pos2(header.right(), bar.bottom())), &axis);
}

/// Over the ruler and the lanes: Ctrl and the wheel (or a pinch) zoom about the pointer, Shift and
/// the wheel (or a sideways wheel) scroll along time.
fn wheel(editor: &mut Editor, ui: &egui::Ui, lanes: Rect, axis: &Axis) {
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos()).filter(|p| lanes.contains(*p)) else { return };
    let (factor, pan) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.x));
    let view = &mut editor.keyframes_view;
    if (factor - 1.0).abs() > 1e-4 {
        let at = axis.time_of(pointer.x);
        let zoom = (view.zoom * factor).clamp(1.0, MAX_ZOOM);
        let per_second = axis.per_second * zoom / view.zoom.max(1.0);
        view.zoom = zoom;
        view.start = at - (pointer.x - axis.left) / per_second;
        ui.ctx().request_repaint();
    }
    if pan.abs() > 0.0 {
        view.start = axis.start - pan / axis.per_second;
        ui.ctx().request_repaint();
    }
}

/// Above the names: where the playhead is, in seconds and frames.
fn names_header(ui: &egui::Ui, doc: &TimelineDoc, rect: Rect) {
    let t = theme::tokens(ui);
    let frame = (doc.playhead * doc.timeline.frame_rate as f32).round();
    let text = tf("{time} s, frame {frame}", &[("time", &format!("{:.2}", doc.playhead)), ("frame", &format!("{frame:.0}"))]);
    ui.painter_at(rect).text(pos2(rect.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), t.text_muted);
}

fn ruler(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, ruler: Rect, axis: &Axis, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let length = axis.length;
    let ruler_id = ui.scope_id().with("keyframes ruler");
    let response = ui.interact(ruler, ruler_id, Sense::click_and_drag());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, tl("Playhead"));
        info.value = Some(f64::from(doc.playhead));
        info
    });
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(tl("Playhead"));
        node.set_numeric_value(f64::from(doc.playhead));
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(f64::from(length));
        node.set_value(tf("{time} seconds", &[("time", &format!("{:.2}", doc.playhead))]));
    });
    if editor.keyframes_view.focus == Some(Focus::Ruler) {
        response.request_focus();
        editor.keyframes_view.focus = None;
    }
    if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged_by(egui::PointerButton::Primary)) {
        editor.keyframes_view.show_pose = true;
        asks.push(Ask::Seek(axis.time_of(at.x)));
    }
    if response.has_focus() {
        ruler_keys(editor, ui, &response, doc, asks);
    }
    let painter = ui.painter_at(ruler);
    painter.rect_filled(ruler, theme::RADIUS, t.surface);
    ruler_marks(&painter, ruler, axis, doc.timeline.frame_rate, t);
    let x = axis.x_of(doc.playhead);
    painter.add(egui::Shape::convex_polygon(
        vec![pos2(x - 5.0, ruler.top()), pos2(x + 5.0, ruler.top()), pos2(x, ruler.top() + 7.0)],
        t.accent,
        egui::Stroke::NONE,
    ));
    if response.has_focus() {
        painter.rect_stroke(ruler, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
}

/// The keys the focused ruler answers: the playhead and zooming.
fn ruler_keys(editor: &mut Editor, ui: &egui::Ui, response: &egui::Response, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    editor.keyframes_view.focused = true;
    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
    let length = doc.timeline.length;
    let (left, right, home, end, modifiers) = ui.input(|i| {
        (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), i.key_pressed(egui::Key::Home), i.key_pressed(egui::Key::End), i.modifiers)
    });
    let (zoom_in, zoom_out, all) =
        ui.input(|i| (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals), i.key_pressed(egui::Key::Minus), i.key_pressed(egui::Key::Num0)));
    let step = if modifiers.shift {
        1.0
    } else if modifiers.command {
        1.0 / doc.timeline.frame_rate.max(1) as f32
    } else {
        STEP
    };
    let to = if home {
        Some(0.0)
    } else if end {
        Some(length)
    } else if left {
        Some((doc.playhead - step).max(0.0))
    } else if right {
        Some((doc.playhead + step).min(length))
    } else {
        None
    };
    let view = &mut editor.keyframes_view;
    if let Some(to) = to {
        view.show_pose = true;
        view.follow = true;
        asks.push(Ask::Seek(to));
    }
    if zoom_in || zoom_out {
        view.zoom = (view.zoom.max(1.0) * if zoom_in { ZOOM_STEP } else { 1.0 / ZOOM_STEP }).clamp(1.0, MAX_ZOOM);
        view.follow = true;
        view.announcement = tf("Zoom {zoom} times", &[("zoom", &format!("{:.1}", view.zoom))]);
    }
    if all {
        view.zoom = 1.0;
        view.start = 0.0;
        view.announcement = tl("The whole length shows").to_owned();
    }
}

/// The ruler's marks across the moments the lanes show, with frames when there is room for them.
fn ruler_marks(painter: &egui::Painter, ruler: Rect, axis: &Axis, frame_rate: u32, t: &theme::Tokens) {
    let frame = 1.0 / frame_rate.max(1) as f32;
    let end = (axis.start + axis.visible()).min(axis.length);
    if frame * axis.per_second >= 6.0 {
        let mut n = (axis.start / frame).floor();
        while n * frame <= end + 1e-4 {
            let x = axis.x_of(n * frame);
            painter.vline(x, (ruler.bottom() - 4.0)..=ruler.bottom(), egui::Stroke::new(1.0, t.divider));
            n += 1.0;
        }
    }
    let step = ruler_step(axis.per_second);
    let decimals = if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    };
    let mut mark = (axis.start / step).floor() * step;
    while mark <= end + 1e-4 {
        if mark >= -1e-4 {
            let x = axis.x_of(mark);
            painter.vline(x, ruler.y_range(), egui::Stroke::new(1.0, t.divider));
            painter.text(
                pos2(x + 3.0, ruler.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{mark:.decimals$}"),
                egui::FontId::proportional(11.0),
                t.text_muted,
            );
        }
        mark += step;
    }
}

/// A readable step between the ruler's marks: at least 60 points apart.
fn ruler_step(per_second: f32) -> f32 {
    [0.01, 0.02, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0, 600.0].into_iter().find(|s| s * per_second >= 60.0).unwrap_or(600.0)
}

/// The brackets on the ruler at the ends of the selected keys: dragging one stretches the keys
/// away from the other end.
fn stretch_handles(editor: &mut Editor, ui: &mut egui::Ui, ruler: Rect, axis: &Axis, snap: &Snap, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let selected = editor.keyframes_view.selected.clone();
    let first = selected.iter().map(|k| k.time).fold(f32::INFINITY, f32::min);
    let last = selected.iter().map(|k| k.time).fold(f32::NEG_INFINITY, f32::max);
    if selected.len() < 2 || last - first <= SAME_TIME {
        return;
    }
    let ends = [(first, last, "Stretch the selected keys from their start"), (last, first, "Stretch the selected keys from their end")];
    for (edge, pivot, name) in ends {
        let stretching = editor.keyframes_view.stretching.filter(|s| (s.edge - edge).abs() <= SAME_TIME);
        let x = axis.x_of(stretching.map_or(edge, |s| s.to));
        if !axis.shows(x) {
            continue;
        }
        let rect = Rect::from_center_size(pos2(x, ruler.bottom() - 6.0), vec2(10.0, 12.0));
        let response = ui.interact(rect, ui.scope_id().with(("keyframes stretch", name)), Sense::DRAG);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tl(name)));
        if response.dragged()
            && let Some(at) = response.interact_pointer_pos()
        {
            editor.keyframes_view.stretching = Some(Stretch { pivot, edge, to: snap.at(axis.time_of(at.x)) });
        }
        if response.drag_stopped()
            && let Some(stretch) = editor.keyframes_view.stretching.take()
            && (stretch.scale() - 1.0).abs() > 1e-4
        {
            asks.push(Ask::Run("timeline.key.move", json!({ "keys": selected, "scale": stretch.scale(), "pivot": stretch.pivot })));
        }
        let color = if response.hovered() || response.dragged() { t.focus } else { t.accent };
        let inward = if edge < pivot { 4.0 } else { -4.0 };
        let painter = ui.painter_at(ruler);
        let stroke = egui::Stroke::new(2.0, color);
        painter.vline(x, rect.y_range(), stroke);
        painter.hline(x..=x + inward, rect.top(), stroke);
        painter.hline(x..=x + inward, rect.bottom(), stroke);
    }
}

/// The bar under the lanes: its thumb is the part of the length they show; dragging it, or Left
/// and Right while it has the keyboard, scrolls along time.
fn time_scrollbar(editor: &mut Editor, ui: &mut egui::Ui, axis: &Axis) -> Rect {
    let t = theme::tokens(ui);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), SCROLLBAR + 4.0), Sense::hover());
    let bar = Rect::from_min_max(pos2(axis.left, row.top() + 2.0), pos2(axis.right, row.bottom() - 2.0));
    let length = axis.length;
    let visible = axis.visible().min(length);
    let room = (length - visible).max(0.0);
    let response = ui.interact(bar, ui.scope_id().with("keyframes time bar"), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tl("Visible time")));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(tl("Visible time"));
        node.set_numeric_value(f64::from(axis.start));
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(f64::from(room));
        node.set_value(tf("{from} to {to} seconds", &[("from", &format!("{:.2}", axis.start)), ("to", &format!("{:.2}", axis.start + visible))]));
    });
    let thumb_width = (bar.width() * visible / length).max(16.0).min(bar.width());
    let travel = (bar.width() - thumb_width).max(1.0);
    let thumb_left = bar.left() + if room > 0.0 { travel * axis.start / room } else { 0.0 };
    let thumb = Rect::from_min_size(pos2(thumb_left, bar.top()), vec2(thumb_width, bar.height()));
    let view = &mut editor.keyframes_view;
    if response.dragged() {
        view.start = axis.start + response.drag_delta().x * room / travel;
    } else if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        view.start = (at.x - bar.left() - thumb_width / 2.0) * room / travel;
    }
    if response.has_focus() {
        view.focused = true;
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let (left, right) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if left || right {
            view.start = axis.start + visible * 0.1 * if left { -1.0 } else { 1.0 };
        }
    }
    let painter = ui.painter();
    painter.rect_filled(bar, bar.height() / 2.0, t.surface);
    let fill = if response.hovered() || response.dragged() { t.control_hover } else { t.control };
    painter.rect_filled(thumb, bar.height() / 2.0, fill);
    if response.has_focus() {
        painter.rect_stroke(bar, bar.height() / 2.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    row
}

/// The tracks visible in the rows, for Up and Down.
fn visible_tracks(rows: &[Row]) -> Vec<(StableId, Target)> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Track { part, target, .. } => Some((*part, target.clone())),
            Row::Part { .. } | Row::Group { .. } | Row::Scene { .. } => None,
        })
        .collect()
}

/// The names on the left: parts and groups that fold, and the track rows.
fn names_column(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    rows: &[Row],
    choices: &[(StableId, Option<StableId>, String)],
    (area, names): (Rect, f32),
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let tracks = visible_tracks(rows);
    for (i, row) in rows.iter().enumerate() {
        let top = area.top() + ROW_HEIGHT * i as f32;
        let rect = Rect::from_min_size(pos2(area.left(), top), vec2(names - 4.0, ROW_HEIGHT));
        if i % 2 == 1 {
            ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(area.right(), rect.bottom())), 0.0, t.stripe);
        }
        match row {
            Row::Part { id, name, folded, .. } => part_row(editor, ui, doc, (*id, name, *folded), rect, choices, asks),
            Row::Group { part, group, label, folded, .. } => group_row(editor, ui, (*part, group, label, *folded), rect),
            Row::Scene { track, label } => cutscene::name_row(editor, ui, doc, (track, label), rect, rows, asks),
            Row::Track { part, target, label } => {
                let count = doc.timeline.part(*part).and_then(|p| p.track(target)).map_or(0, |t| t.keys.len());
                let at = tracks.iter().position(|(p, tg)| p == part && tg == target).unwrap_or(0);
                track_row(editor, ui, doc, &TrackRow { part: *part, target, label }, rect, Nav { at, tracks: &tracks, count }, asks);
            }
        }
    }
}

/// The rows with their lanes of keys. A drag behind the keys draws a box that selects them, a
/// middle drag scrolls along time, a click clears the selection.
fn rows_area(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    rows: &[Row],
    choices: &[(StableId, Option<StableId>, String)],
    (axis, names, snap): (&Axis, f32, &Snap),
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let height = (ROW_HEIGHT * rows.len() as f32).max(ROW_HEIGHT);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let lanes = Rect::from_min_max(pos2(axis.left - KEY / 2.0, area.top()), area.max);
    let back = ui.interact(lanes, ui.scope_id().with("keyframes lanes"), Sense::CLICK | Sense::DRAG);
    names_column(editor, ui, doc, rows, choices, (area, names), asks);
    let moving = Moving::new(&editor.keyframes_view, snap, axis.length);
    let mut centers: Vec<(KeyRef, egui::Pos2)> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let top = area.top() + ROW_HEIGHT * i as f32;
        let lane = Rect::from_min_max(pos2(axis.left - KEY / 2.0, top), pos2(area.right(), top + ROW_HEIGHT));
        match row {
            Row::Part { times, .. } | Row::Group { times, .. } => summary(ui, lane, times, axis, t),
            Row::Scene { track, label } => cutscene::lane_row(editor, ui, doc, (track, label), lane, axis, asks),
            Row::Track { part, target, label } => {
                let keys = doc.timeline.part(*part).and_then(|p| p.track(target)).map(|t| t.keys.clone()).unwrap_or_default();
                let row = TrackRow { part: *part, target, label };
                lane_row(editor, ui, doc, &row, (lane, &keys), (axis, snap, &moving, &mut centers), asks);
            }
        }
    }
    boxes(editor, ui, &back, &centers, axis, asks);
    // The playhead, over the lanes.
    let x = axis.x_of(doc.playhead);
    if axis.shows(x) {
        ui.painter_at(lanes).vline(x, area.y_range(), egui::Stroke::new(2.0, t.accent));
    }
}

/// A part's or a group's keys, as small marks: where any of its tracks has one.
fn summary(ui: &egui::Ui, lane: Rect, times: &[f32], axis: &Axis, t: &theme::Tokens) {
    let painter = ui.painter_at(lane);
    for time in times {
        let x = axis.x_of(*time);
        if axis.shows(x) {
            painter.circle_filled(pos2(x, lane.center().y), 2.5, t.text_muted);
        }
    }
}

/// Middle drags, boxes and clicks behind the keys.
fn boxes(editor: &mut Editor, ui: &egui::Ui, back: &egui::Response, centers: &[(KeyRef, egui::Pos2)], axis: &Axis, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let view = &mut editor.keyframes_view;
    if back.dragged_by(egui::PointerButton::Middle) {
        view.start = axis.start - back.drag_delta().x / axis.per_second;
        return;
    }
    if back.drag_started_by(egui::PointerButton::Primary) {
        view.boxing = ui.input(|i| i.pointer.press_origin());
    }
    let adding = ui.input(|i| i.modifiers.shift || i.modifiers.command);
    if let (Some(from), Some(to)) = (view.boxing, ui.input(|i| i.pointer.latest_pos())) {
        let rect = Rect::from_two_pos(from, to);
        let painter = ui.painter_at(back.rect);
        painter.rect_filled(rect, 0.0, t.accent.gamma_multiply(0.15));
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, t.focus), egui::StrokeKind::Inside);
        if back.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            view.boxing = None;
            let mut picked = if adding { view.selected.clone() } else { Vec::new() };
            for (key, _) in centers.iter().filter(|(_, at)| rect.contains(*at)) {
                if !picked.iter().any(|s| same_key(s, key.part, &key.track, key.time)) {
                    picked.push(key.clone());
                }
            }
            view.announcement = tn(picked.len() as u64, "1 key selected", "{n} keys selected");
            asks.push(Ask::Select(picked));
        }
    } else if back.clicked() && !adding {
        view.editing = None;
        asks.push(Ask::Select(Vec::new()));
    }
}

/// A track's row: whose, what it animates and its name.
struct TrackRow<'a> {
    part: StableId,
    target: &'a Target,
    label: &'a str,
}

/// Where a track row stands among the tracks, for Up and Down, and how many keys it has.
struct Nav<'a> {
    at: usize,
    tracks: &'a [(StableId, Target)],
    count: usize,
}

/// A fold arrow: the rows under it show or not. Drawn, so it needs no glyph of the font.
fn fold_button(editor: &mut Editor, ui: &mut egui::Ui, key: (StableId, Option<String>), folded: bool, name: &str) {
    let t = theme::tokens(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    let label = tf("Tracks of {name}", &[("name", name)]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(!folded));
    let c = rect.center();
    let points = if folded {
        vec![pos2(c.x - 3.0, c.y - 5.0), pos2(c.x + 4.0, c.y), pos2(c.x - 3.0, c.y + 5.0)]
    } else {
        vec![pos2(c.x - 5.0, c.y - 3.0), pos2(c.x + 5.0, c.y - 3.0), pos2(c.x, c.y + 4.0)]
    };
    let color = if response.hovered() || response.has_focus() { t.text } else { t.text_muted };
    ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
    if response.has_focus() {
        ui.painter().rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    let response = response.on_hover_text(if folded { tl("Show its tracks") } else { tl("Fold its tracks away") });
    if response.clicked() {
        let folded_list = &mut editor.keyframes_view.folded;
        if folded {
            folded_list.retain(|k| *k != key);
        } else {
            folded_list.push(key);
        }
    }
}

fn part_row(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    (part, name, folded): (StableId, &str, bool),
    rect: Rect,
    choices: &[(StableId, Option<StableId>, String)],
    asks: &mut Vec<Ask>,
) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    fold_button(editor, &mut child, (part, None), folded, name);
    child.add(egui::Label::new(egui::RichText::new(name).strong()).truncate());
    let object = choices.iter().find(|(id, _, _)| *id == part).and_then(|(_, o, _)| *o);
    let have: Vec<Target> = doc.timeline.part(part).map(|p| p.tracks.iter().map(|t| t.target.clone()).collect()).unwrap_or_default();
    let options: Vec<(Target, String)> =
        track_choices(editor, object).into_iter().filter(|c| !have.contains(c)).map(|c| (c.clone(), track_label(editor, &c))).collect();
    let menu = child.menu_button("+", |ui| {
        for (target, label) in &options {
            if ui.button(label).clicked() {
                asks.push(Ask::Run("timeline.track.add", json!({ "part": part, "track": target })));
                ui.close();
            }
        }
        if options.is_empty() {
            ui.label(tl("Nothing more to animate"));
        }
        ui.separator();
        if ui.button(tl("Remove Part")).clicked() {
            asks.push(Ask::Run("timeline.part.remove", json!({ "part": part })));
            ui.close();
        }
    });
    let label = tf("Add Track to {part}", &[("part", name)]);
    ui.ctx().accesskit_node_builder(menu.response.id, |node| node.set_label(label.clone()));
    menu.response.on_hover_text(label);
}

fn group_row(editor: &mut Editor, ui: &mut egui::Ui, (part, group, label, folded): (StableId, &str, &str, bool), rect: Rect) {
    let t = theme::tokens(ui);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.with_min_x(rect.left() + 12.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    fold_button(editor, &mut child, (part, Some(group.to_owned())), folded, label);
    child.add(egui::Label::new(egui::RichText::new(label).color(t.text_muted)).truncate());
}

fn track_row(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, row: &TrackRow<'_>, rect: Rect, nav: Nav<'_>, asks: &mut Vec<Ask>) {
    let (part, target, label) = (row.part, row.target, row.label);
    let Nav { at, tracks, count } = nav;
    let t = theme::tokens(ui);
    let id = ui.scope_id().with(("keyframes track", part, target.describe()));
    let response = ui.interact(rect, id, Sense::click());
    let in_use = editor.keyframes_view.track.as_ref().is_some_and(|(p, tg)| *p == part && tg == target);
    let name = tf("{track}, {count}", &[("track", label), ("count", &tn(count as u64, "1 key", "{n} keys"))]);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, in_use, &name));
    if editor.keyframes_view.focus == Some(Focus::Track(part, target.clone())) {
        response.request_focus();
        editor.keyframes_view.focus = None;
    }
    if response.clicked() {
        response.request_focus();
        editor.keyframes_view.track = Some((part, target.clone()));
    }
    if response.has_focus() {
        track_keys(editor, ui, &response, doc, (part, target), (at, tracks), asks);
    }
    let painter = ui.painter();
    if in_use || response.has_focus() {
        painter.rect_filled(rect, theme::RADIUS, t.surface_active);
    }
    let text_rect = rect.with_min_x(rect.left() + 30.0);
    ui.painter_at(text_rect).text(pos2(text_rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), t.text);
    if response.has_focus() {
        painter.rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    response.context_menu(|ui| {
        if ui.button(tl("Add Key at Playhead")).clicked() {
            asks.push(Ask::Run("timeline.key.set", json!({ "part": part, "track": target, "time": doc.playhead })));
            ui.close();
        }
        if ui.button(tl("Remove Track")).clicked() {
            asks.push(Ask::Run("timeline.track.remove", json!({ "part": part, "track": target })));
            ui.close();
        }
    });
}

/// The keys a focused track row answers.
fn track_keys(
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    doc: &TimelineDoc,
    (part, target): (StableId, &Target),
    (at, tracks): (usize, &[(StableId, Target)]),
    asks: &mut Vec<Ask>,
) {
    editor.keyframes_view.focused = true;
    editor.keyframes_view.track = Some((part, target.clone()));
    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    let (up, down, right, place) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::ArrowRight),
            i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::K),
        )
    });
    if up {
        editor.keyframes_view.focus = Some(at.checked_sub(1).and_then(|i| tracks.get(i)).map_or(Focus::Ruler, |(p, tg)| Focus::Track(*p, tg.clone())));
    }
    if down && let Some((p, tg)) = tracks.get(at + 1) {
        editor.keyframes_view.focus = Some(Focus::Track(*p, tg.clone()));
    }
    if right {
        let keys = doc.timeline.part(part).and_then(|p| p.track(target)).map(|t| t.keys.clone()).unwrap_or_default();
        if let Some(key) = keys.iter().find(|k| k.time >= doc.playhead - 1e-4).or(keys.last()) {
            let r = KeyRef { part, track: target.clone(), time: key.time };
            editor.keyframes_view.focus = Some(Focus::Key(part, target.clone(), key.time));
            editor.keyframes_view.follow = true;
            asks.push(Ask::Select(vec![r]));
            asks.push(Ask::Seek(key.time));
        }
    }
    if place {
        asks.push(Ask::Run("timeline.key.set", json!({ "part": part, "track": target, "time": doc.playhead })));
        editor.keyframes_view.announcement = tf("Key placed at {time} seconds", &[("time", &format!("{:.2}", doc.playhead))]);
    }
}

/// Where the selected keys show while the pointer moves or stretches them.
struct Moving {
    /// Seconds the dragged keys are moved by, snapped.
    offset: f32,
    stretch: Option<Stretch>,
    length: f32,
}

impl Moving {
    fn new(view: &KeyframesView, snap: &Snap, length: f32) -> Self {
        let offset = view.dragging.map_or(0.0, |(anchor, by)| snap.at((anchor + by).clamp(0.0, length)) - anchor);
        Self { offset, stretch: view.stretching, length }
    }

    fn shown(&self, time: f32, selected: bool) -> f32 {
        if !selected {
            return time;
        }
        let moved = self.stretch.map_or(time + self.offset, |s| s.apply(time));
        moved.clamp(0.0, self.length)
    }
}

fn lane_row(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    row: &TrackRow<'_>,
    (lane, keys): (Rect, &[Key]),
    (axis, snap, moving, centers): (&Axis, &Snap, &Moving, &mut Vec<(KeyRef, egui::Pos2)>),
    asks: &mut Vec<Ask>,
) {
    let (part, target, label) = (row.part, row.target, row.label);
    let t = theme::tokens(ui);
    // The lane itself: a double-click places a key there.
    let lane_id = ui.scope_id().with(("keyframes lane", part, target.describe()));
    let lane_response = ui.interact(lane, lane_id, Sense::CLICK);
    lane_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, tf("Keys of {track}", &[("track", label)])));
    if lane_response.double_clicked()
        && let Some(at) = lane_response.interact_pointer_pos()
    {
        asks.push(Ask::Run("timeline.key.set", json!({ "part": part, "track": target, "time": snap.at(axis.time_of(at.x)) })));
    }
    let painter = ui.painter_at(lane);
    painter.hline(lane.x_range(), lane.center().y, egui::Stroke::new(1.0, t.divider));
    for (index, key) in keys.iter().enumerate() {
        let is_selected = editor.keyframes_view.selected.iter().any(|s| same_key(s, part, target, key.time));
        let center = pos2(axis.x_of(moving.shown(key.time, is_selected)), lane.center().y);
        let this = KeyRef { part, track: target.clone(), time: key.time };
        centers.push((this.clone(), center));
        if !axis.shows(center.x) {
            continue;
        }
        let rect = Rect::from_center_size(center, vec2(KEY + 4.0, ROW_HEIGHT - 4.0));
        let id = ui.scope_id().with(("keyframes key", part, target.describe(), index));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let name = tf("Key of {track} at {time} seconds, {ease}", &[("track", label), ("time", &format!("{:.2}", key.time)), ("ease", tl(key.ease.label()))]);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_selected, &name));
        if editor.keyframes_view.focus == Some(Focus::Key(part, target.clone(), key.time)) {
            response.request_focus();
            editor.keyframes_view.focus = None;
        }
        key_pointer(editor, ui, &response, (&this, is_selected, center), axis, moving, asks);
        if response.has_focus() {
            editor.keyframes_view.focused = true;
            editor.keyframes_view.on_key = true;
            editor.keyframes_view.track = Some((part, target.clone()));
            key_keys(editor, ui, &response, doc, (part, target), (keys, index), asks);
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                editor.keyframes_view.editing = Some(center + vec2(-KEY, ROW_HEIGHT / 2.0 + 2.0));
            }
        }
        key_menu(editor, &response, (key, &this, is_selected), asks);
        draw_key(ui.painter(), center, key.ease, is_selected, response.has_focus() || response.hovered(), t);
    }
}

/// What the pointer does to a key: a click picks it (Ctrl or Shift: adds it), a double-click edits
/// it in place, a drag moves the selected keys together.
fn key_pointer(
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    (this, is_selected, center): (&KeyRef, bool, egui::Pos2),
    axis: &Axis,
    moving: &Moving,
    asks: &mut Vec<Ask>,
) {
    if response.clicked() {
        response.request_focus();
        let adding = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        let mut picked = if adding { editor.keyframes_view.selected.clone() } else { Vec::new() };
        if adding && is_selected {
            picked.retain(|s| !same_key(s, this.part, &this.track, this.time));
        } else {
            picked.push(this.clone());
        }
        asks.push(Ask::Select(picked));
        asks.push(Ask::Seek(this.time));
    }
    if response.double_clicked() {
        asks.push(Ask::Select(vec![this.clone()]));
        editor.keyframes_view.editing = Some(center + vec2(-KEY, ROW_HEIGHT / 2.0 + 2.0));
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        if !is_selected {
            asks.push(Ask::Select(vec![this.clone()]));
        }
        editor.keyframes_view.dragging = Some((this.time, 0.0));
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some((anchor, by)) = editor.keyframes_view.dragging
    {
        editor.keyframes_view.dragging = Some((anchor, by + response.drag_delta().x / axis.per_second));
    }
    if response.drag_stopped() && editor.keyframes_view.dragging.take().is_some() {
        let by = (moving.offset * 10_000.0).round() / 10_000.0;
        let keys = if is_selected { editor.keyframes_view.selected.clone() } else { vec![this.clone()] };
        if by != 0.0 {
            asks.push(Ask::Run("timeline.key.move", json!({ "keys": keys, "by": by })));
        }
    }
}

/// A key's right-click menu: how it eases, Edit, Copy and Delete.
fn key_menu(editor: &mut Editor, response: &egui::Response, (key, this, is_selected): (&Key, &KeyRef, bool), asks: &mut Vec<Ask>) {
    response.context_menu(|ui| {
        for ease in Ease::ALL {
            if ui.radio(key.ease == ease, tl(ease.label())).clicked() {
                asks.push(Ask::Run("timeline.key.set", json!({ "part": this.part, "track": this.track, "time": key.time, "ease": ease })));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tl("Edit")).clicked() {
            asks.push(Ask::Select(vec![this.clone()]));
            editor.keyframes_view.editing = Some(response.rect.left_bottom());
            ui.close();
        }
        if ui.button(tl("Copy")).clicked() {
            if !is_selected {
                asks.push(Ask::Select(vec![this.clone()]));
            }
            asks.push(Ask::Copy);
            ui.close();
        }
        if ui.button(tl("Delete")).clicked() {
            let keys = if is_selected { editor.keyframes_view.selected.clone() } else { vec![this.clone()] };
            asks.push(Ask::Run("timeline.key.remove", json!({ "keys": keys })));
            ui.close();
        }
    });
}

/// A key: its shape says how it eases (square steps, diamond even, circle smooth, triangle its own
/// curve); a selected key is filled with the accent and ringed, so colour is not the only sign.
fn draw_key(painter: &egui::Painter, center: egui::Pos2, ease: Ease, selected: bool, hot: bool, t: &theme::Tokens) {
    let r = KEY / 2.0;
    let fill = if selected { t.accent } else { t.text };
    let stroke = egui::Stroke::new(1.0, t.panel);
    match ease {
        Ease::Step => {
            painter.rect(Rect::from_center_size(center, vec2(KEY - 2.0, KEY - 2.0)), 1.0, fill, stroke, egui::StrokeKind::Inside);
        }
        Ease::Linear => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(center.x, center.y - r), pos2(center.x + r, center.y), pos2(center.x, center.y + r), pos2(center.x - r, center.y)],
                fill,
                stroke,
            ));
        }
        Ease::Smooth => {
            painter.circle(center, r - 0.5, fill, stroke);
        }
        Ease::Curve => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(center.x, center.y - r), pos2(center.x + r, center.y + r - 1.0), pos2(center.x - r, center.y + r - 1.0)],
                fill,
                stroke,
            ));
        }
    }
    if selected || hot {
        painter.circle_stroke(center, r + 3.0, egui::Stroke::new(if hot { 2.0 } else { 1.5 }, t.focus));
    }
}

/// The keys a focused key answers.
fn key_keys(
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    doc: &TimelineDoc,
    (part, target): (StableId, &Target),
    (keys, index): (&[Key], usize),
    asks: &mut Vec<Ask>,
) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() })
    });
    let Some(key) = keys.get(index) else { return };
    let this = KeyRef { part, track: target.clone(), time: key.time };
    let (left, right, alt, shift, space, ease, delete, escape) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
            i.modifiers.alt,
            i.modifiers.shift,
            i.key_pressed(egui::Key::Space),
            i.key_pressed(egui::Key::E),
            i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let view = &editor.keyframes_view;
    let chosen = if view.selected.iter().any(|s| same_key(s, part, target, key.time)) { view.selected.clone() } else { vec![this.clone()] };
    if (left || right) && alt {
        // Nudge the selected keys; the focus follows this key to its new moment.
        let by = if shift { FINE } else { NUDGE } * if left { -1.0 } else { 1.0 };
        let to = (key.time + by).clamp(0.0, doc.timeline.length);
        asks.push(Ask::Run("timeline.key.move", json!({ "keys": chosen, "by": by })));
        editor.keyframes_view.focus = Some(Focus::Key(part, target.clone(), to));
        editor.keyframes_view.announcement = tf("Key moved to {time} seconds", &[("time", &format!("{to:.2}"))]);
    } else if left || right {
        let next = if left { index.checked_sub(1) } else { Some(index + 1) };
        if let Some(time) = next.and_then(|n| keys.get(n)).map(|k| k.time) {
            editor.keyframes_view.focus = Some(Focus::Key(part, target.clone(), time));
            editor.keyframes_view.follow = true;
            asks.push(Ask::Select(vec![KeyRef { part, track: target.clone(), time }]));
            asks.push(Ask::Seek(time));
        }
    }
    stretch_keys(editor, ui, &chosen, (part, target, key.time), asks);
    if space {
        let mut picked = editor.keyframes_view.selected.clone();
        if picked.iter().any(|s| same_key(s, part, target, key.time)) {
            picked.retain(|s| !same_key(s, part, target, key.time));
        } else {
            picked.push(this.clone());
        }
        asks.push(Ask::Select(picked));
    }
    if ease {
        // E goes round the plain eases; a curve is chosen in the key's settings or by its handles.
        let plain = [Ease::Step, Ease::Linear, Ease::Smooth];
        let at = plain.iter().position(|e| *e == key.ease).unwrap_or(plain.len() - 1);
        let next = plain.get((at + 1) % plain.len()).copied().unwrap_or_default();
        let merge = format!("keyframes ease {}", ui.ctx().cumulative_pass_nr());
        for k in &chosen {
            asks.push(Ask::Merged("timeline.key.set", json!({ "part": k.part, "track": k.track, "time": k.time, "ease": next }), merge.clone()));
        }
        editor.keyframes_view.announcement = tf("Eases: {ease}", &[("ease", tl(next.label()))]);
    }
    if delete {
        asks.push(Ask::Run("timeline.key.remove", json!({ "keys": chosen })));
        asks.push(Ask::Select(Vec::new()));
        editor.keyframes_view.focus = Some(Focus::Track(part, target.clone()));
        editor.keyframes_view.announcement = tf("{count} deleted", &[("count", &tn(chosen.len() as u64, "1 key", "{n} keys"))]);
    }
    if escape {
        editor.keyframes_view.focus = Some(Focus::Track(part, target.clone()));
    }
}

/// [ and ] on a key: the selected keys squeeze towards, or stretch away from, the earliest of them.
fn stretch_keys(editor: &mut Editor, ui: &egui::Ui, chosen: &[KeyRef], (part, target, time): (StableId, &Target, f32), asks: &mut Vec<Ask>) {
    let (squeeze, stretch) = ui.input(|i| (i.key_pressed(egui::Key::OpenBracket), i.key_pressed(egui::Key::CloseBracket)));
    if !(squeeze || stretch) || chosen.len() < 2 {
        return;
    }
    let pivot = chosen.iter().map(|k| k.time).fold(f32::INFINITY, f32::min);
    let scale = if stretch { STRETCH_STEP } else { 1.0 / STRETCH_STEP };
    asks.push(Ask::Run("timeline.key.move", json!({ "keys": chosen, "scale": scale, "pivot": pivot })));
    editor.keyframes_view.focus = Some(Focus::Key(part, target.clone(), pivot + (time - pivot) * scale));
    editor.keyframes_view.announcement = if stretch { tl("Keys stretched").to_owned() } else { tl("Keys squeezed").to_owned() };
}

/// The selected keys with their settings, as they are in the timeline.
fn selected_keys(editor: &Editor, doc: &TimelineDoc) -> Vec<(KeyRef, Key)> {
    editor
        .keyframes_view
        .selected
        .iter()
        .filter_map(|r| {
            let track = doc.timeline.part(r.part)?.track(&r.track)?;
            Some((r.clone(), track.keys.get(track.key_at(r.time)?)?.clone()))
        })
        .collect()
}

/// The selected key's time, value, ease and curve; for several keys, their ease and span.
fn key_settings(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    if cutscene::key_settings(editor, ui, doc, asks) {
        return;
    }
    let t = theme::tokens(ui);
    let keys = selected_keys(editor, doc);
    match keys.as_slice() {
        [] => {
            ui.add(
                egui::Label::new(egui::RichText::new(tl("Select a key to change it here: click it, or drag a box around several.")).color(t.text_muted)).wrap(),
            );
        }
        [(r, key)] => one_key(editor, ui, doc, r, key, asks),
        many => many_keys(editor, ui, many, asks),
    }
}

fn one_key(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, r: &KeyRef, key: &Key, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let gesture = editor.gesture;
    let track = track_label(editor, &r.track);
    let mut ended = false;
    ui.label(egui::RichText::new(tf("Key of {track}", &[("track", &track)])).strong());
    crate::value_editor::row(ui, t, "Time", |ui, label, width| {
        let mut time = key.time;
        let drag = ui
            .add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut time).range(0.0..=doc.timeline.length).speed(0.01).suffix(" s").max_decimals(3))
            .labelled_by(label);
        if drag.changed() && (time - key.time).abs() > SAME_TIME {
            asks.push(Ask::Merged("timeline.key.move", json!({ "keys": [r], "by": time - key.time }), format!("keyframes time {gesture}")));
        }
        ended |= drag.drag_stopped() || drag.lost_focus();
    });
    let frame = (key.time * doc.timeline.frame_rate as f32).round();
    ui.label(egui::RichText::new(tf("Frame {frame}", &[("frame", &format!("{frame:.0}"))])).small().color(t.text_muted));
    crate::value_editor::row(ui, t, "Value", |ui, label, width| {
        let mut value = key.value.clone();
        let outcome = crate::value_editor::edit(ui, &mut value, "keyframes key value", label, width);
        if outcome.changed {
            asks.push(Ask::Merged(
                "timeline.key.set",
                json!({ "part": r.part, "track": r.track, "time": key.time, "value": value }),
                format!("keyframes value {gesture}"),
            ));
        }
        ended |= outcome.ended;
    });
    ease_row(ui, t, std::slice::from_ref(r), &[key.ease], asks);
    if key.ease == Ease::Curve {
        ended |= curve_fields(ui, t, r, key.handles(), gesture, asks);
    }
    if ended {
        editor.gesture += 1;
    }
}

fn many_keys(editor: &mut Editor, ui: &mut egui::Ui, keys: &[(KeyRef, Key)], asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let gesture = editor.gesture;
    ui.label(egui::RichText::new(tn(keys.len() as u64, "1 key selected", "{n} keys selected")).strong());
    let refs: Vec<KeyRef> = keys.iter().map(|(r, _)| r.clone()).collect();
    let eases: Vec<Ease> = keys.iter().map(|(_, k)| k.ease).collect();
    ease_row(ui, t, &refs, &eases, asks);
    let first = refs.iter().map(|k| k.time).fold(f32::INFINITY, f32::min);
    let last = refs.iter().map(|k| k.time).fold(f32::NEG_INFINITY, f32::max);
    let span = last - first;
    if span > SAME_TIME {
        let mut ended = false;
        crate::value_editor::row(ui, t, "Span", |ui, label, width| {
            let mut wanted = span;
            let drag = ui
                .add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut wanted).range(0.01..=1000.0).speed(0.01).suffix(" s").max_decimals(3))
                .labelled_by(label);
            let drag = drag.on_hover_text(tl("Seconds from the first selected key to the last: changing it stretches them from the first"));
            if drag.changed() && (wanted - span).abs() > SAME_TIME {
                asks.push(Ask::Merged(
                    "timeline.key.move",
                    json!({ "keys": refs, "scale": wanted / span, "pivot": first }),
                    format!("keyframes span {gesture}"),
                ));
            }
            ended |= drag.drag_stopped() || drag.lost_focus();
        });
        if ended {
            editor.gesture += 1;
        }
    }
    ui.horizontal(|ui| {
        if ui.button(tl("Copy")).clicked() {
            asks.push(Ask::Copy);
        }
        if ui.button(tl("Delete")).clicked() {
            asks.push(Ask::Run("timeline.key.remove", json!({ "keys": refs })));
        }
    });
}

/// How the keys ease: one choice each, the one they all share marked.
fn ease_row(ui: &mut egui::Ui, t: &theme::Tokens, keys: &[KeyRef], eases: &[Ease], asks: &mut Vec<Ask>) {
    crate::value_editor::row(ui, t, "Eases", |ui, _, _| {
        ui.horizontal_wrapped(|ui| {
            for ease in Ease::ALL {
                let all = eases.iter().all(|e| *e == ease);
                let button = ui.selectable_label(all, tl(ease.label()));
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_label(tf("Eases {ease}", &[("ease", tl(ease.label()))])));
                if button.clicked() {
                    let merge = format!("keyframes ease {}", ui.ctx().cumulative_pass_nr());
                    for k in keys {
                        asks.push(Ask::Merged("timeline.key.set", json!({ "part": k.part, "track": k.track, "time": k.time, "ease": ease }), merge.clone()));
                    }
                }
            }
        });
    });
}

/// A curve's two handles as numbers: across (0 to 1 of the way to the next key) and up (0 this
/// key's value, 1 the next's). Returns whether an edit ended.
fn curve_fields(ui: &mut egui::Ui, t: &theme::Tokens, r: &KeyRef, handles: [f32; 4], gesture: u64, asks: &mut Vec<Ask>) -> bool {
    let mut ended = false;
    for (which, name) in [(0, "First handle"), (1, "Second handle")] {
        crate::value_editor::row(ui, t, name, |ui, _, width| {
            let mut curve = handles;
            let half = (width / 2.0 - 4.0).max(40.0);
            let mut changed = false;
            for (offset, part, range) in [(0, "across", 0.0..=1.0), (1, "up", -CURVE_REACH..=1.0 + CURVE_REACH)] {
                let Some(value) = curve.get_mut(which * 2 + offset) else { continue };
                let drag = ui
                    .add_sized([half, ROW_HEIGHT - 4.0], egui::DragValue::new(value).range(range).speed(0.01).max_decimals(3).prefix(format!("{} ", tl(part))));
                ui.ctx().accesskit_node_builder(drag.id, |node| node.set_label(tf("{handle} {part}", &[("handle", tl(name)), ("part", tl(part))])));
                changed |= drag.changed();
                ended |= drag.drag_stopped() || drag.lost_focus();
            }
            if changed {
                asks.push(Ask::Merged(
                    "timeline.key.set",
                    json!({ "part": r.part, "track": r.track, "time": r.time, "curve": curve }),
                    format!("keyframes curve {gesture}"),
                ));
            }
        });
    }
    ended
}

/// The selected key's settings in place, after a double-click, Enter or Edit: Escape, Done or a
/// click elsewhere closes them.
fn key_popup(editor: &mut Editor, ui: &egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    let Some(at) = editor.keyframes_view.editing else { return };
    let keys = selected_keys(editor, doc);
    let Some((r, key)) = keys.first().cloned() else {
        // Until the key picked is selected, which happens after this frame.
        return;
    };
    let mut done = false;
    let area = egui::Area::new(egui::Id::unique("keyframes key in place")).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(260.0);
            one_key(editor, ui, doc, &r, &key, asks);
            done = ui.button(tl("Done")).clicked();
        });
    });
    let (escape, elsewhere) =
        ui.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p))));
    if done || escape || elsewhere {
        editor.keyframes_view.editing = None;
        if done || escape {
            editor.keyframes_view.focus = Some(Focus::Key(r.part, r.track.clone(), r.time));
        }
    }
}

/// A value's numbers, for the curve view: a number, or a list of them.
fn numbers(value: &Value) -> Option<Vec<f64>> {
    match value {
        Value::Number(n) => Some(vec![n.as_f64()?]),
        Value::Array(items) => items.iter().map(Value::as_f64).collect(),
        _ => None,
    }
}

/// The curve view: the names on the left, scrolling on their own, and the track in use as a graph
/// of its values over time, as tall as the panel has room for.
fn curve_area(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    rows: &[Row],
    choices: &[(StableId, Option<StableId>, String)],
    (axis, names, room): (&Axis, f32, f32),
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), room.max(CURVE_HEIGHT.min(room))), Sense::hover());
    let mut column = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(area.min, vec2(names, area.height()))));
    egui::ScrollArea::vertical().id_salt("keyframes curve names").auto_shrink([false, false]).show(&mut column, |ui| {
        let (list, _) = ui.allocate_exact_size(vec2(names, ROW_HEIGHT * rows.len() as f32), Sense::hover());
        names_column(editor, ui, doc, rows, choices, (list, names), asks);
    });
    let graph = Rect::from_min_max(pos2(axis.left - KEY / 2.0, area.top()), area.max);
    let in_use = editor.keyframes_view.track.clone().and_then(|(part, target)| Some((part, doc.timeline.part(part)?.track(&target)?.clone())));
    let painter = ui.painter_at(graph);
    painter.rect_filled(graph, theme::RADIUS, t.surface);
    match in_use.filter(|(_, track)| track.keys.iter().any(|k| numbers(&k.value).is_some())) {
        Some((part, track)) => draw_curves(editor, ui, graph, axis, (part, &track), asks),
        None => {
            let text = tl("Pick a track of numbers on the left to see how its values change.");
            painter.text(graph.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), t.text_muted);
        }
    }
    let x = axis.x_of(doc.playhead);
    if axis.shows(x) {
        painter.vline(x, graph.y_range(), egui::Stroke::new(2.0, t.accent));
    }
}

/// One handle of a key's curve, where it is drawn.
struct Handle {
    /// The key whose curve it shapes.
    key: KeyRef,
    /// 0 the first handle (near the key), 1 the second (near the next key).
    which: usize,
    handles: [f32; 4],
    /// The key's moment and value, and how far to the next, on the number drawn.
    from: (f32, f64),
    span: (f32, f64),
}

impl Handle {
    fn time(&self) -> f32 {
        self.from.0 + self.handles.get(self.which * 2).copied().unwrap_or(0.0) * self.span.0
    }

    fn value(&self) -> f64 {
        self.from.1 + f64::from(self.handles.get(self.which * 2 + 1).copied().unwrap_or(0.0)) * self.span.1
    }

    /// The end of the curve the handle leans from.
    fn anchor(&self) -> (f32, f64) {
        if self.which == 0 { self.from } else { (self.from.0 + self.span.0, self.from.1 + self.span.1) }
    }
}

/// The handles shown: those of keys that follow a curve, and of selected keys (dragging one makes
/// the key follow a curve). Each on the number that changes most to the next key.
fn handles_of(editor: &Editor, part: StableId, track: &Track) -> Vec<Handle> {
    let mut out = Vec::new();
    for pair in track.keys.windows(2) {
        let [key, next] = pair else { continue };
        let selected = editor.keyframes_view.selected.iter().any(|s| same_key(s, part, &track.target, key.time));
        if key.ease != Ease::Curve && !selected {
            continue;
        }
        let (Some(a), Some(b)) = (numbers(&key.value), numbers(&next.value)) else { continue };
        let Some((v0, v1)) = a.iter().zip(&b).map(|(x, y)| (*x, *y)).max_by(|p, q| (p.1 - p.0).abs().total_cmp(&(q.1 - q.0).abs())) else { continue };
        for which in [0, 1] {
            out.push(Handle {
                key: KeyRef { part, track: track.target.clone(), time: key.time },
                which,
                handles: key.handles(),
                from: (key.time, v0),
                span: (next.time - key.time, v1 - v0),
            });
        }
    }
    out
}

/// The graph's value range: every number drawn and every handle, with some room.
fn value_range(samples: &[(f32, Vec<f64>)], handles: &[Handle]) -> (f64, f64) {
    let values = samples.iter().flat_map(|(_, v)| v.iter().copied()).chain(handles.iter().map(Handle::value));
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if !lo.is_finite() || !hi.is_finite() {
        return (-1.0, 1.0);
    }
    let pad = ((hi - lo) * 0.1).max(1e-3);
    if hi - lo < 1e-6 { (lo - 1.0, hi + 1.0) } else { (lo - pad, hi + pad) }
}

/// The graph's mapping between values and heights.
#[derive(Clone, Copy)]
struct Heights {
    top: f32,
    bottom: f32,
    lo: f64,
    hi: f64,
}

impl Heights {
    fn y_of(self, value: f64) -> f32 {
        self.bottom - ((value - self.lo) / (self.hi - self.lo)) as f32 * (self.bottom - self.top)
    }

    fn value_of(self, y: f32) -> f64 {
        self.lo + f64::from((self.bottom - y) / (self.bottom - self.top)) * (self.hi - self.lo)
    }
}

fn draw_curves(editor: &mut Editor, ui: &mut egui::Ui, graph: Rect, axis: &Axis, (part, track): (StableId, &Track), asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let painter = ui.painter_at(graph);
    let steps = ((axis.right - axis.left) / 3.0).ceil().clamp(2.0, 2000.0) as usize;
    let samples: Vec<(f32, Vec<f64>)> = (0..=steps)
        .map(|i| {
            let time = (axis.start + axis.visible() * i as f32 / steps as f32).min(axis.length);
            (time, track.value_at(time).as_ref().and_then(numbers).unwrap_or_default())
        })
        .collect();
    let handles = handles_of(editor, part, track);
    let (lo, hi) = value_range(&samples, &handles);
    let heights = Heights { top: graph.top() + 10.0, bottom: graph.bottom() - 10.0, lo, hi };
    for value in [lo, (lo + hi) / 2.0, hi] {
        let y = heights.y_of(value);
        painter.hline(graph.x_range(), y, egui::Stroke::new(1.0, t.divider));
        painter.text(pos2(graph.left() + 4.0, y), egui::Align2::LEFT_BOTTOM, format!("{value:.2}"), egui::FontId::proportional(10.0), t.text_muted);
    }
    let colors = [t.axis_x, t.axis_y, t.axis_z, t.accent];
    let count = samples.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    for c in 0..count {
        let color = colors.get(c).copied().unwrap_or(t.text);
        let points: Vec<egui::Pos2> = samples.iter().filter_map(|(time, v)| Some(pos2(axis.x_of(*time), heights.y_of(*v.get(c)?)))).collect();
        if let Some(last) = points.last().copied() {
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, color)));
            // A letter at the line's end, so colour is not the only sign of which number it is.
            if count > 1 {
                let letter = ["X", "Y", "Z", "W"].get(c).copied().unwrap_or("");
                painter.text(last + vec2(-4.0, -2.0), egui::Align2::RIGHT_BOTTOM, letter, egui::FontId::proportional(11.0), color);
            }
        }
    }
    let label = track_label(editor, &track.target);
    for key in &track.keys {
        curve_key(editor, ui, (part, track, &label), key, axis, heights, asks);
    }
    for handle in &handles {
        curve_handle(editor, ui, handle, axis, heights, asks);
    }
}

/// A key on the curve view: drawn on each of its numbers; a click on the first picks it.
fn curve_key(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    (part, track, label): (StableId, &Track, &str),
    key: &Key,
    axis: &Axis,
    heights: Heights,
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let x = axis.x_of(key.time);
    let Some(values) = numbers(&key.value).filter(|_| axis.shows(x)) else { return };
    let selected = editor.keyframes_view.selected.iter().any(|s| same_key(s, part, &track.target, key.time));
    for (c, value) in values.iter().enumerate() {
        let center = pos2(x, heights.y_of(*value));
        let mut hot = false;
        if c == 0 {
            let response = ui.interact(
                Rect::from_center_size(center, vec2(KEY + 4.0, KEY + 4.0)),
                ui.scope_id().with(("curve key", part, track.target.describe(), key.time.to_bits())),
                Sense::click(),
            );
            let name =
                tf("Key of {track} at {time} seconds, {ease}", &[("track", label), ("time", &format!("{:.2}", key.time)), ("ease", tl(key.ease.label()))]);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
            if response.clicked() {
                asks.push(Ask::Select(vec![KeyRef { part, track: track.target.clone(), time: key.time }]));
                asks.push(Ask::Seek(key.time));
            }
            hot = response.hovered() || response.has_focus();
        }
        draw_key(ui.painter(), center, key.ease, selected, hot, t);
    }
}

/// A handle of a key's curve: a drag or the arrows move it, making the key follow its curve.
fn curve_handle(editor: &mut Editor, ui: &mut egui::Ui, handle: &Handle, axis: &Axis, heights: Heights, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let at = pos2(axis.x_of(handle.time()), heights.y_of(handle.value()));
    let (anchor_time, anchor_value) = handle.anchor();
    let anchor = pos2(axis.x_of(anchor_time), heights.y_of(anchor_value));
    let id = ui.scope_id().with(("curve handle", handle.key.part, handle.key.track.describe(), handle.key.time.to_bits(), handle.which));
    let response = ui.interact(Rect::from_center_size(at, vec2(12.0, 12.0)), id, Sense::click_and_drag());
    let which = if handle.which == 0 { tl("First handle") } else { tl("Second handle") };
    let [across, up] = [handle.handles.get(handle.which * 2), handle.handles.get(handle.which * 2 + 1)].map(|v| v.copied().unwrap_or(0.0));
    let name = tf("{handle} of the key at {time} seconds", &[("handle", which), ("time", &format!("{:.2}", handle.key.time))]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_value(tf("across {across}, up {up}", &[("across", &format!("{across:.2}")), ("up", &format!("{up:.2}"))]))
    });
    let mut curve = handle.handles;
    let mut moved = None;
    if response.dragged()
        && let Some(p) = response.interact_pointer_pos()
    {
        let x = if handle.span.0 > 0.0 { (axis.time_of(p.x) - handle.from.0) / handle.span.0 } else { across };
        let y = if handle.span.1.abs() > 1e-9 { ((heights.value_of(p.y) - handle.from.1) / handle.span.1) as f32 } else { up };
        moved = Some((x, y));
    }
    if response.drag_stopped() {
        editor.gesture += 1;
    }
    if response.has_focus() {
        editor.keyframes_view.focused = true;
        editor.keyframes_view.on_key = true;
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let (l, r, u, d, fine) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.modifiers.shift,
            )
        });
        let step = if fine { HANDLE_FINE } else { HANDLE_STEP };
        let dx = (f32::from(u8::from(r)) - f32::from(u8::from(l))) * step;
        let dy = (f32::from(u8::from(u)) - f32::from(u8::from(d))) * step;
        if dx != 0.0 || dy != 0.0 {
            moved = Some((across + dx, up + dy));
        }
    }
    if let Some((x, y)) = moved {
        if let Some(v) = curve.get_mut(handle.which * 2) {
            *v = x.clamp(0.0, 1.0);
        }
        if let Some(v) = curve.get_mut(handle.which * 2 + 1) {
            *v = y.clamp(-CURVE_REACH, 1.0 + CURVE_REACH);
        }
        let k = &handle.key;
        asks.push(Ask::Merged(
            "timeline.key.set",
            json!({ "part": k.part, "track": k.track, "time": k.time, "curve": curve }),
            format!("keyframes handle {}", editor.gesture),
        ));
    }
    let painter = ui.painter();
    let color = if response.hovered() || response.has_focus() || response.dragged() { t.focus } else { t.text_muted };
    painter.line_segment([anchor, at], egui::Stroke::new(1.0, color));
    painter.circle(at, 4.5, t.panel, egui::Stroke::new(2.0, color));
}

/// While the preview plays, the playhead runs with time.
fn preview(editor: &mut Editor, ui: &egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    // Space on a key selects it; on the ruler or a track row it plays and pauses.
    let view = &editor.keyframes_view;
    if view.focused && !view.on_key && !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Space)) {
        asks.push(Ask::TogglePreview);
    }
    if !editor.keyframes_view.previewing || editor.session.is_playing() {
        return;
    }
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut time = doc.playhead + dt;
    if time > doc.timeline.length {
        if doc.timeline.looping {
            time = time.rem_euclid(doc.timeline.length);
        } else {
            time = doc.timeline.length;
            editor.keyframes_view.previewing = false;
        }
    }
    asks.push(Ask::Seek(time));
    ui.ctx().request_repaint();
}

/// Where moved keys are now, so they stay selected.
fn follow_moved(editor: &mut Editor, id: &str, result: Option<Value>) {
    if id == "timeline.key.move"
        && let Some(keys) = result.and_then(|r| serde_json::from_value::<Vec<KeyRef>>(r["keys"].clone()).ok())
    {
        editor.keyframes_view.selected = keys;
    }
}

fn run(editor: &mut Editor, asks: Vec<Ask>) {
    for ask in asks {
        match ask {
            // Moving the playhead is not worth a status line each frame.
            Ask::Seek(time) => {
                let _ = editor.registry.execute(&mut editor.session, "timeline.seek", &json!({ "time": time }));
            }
            Ask::Run(id, params) => {
                let result = editor.dispatch(id, &params, None);
                follow_moved(editor, id, result);
                if id == "timeline.close" && editor.session.timeline().is_none() {
                    editor.keyframes_view = KeyframesView::default();
                }
                if id == "timeline.key.remove" {
                    editor.keyframes_view.selected.clear();
                    editor.keyframes_view.editing = None;
                }
            }
            Ask::Merged(id, params, key) => {
                let result = editor.dispatch(id, &params, Some(&key));
                follow_moved(editor, id, result);
            }
            Ask::Select(keys) => {
                // A part's key picked: the scene key is not.
                if !keys.is_empty() {
                    editor.keyframes_view.scene_key = None;
                }
                editor.keyframes_view.selected = keys;
            }
            Ask::Copy => copy_selected(editor),
            Ask::TogglePreview => {
                let view = &mut editor.keyframes_view;
                view.previewing = !view.previewing;
                view.show_pose = true;
            }
        }
    }
}

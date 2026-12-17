//! A cutscene's scene tracks in the Keyframes panel: its camera cuts, sound, event and
//! post-processing tracks above the parts, and each part's On/Off, clip and light tracks under its
//! own. They work like the parts'
//! tracks: a row per track whose keys sit on its lane, the selected key's settings beside the
//! lanes. Every edit is a `cutscene.*` command, one undo step.
//!
//! Keyboard: on a scene track's row, Enter or K places a key at the playhead, Right goes to its
//! keys, Up and Down go between the scene tracks. On a key, Left and Right go to the next keys,
//! Alt+Left and Alt+Right move it (Alt+Shift: finely), Delete deletes it and Escape goes back to
//! its row.

use bayleaf_core::StableId;
use bayleaf_engine::cutscene_cmds::TrackRef;
use bayleaf_engine::scene::components::Camera;
use bayleaf_engine::scene::timeline::{Ease, LightValue, PostValue, SAME_TIME, Timed, Timeline};
use bayleaf_engine::timeline_cmds::TimelineDoc;
use egui::{Rect, Sense, pos2, vec2};
use serde_json::{Value, json};

use super::{Ask, Axis, FINE, KEY, NUDGE, Row};
use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT};

/// What the keyboard works on next frame among the scene tracks: a row, or a key of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SceneFocus {
    Row(TrackRef),
    Key(TrackRef, f32),
}

/// A key of a scene track: its moment and what it does, in words.
struct SceneKey {
    time: f32,
    says: String,
}

/// The rows above the parts: the camera cuts, then the sound and the event tracks.
pub(super) fn scene_rows(editor: &Editor, timeline: &Timeline) -> Vec<Row> {
    let Some(cutscene) = &timeline.cutscene else { return Vec::new() };
    let mut tracks = vec![TrackRef::Cuts];
    tracks.extend((0..cutscene.sounds.len()).map(|index| TrackRef::Sound { index }));
    tracks.extend((0..cutscene.events.len()).map(|index| TrackRef::Event { index }));
    tracks.extend(cutscene.post.iter().map(|t| TrackRef::Post { value: t.value }));
    tracks.into_iter().map(|track| Row::Scene { label: label_of(editor, timeline, &track), track }).collect()
}

/// A part's own scene tracks, under its property tracks.
pub(super) fn part_rows(editor: &Editor, timeline: &Timeline, part: StableId) -> Vec<Row> {
    let Some(entry) = timeline.part(part) else { return Vec::new() };
    let mut tracks = Vec::new();
    if entry.active.is_some() {
        tracks.push(TrackRef::Active { part });
    }
    if entry.clips.is_some() {
        tracks.push(TrackRef::Clips { part });
    }
    tracks.extend(entry.lights.iter().map(|t| TrackRef::Light { part, value: t.value }));
    tracks.into_iter().map(|track| Row::Scene { label: label_of(editor, timeline, &track), track }).collect()
}

/// The scene tracks among the rows, in order, for Up and Down.
fn scene_tracks(rows: &[Row]) -> Vec<TrackRef> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Scene { track, .. } => Some(track.clone()),
            _ => None,
        })
        .collect()
}

fn object_name(editor: &Editor, id: StableId) -> String {
    editor.session.scene().name(id).map_or_else(|| tl("Missing object").to_owned(), str::to_owned)
}

fn label_of(editor: &Editor, timeline: &Timeline, track: &TrackRef) -> String {
    let cutscene = timeline.cutscene.as_ref();
    let named = |name: &str, otherwise: &str| if name.trim().is_empty() { tl(otherwise).to_owned() } else { name.to_owned() };
    match track {
        TrackRef::Cuts => tl("Camera Cuts").to_owned(),
        TrackRef::Sound { index } => {
            cutscene.and_then(|c| c.sounds.get(*index)).map_or_else(|| tl("Sound Track").to_owned(), |t| named(&t.name, "Sound Track"))
        }
        TrackRef::Event { index } => {
            cutscene.and_then(|c| c.events.get(*index)).map_or_else(|| tl("Event Track").to_owned(), |t| named(&t.name, "Event Track"))
        }
        TrackRef::Active { part } => tf("{object} On/Off", &[("object", &object_name(editor, *part))]),
        TrackRef::Clips { part } => tf("{object} Clips", &[("object", &object_name(editor, *part))]),
        TrackRef::Light { part, value } => tf("{object} Light {value}", &[("object", &object_name(editor, *part)), ("value", tl(value.label()))]),
        TrackRef::Post { value } => tf("Post-processing {value}", &[("value", tl(value.label()))]),
    }
}

/// A light's or the picture's keyed value, in words: a number, or a colour's three.
fn value_words(value: &Value) -> String {
    match value {
        Value::Array(items) => items.iter().map(|v| format!("{:.2}", v.as_f64().unwrap_or_default())).collect::<Vec<_>>().join(", "),
        other => format!("{:.2}", other.as_f64().unwrap_or_default()),
    }
}

/// The keys of a light or post-processing track, saying their value.
fn valued_keys(keys: &[bayleaf_engine::scene::timeline::Key], label: &str) -> Vec<SceneKey> {
    keys.iter().map(|k| SceneKey { time: k.time, says: tf("{value} {amount}", &[("value", tl(label)), ("amount", &value_words(&k.value))]) }).collect()
}

/// The keys of a light or post-processing track.
fn value_keys<'a>(timeline: &'a Timeline, track: &TrackRef) -> Option<&'a [bayleaf_engine::scene::timeline::Key]> {
    match track {
        TrackRef::Light { part, value } => timeline.part(*part).and_then(|p| p.light(*value)).map(|t| t.keys.as_slice()),
        TrackRef::Post { value } => timeline.cutscene.as_ref().and_then(|c| c.post_track(*value)).map(|t| t.keys.as_slice()),
        _ => None,
    }
}

/// The keys of `track`, in time order, with what each does.
fn keys_of(editor: &Editor, timeline: &Timeline, track: &TrackRef) -> Vec<SceneKey> {
    let cutscene = timeline.cutscene.as_ref();
    match track {
        TrackRef::Cuts => cutscene
            .map(|c| {
                c.cuts
                    .iter()
                    .map(|k| {
                        let camera = object_name(editor, k.camera);
                        let says = if k.blend > 0.0 {
                            tf("Blend to {camera} over {seconds} s", &[("camera", &camera), ("seconds", &format!("{:.2}", k.blend))])
                        } else {
                            tf("Cut to {camera}", &[("camera", &camera)])
                        };
                        SceneKey { time: k.time, says }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        TrackRef::Sound { index } => cutscene
            .and_then(|c| c.sounds.get(*index))
            .map(|t| t.keys.iter().map(|k| SceneKey { time: k.time, says: tf("Sound {sound}", &[("sound", &k.sound)]) }).collect())
            .unwrap_or_default(),
        TrackRef::Event { index } => cutscene
            .and_then(|c| c.events.get(*index))
            .map(|t| {
                t.keys
                    .iter()
                    .map(|k| {
                        let says = if k.function.is_empty() {
                            tf("Message {message}", &[("message", &k.message)])
                        } else {
                            tf("Call {function}", &[("function", &k.function)])
                        };
                        SceneKey { time: k.time, says }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        TrackRef::Active { part } => timeline
            .part(*part)
            .and_then(|p| p.active.as_ref())
            .map(|keys| keys.iter().map(|k| SceneKey { time: k.time, says: if k.on { tl("On").to_owned() } else { tl("Off").to_owned() } }).collect())
            .unwrap_or_default(),
        TrackRef::Clips { part } => timeline
            .part(*part)
            .and_then(|p| p.clips.as_ref())
            .map(|keys| {
                keys.iter()
                    .map(|k| {
                        let says = if k.state.is_empty() { tf("Clip {clip}", &[("clip", &k.clip)]) } else { tf("State {state}", &[("state", &k.state)]) };
                        SceneKey { time: k.time, says }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        TrackRef::Light { value, .. } => valued_keys(value_keys(timeline, track).unwrap_or_default(), value.label()),
        TrackRef::Post { value } => valued_keys(value_keys(timeline, track).unwrap_or_default(), value.label()),
    }
}

/// The settings of a new key at `time` on `track`: from the key before it on the track, else a
/// likely choice. `None`, with what is missing said, when there is nothing to choose.
fn new_key(editor: &mut Editor, timeline: &Timeline, track: &TrackRef, time: f32) -> Option<Value> {
    let cutscene = timeline.cutscene.clone().unwrap_or_default();
    let mut params = json!({ "track": track, "time": time });
    fn before<T: Timed + Clone>(keys: &[T], time: f32) -> Option<T> {
        keys.iter().rev().find(|k| k.time() <= time + SAME_TIME).or_else(|| keys.first()).cloned()
    }
    match track {
        TrackRef::Cuts => {
            let scene = editor.session.scene();
            let current = before(&cutscene.cuts, time).map(|c| c.camera);
            let cameras: Vec<StableId> = scene.world_matrices().into_iter().map(|(id, _)| id).filter(|id| scene.get::<Camera>(*id).is_some()).collect();
            let chosen = editor
                .selection()
                .into_iter()
                .find(|id| cameras.contains(id))
                .or_else(|| cameras.iter().copied().find(|c| Some(*c) != current))
                .or_else(|| cameras.first().copied());
            let Some(camera) = chosen else {
                editor.keyframes_view.announcement = tl("Add a camera to the scene to cut to.").to_owned();
                return None;
            };
            params["camera"] = json!(camera);
        }
        TrackRef::Sound { index } => {
            let last = cutscene.sounds.get(*index).and_then(|t| before(&t.keys, time)).map(|k| k.sound);
            let Some(sound) = last.or_else(|| editor.project.sound_files().into_iter().next()) else {
                editor.keyframes_view.announcement = tl("Add a sound file to the project first.").to_owned();
                return None;
            };
            params["sound"] = json!(sound);
        }
        TrackRef::Event { index } => match cutscene.events.get(*index).and_then(|t| before(&t.keys, time)) {
            Some(key) if key.function.is_empty() => {
                params["message"] = json!(key.message);
                params["target"] = json!(key.target);
            }
            Some(key) => {
                params["function"] = json!(key.function);
                params["target"] = json!(key.target);
            }
            None => params["message"] = json!("cue"),
        },
        TrackRef::Active { part } => {
            let on = timeline.part(*part).and_then(|p| p.active_at(time)).unwrap_or(true);
            params["on"] = json!(!on);
        }
        TrackRef::Clips { part } => {
            let last = timeline.part(*part).and_then(|p| p.clips.as_deref()).and_then(|keys| before(keys, time));
            match last {
                Some(key) if key.state.is_empty() => params["clip"] = json!(key.clip),
                Some(key) => params["state"] = json!(key.state),
                None => {
                    let Some(clip) = clips_of(editor, *part).0.into_iter().next() else {
                        editor.keyframes_view.announcement = tl("This object has no animation clips to play.").to_owned();
                        return None;
                    };
                    params["clip"] = json!(clip);
                }
            }
        }
        // What the track has there, else the light's own value, else the picture as drawn.
        TrackRef::Light { part, value } => {
            let keyed = value_keys(timeline, track).and_then(|keys| bayleaf_engine::scene::timeline::value_at(keys, time));
            let scene = editor.session.scene();
            let own = bayleaf_engine::scene::timeline::light_component(scene, *part).and_then(|light| {
                let field = value.field(light)?;
                scene.component(*part, light).ok()?.get(field).cloned()
            });
            let Some(current) = keyed.or(own) else {
                editor.keyframes_view.announcement = tl("This light has no such value to key.").to_owned();
                return None;
            };
            params["value"] = current;
        }
        TrackRef::Post { value } => {
            let keyed = value_keys(timeline, track).and_then(|keys| bayleaf_engine::scene::timeline::value_at(keys, time));
            params["value"] = keyed.unwrap_or_else(|| json!(value.neutral()));
        }
    }
    Some(params)
}

/// The clips and the animation states object `id` has, as `animation.get` reads them.
fn clips_of(editor: &mut Editor, id: StableId) -> (Vec<String>, Vec<String>) {
    let Ok(read) = editor.registry.execute(&mut editor.session, "animation.get", &json!({ "id": id })) else { return (Vec::new(), Vec::new()) };
    let names = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str().or(c.as_str()).map(str::to_owned)).collect()).unwrap_or_default();
    (names(&read["clips"]), names(&read["states"]))
}

/// Places a key at `time` on `track`, chosen as [`new_key`] says.
fn add_key(editor: &mut Editor, doc: &TimelineDoc, track: &TrackRef, time: f32, asks: &mut Vec<Ask>) {
    if let Some(params) = new_key(editor, &doc.timeline, track, time) {
        asks.push(Ask::Run("cutscene.key.set", params));
        editor.keyframes_view.scene_key = Some((track.clone(), time));
        editor.keyframes_view.announcement = tf("Key placed at {time} seconds", &[("time", &format!("{time:.2}"))]);
    }
}

/// The name of a scene track's row, on the left.
pub(super) fn name_row(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    (track, label): (&TrackRef, &str),
    rect: Rect,
    rows: &[Row],
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let keys = keys_of(editor, &doc.timeline, track);
    let id = ui.scope_id().with(("cutscene track", format!("{track:?}")));
    let response = ui.interact(rect, id, Sense::click());
    let in_use = editor.keyframes_view.scene_key.as_ref().is_some_and(|(k, _)| k == track);
    let name = tf("{track}, {count}", &[("track", label), ("count", &tn(keys.len() as u64, "1 key", "{n} keys"))]);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, in_use, &name));
    if editor.keyframes_view.scene_focus == Some(SceneFocus::Row(track.clone())) {
        response.request_focus();
        editor.keyframes_view.scene_focus = None;
    }
    if response.clicked() {
        response.request_focus();
    }
    if response.has_focus() {
        editor.keyframes_view.focused = true;
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let (place, right, up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::K),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if place {
            add_key(editor, doc, track, doc.playhead, asks);
        }
        if right && let Some(key) = keys.iter().find(|k| k.time >= doc.playhead - SAME_TIME).or(keys.first()) {
            editor.keyframes_view.scene_focus = Some(SceneFocus::Key(track.clone(), key.time));
            editor.keyframes_view.scene_key = Some((track.clone(), key.time));
            asks.push(Ask::Seek(key.time));
        }
        let order = scene_tracks(rows);
        let at = order.iter().position(|o| o == track).unwrap_or(0);
        let next = if up {
            at.checked_sub(1)
        } else if down {
            Some(at + 1)
        } else {
            None
        };
        if let Some(other) = next.and_then(|n| order.get(n)) {
            editor.keyframes_view.scene_focus = Some(SceneFocus::Row(other.clone()));
        }
    }
    let painter = ui.painter();
    if in_use || response.has_focus() {
        painter.rect_filled(rect, theme::RADIUS, t.surface_active);
    }
    let text_rect = rect.with_min_x(rect.left() + 12.0);
    ui.painter_at(text_rect).text(pos2(text_rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), t.text);
    if response.has_focus() {
        painter.rect_stroke(rect, theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    }
    response.context_menu(|ui| {
        if ui.button(tl("Add Key at Playhead")).clicked() {
            add_key(editor, doc, track, doc.playhead, asks);
            ui.close();
        }
        if *track != TrackRef::Cuts && ui.button(tl("Remove Track")).clicked() {
            asks.push(Ask::Run("cutscene.track.remove", json!({ "track": track })));
            editor.keyframes_view.scene_key = None;
            ui.close();
        }
    });
}

/// Where a key on `track` is drawn: a shape per kind of track.
fn draw_key(painter: &egui::Painter, center: egui::Pos2, track: &TrackRef, (selected, hot): (bool, bool), t: &theme::Tokens) {
    let r = KEY / 2.0;
    let fill = if selected { t.accent } else { t.text };
    let stroke = egui::Stroke::new(1.0, t.panel);
    match track {
        // A cut: a tall bar, like a splice.
        TrackRef::Cuts => {
            painter.rect(Rect::from_center_size(center, vec2(KEY * 0.5, KEY + 2.0)), 1.0, fill, stroke, egui::StrokeKind::Inside);
        }
        TrackRef::Sound { .. } => {
            painter.circle(center, r - 0.5, fill, stroke);
        }
        // An event: a flag pointing on.
        TrackRef::Event { .. } => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(center.x - r, center.y - r), pos2(center.x + r, center.y), pos2(center.x - r, center.y + r)],
                fill,
                stroke,
            ));
        }
        // A light's or the picture's value: a square.
        TrackRef::Light { .. } | TrackRef::Post { .. } => {
            painter.rect(Rect::from_center_size(center, vec2(KEY - 1.0, KEY - 1.0)), 1.0, fill, stroke, egui::StrokeKind::Inside);
        }
        TrackRef::Active { .. } | TrackRef::Clips { .. } => {
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(center.x, center.y - r), pos2(center.x + r, center.y), pos2(center.x, center.y + r), pos2(center.x - r, center.y)],
                fill,
                stroke,
            ));
        }
    }
    if selected || hot {
        painter.circle_stroke(center, r + 3.0, egui::Stroke::new(if hot { 2.0 } else { 1.5 }, t.focus));
    }
}

/// A scene track's lane: its keys, which a click picks, a drag moves and a double-click on the
/// lane places.
pub(super) fn lane_row(
    editor: &mut Editor,
    ui: &mut egui::Ui,
    doc: &TimelineDoc,
    (track, label): (&TrackRef, &str),
    lane: Rect,
    axis: &Axis,
    asks: &mut Vec<Ask>,
) {
    let t = theme::tokens(ui);
    let keys = keys_of(editor, &doc.timeline, track);
    let lane_id = ui.scope_id().with(("cutscene lane", format!("{track:?}")));
    let lane_response = ui.interact(lane, lane_id, Sense::CLICK);
    lane_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, tf("Keys of {track}", &[("track", label)])));
    let frame = 1.0 / doc.timeline.frame_rate.max(1) as f32;
    let snap = |time: f32, free: bool| if free { time } else { ((time / frame).round() * frame).clamp(0.0, doc.timeline.length) };
    if lane_response.double_clicked()
        && let Some(at) = lane_response.interact_pointer_pos()
    {
        let free = ui.input(|i| i.modifiers.shift);
        add_key(editor, doc, track, snap(axis.time_of(at.x), free), asks);
    }
    let painter = ui.painter_at(lane);
    painter.hline(lane.x_range(), lane.center().y, egui::Stroke::new(1.0, t.divider));
    for (index, key) in keys.iter().enumerate() {
        let is_selected = editor.keyframes_view.scene_key.as_ref().is_some_and(|(k, time)| k == track && (time - key.time).abs() <= SAME_TIME);
        let dragged = if is_selected { editor.keyframes_view.scene_drag.unwrap_or(0.0) } else { 0.0 };
        let shown = (key.time + dragged).clamp(0.0, doc.timeline.length);
        let center = pos2(axis.x_of(shown), lane.center().y);
        if !axis.shows(center.x) {
            continue;
        }
        let rect = Rect::from_center_size(center, vec2(KEY + 4.0, ROW_HEIGHT - 4.0));
        let id = ui.scope_id().with(("cutscene key", format!("{track:?}"), index));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let name = tf("{key} at {time} seconds", &[("key", &key.says), ("time", &format!("{:.2}", key.time))]);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_selected, &name));
        let response = response.on_hover_text(&name);
        if editor.keyframes_view.scene_focus == Some(SceneFocus::Key(track.clone(), key.time)) {
            response.request_focus();
            editor.keyframes_view.scene_focus = None;
        }
        if response.clicked() {
            response.request_focus();
            editor.keyframes_view.scene_key = Some((track.clone(), key.time));
            editor.keyframes_view.selected.clear();
            asks.push(Ask::Seek(key.time));
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            editor.keyframes_view.scene_key = Some((track.clone(), key.time));
            editor.keyframes_view.scene_drag = Some(0.0);
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(by) = editor.keyframes_view.scene_drag
        {
            editor.keyframes_view.scene_drag = Some(by + response.drag_delta().x / axis.per_second);
        }
        if response.drag_stopped()
            && let Some(by) = editor.keyframes_view.scene_drag.take()
        {
            let to = snap(key.time + by, ui.input(|i| i.modifiers.shift));
            if (to - key.time).abs() > SAME_TIME {
                asks.push(Ask::Run("cutscene.key.move", json!({ "track": track, "time": key.time, "to": to })));
                editor.keyframes_view.scene_key = Some((track.clone(), to));
            }
        }
        if response.has_focus() {
            editor.keyframes_view.focused = true;
            editor.keyframes_view.on_key = true;
            key_keys(editor, ui, &response, doc, track, (&keys, index), asks);
        }
        draw_key(ui.painter(), center, track, (is_selected, response.has_focus() || response.hovered()), t);
    }
}

/// The keys a focused scene key answers.
fn key_keys(
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    doc: &TimelineDoc,
    track: &TrackRef,
    (keys, index): (&[SceneKey], usize),
    asks: &mut Vec<Ask>,
) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() })
    });
    let Some(key) = keys.get(index) else { return };
    let (left, right, alt, shift, delete, escape) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
            i.modifiers.alt,
            i.modifiers.shift,
            i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if (left || right) && alt {
        let by = if shift { FINE } else { NUDGE } * if left { -1.0 } else { 1.0 };
        let to = (key.time + by).clamp(0.0, doc.timeline.length);
        asks.push(Ask::Run("cutscene.key.move", json!({ "track": track, "time": key.time, "to": to })));
        editor.keyframes_view.scene_key = Some((track.clone(), to));
        editor.keyframes_view.scene_focus = Some(SceneFocus::Key(track.clone(), to));
        editor.keyframes_view.announcement = tf("Key moved to {time} seconds", &[("time", &format!("{to:.2}"))]);
    } else if left || right {
        let next = if left { index.checked_sub(1) } else { Some(index + 1) };
        if let Some(time) = next.and_then(|n| keys.get(n)).map(|k| k.time) {
            editor.keyframes_view.scene_focus = Some(SceneFocus::Key(track.clone(), time));
            editor.keyframes_view.scene_key = Some((track.clone(), time));
            editor.keyframes_view.follow = true;
            asks.push(Ask::Seek(time));
        }
    }
    if delete {
        asks.push(Ask::Run("cutscene.key.remove", json!({ "track": track, "time": key.time })));
        editor.keyframes_view.scene_key = None;
        editor.keyframes_view.scene_focus = Some(SceneFocus::Row(track.clone()));
        editor.keyframes_view.announcement = tl("Key deleted").to_owned();
    }
    if escape {
        editor.keyframes_view.scene_focus = Some(SceneFocus::Row(track.clone()));
    }
}

/// The key of `keys` at `time`.
fn key_at<T: Timed>(keys: &[T], time: f32) -> Option<&T> {
    bayleaf_engine::scene::timeline::index_at(keys, time).and_then(|i| keys.get(i))
}

/// The selected scene key's settings. Returns whether one is selected.
pub(super) fn key_settings(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) -> bool {
    let Some((track, time)) = editor.keyframes_view.scene_key.clone() else { return false };
    let Some(key) = keys_of(editor, &doc.timeline, &track).into_iter().find(|k| (k.time - time).abs() <= SAME_TIME) else { return false };
    let t = theme::tokens(ui);
    let gesture = editor.gesture;
    let mut ended = false;
    let label = label_of(editor, &doc.timeline, &track);
    ui.label(egui::RichText::new(tf("Key of {track}", &[("track", &label)])).strong());
    ui.label(egui::RichText::new(&key.says).color(t.text_muted));
    let set = |asks: &mut Vec<Ask>, extra: Value, what: &str| {
        let mut params = json!({ "track": track, "time": key.time });
        if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
            params.extend(extra.clone());
        }
        asks.push(Ask::Merged("cutscene.key.set", params, format!("cutscene {what} {gesture}")));
    };
    crate::value_editor::row(ui, t, "Time", |ui, label, width| {
        let mut moved = key.time;
        let drag = ui
            .add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut moved).range(0.0..=doc.timeline.length).speed(0.01).suffix(" s").max_decimals(3))
            .labelled_by(label);
        if drag.changed() && (moved - key.time).abs() > SAME_TIME {
            asks.push(Ask::Merged("cutscene.key.move", json!({ "track": track, "time": key.time, "to": moved }), format!("cutscene time {gesture}")));
            editor.keyframes_view.scene_key = Some((track.clone(), moved));
        }
        ended |= drag.drag_stopped() || drag.lost_focus();
    });
    let cutscene = doc.timeline.cutscene.clone().unwrap_or_default();
    match &track {
        TrackRef::Cuts => {
            let Some(cut) = key_at(&cutscene.cuts, time) else { return true };
            let scene = editor.session.scene();
            let cameras: Vec<(StableId, String)> = scene
                .world_matrices()
                .into_iter()
                .map(|(id, _)| id)
                .filter(|id| scene.get::<Camera>(*id).is_some())
                .map(|id| (id, scene.name(id).unwrap_or("Camera").to_owned()))
                .collect();
            let current = object_name(editor, cut.camera);
            crate::value_editor::row(ui, t, "Camera", |ui, label, width| {
                let combo = craft_ui::ComboBox::from_id_salt("cutscene cut camera").width(width).selected_text(&current).show_ui(ui, |ui| {
                    for (id, name) in &cameras {
                        if ui.selectable_label(*id == cut.camera, name).clicked() {
                            set(asks, json!({ "camera": id }), "camera");
                        }
                    }
                });
                combo.response.labelled_by(label);
            });
            crate::value_editor::row(ui, t, "Blend", |ui, label, width| {
                let mut blend = cut.blend;
                let drag = ui
                    .add_sized(
                        [width, ROW_HEIGHT - 4.0],
                        egui::DragValue::new(&mut blend).range(0.0..=bayleaf_engine::scene::timeline::MAX_BLEND).speed(0.01).suffix(" s"),
                    )
                    .labelled_by(label)
                    .on_hover_text(tl("Seconds the picture takes to go over from the camera before; 0 cuts at once"));
                if drag.changed() {
                    set(asks, json!({ "blend": blend }), "blend");
                }
                ended |= drag.drag_stopped() || drag.lost_focus();
            });
        }
        TrackRef::Sound { index } => {
            let Some(sound) = cutscene.sounds.get(*index).and_then(|tr| key_at(&tr.keys, time)) else { return true };
            let files = editor.project.sound_files();
            crate::value_editor::row(ui, t, "Sound", |ui, label, width| {
                let fits = |p: &str| bayleaf_engine::scene::components::SOUND_EXTENSIONS.iter().any(|e| p.to_ascii_lowercase().ends_with(&format!(".{e}")));
                let (response, picked) = crate::value_editor::file_combo(ui, "cutscene sound", &sound.sound, &files, fits, width);
                response.labelled_by(label);
                if let Some(path) = picked.filter(|p| !p.is_empty()) {
                    set(asks, json!({ "sound": path }), "sound");
                }
            });
            crate::value_editor::row(ui, t, "Volume", |ui, label, width| {
                let mut volume = sound.volume;
                let drag = ui
                    .add_sized(
                        [width, ROW_HEIGHT - 4.0],
                        egui::DragValue::new(&mut volume).range(0.0..=bayleaf_engine::scene::timeline::MAX_VOLUME).speed(0.01),
                    )
                    .labelled_by(label);
                if drag.changed() {
                    set(asks, json!({ "volume": volume }), "volume");
                }
                ended |= drag.drag_stopped() || drag.lost_focus();
            });
            if let Some(sounds) = cutscene.sounds.get(*index) {
                ended |= sound_place(editor, ui, &track, sounds, asks);
            }
        }
        TrackRef::Event { index } => {
            let Some(event) = cutscene.events.get(*index).and_then(|tr| key_at(&tr.keys, time)).cloned() else { return true };
            let calls = !event.function.is_empty();
            crate::value_editor::row(ui, t, "Sends", |ui, label, width| {
                let shown = if calls { tl("A Function Call") } else { tl("A Message") };
                let combo = craft_ui::ComboBox::from_id_salt("cutscene event kind").width(width).selected_text(shown).show_ui(ui, |ui| {
                    if ui.selectable_label(!calls, tl("A Message")).clicked() && calls {
                        set(asks, json!({ "message": event.function }), "kind");
                    }
                    if ui.selectable_label(calls, tl("A Function Call")).clicked() && !calls {
                        set(asks, json!({ "function": event.message }), "kind");
                    }
                });
                combo.response.labelled_by(label);
            });
            let (field, current) = if calls { ("Function", event.function.clone()) } else { ("Message", event.message.clone()) };
            crate::value_editor::row(ui, t, field, |ui, label, width| {
                let id = ui.scope_id().with(("cutscene event name", key.time.to_bits()));
                let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.clone());
                let edit = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::TextEdit::singleline(&mut text)).labelled_by(label);
                if edit.changed() {
                    ui.data_mut(|d| d.insert_temp(id, text.clone()));
                }
                if edit.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(id));
                    if text != current && !text.trim().is_empty() {
                        let name = if calls { "function" } else { "message" };
                        set(asks, json!({ name: text }), name);
                        ended = true;
                    }
                }
            });
            let scene = editor.session.scene();
            let objects: Vec<(StableId, String)> =
                scene.world_matrices().into_iter().map(|(id, _)| (id, scene.name(id).unwrap_or("Object").to_owned())).collect();
            let shown = event.target.map_or_else(|| tl("Every Object").to_owned(), |id| object_name(editor, id));
            crate::value_editor::row(ui, t, "To", |ui, label, width| {
                let combo = craft_ui::ComboBox::from_id_salt("cutscene event target").width(width).selected_text(&shown).show_ui(ui, |ui| {
                    if ui.selectable_label(event.target.is_none(), tl("Every Object")).clicked() {
                        set(asks, json!({ "target": null }), "target");
                    }
                    for (id, name) in &objects {
                        if ui.selectable_label(event.target == Some(*id), name).clicked() {
                            set(asks, json!({ "target": id }), "target");
                        }
                    }
                });
                combo.response.labelled_by(label);
            });
            crate::value_editor::row(ui, t, "Value", |ui, label, width| {
                let mut value = event.value;
                let drag = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut value).speed(0.1)).labelled_by(label);
                if drag.changed() && value.is_finite() {
                    set(asks, json!({ "value": value }), "value");
                }
                ended |= drag.drag_stopped() || drag.lost_focus();
            });
        }
        TrackRef::Active { part } => {
            let on = doc.timeline.part(*part).and_then(|p| p.active.as_deref()).and_then(|keys| key_at(keys, time)).is_some_and(|k| k.on);
            let mut shown = on;
            if ui.checkbox(&mut shown, tl("Shown from this key")).changed() {
                set(asks, json!({ "on": shown }), "on");
                ended = true;
            }
        }
        TrackRef::Clips { part } => {
            let Some(clip) = doc.timeline.part(*part).and_then(|p| p.clips.as_deref()).and_then(|keys| key_at(keys, time)).cloned() else {
                return true;
            };
            let (clips, states) = clips_of(editor, *part);
            let current = if clip.state.is_empty() { tf("Clip {clip}", &[("clip", &clip.clip)]) } else { tf("State {state}", &[("state", &clip.state)]) };
            crate::value_editor::row(ui, t, "Plays", |ui, label, width| {
                let combo = craft_ui::ComboBox::from_id_salt("cutscene clip").width(width).selected_text(&current).show_ui(ui, |ui| {
                    for name in &clips {
                        if ui.selectable_label(clip.state.is_empty() && clip.clip == *name, tf("Clip {clip}", &[("clip", name)])).clicked() {
                            set(asks, json!({ "clip": name }), "clip");
                        }
                    }
                    for name in &states {
                        if ui.selectable_label(clip.state == *name, tf("State {state}", &[("state", name)])).clicked() {
                            set(asks, json!({ "state": name }), "clip");
                        }
                    }
                    if clips.is_empty() && states.is_empty() {
                        ui.label(tl("This object has no animation clips to play."));
                    }
                });
                combo.response.labelled_by(label);
            });
            crate::value_editor::row(ui, t, "Fade", |ui, label, width| {
                let mut fade = clip.fade;
                let drag =
                    ui.add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut fade).range(0.0..=60.0).speed(0.01).suffix(" s")).labelled_by(label);
                if drag.changed() {
                    set(asks, json!({ "fade": fade }), "fade");
                }
                ended |= drag.drag_stopped() || drag.lost_focus();
            });
            if clip.state.is_empty() {
                let mut looping = clip.looping;
                if ui.checkbox(&mut looping, tl("Loops")).changed() {
                    set(asks, json!({ "looping": looping }), "looping");
                    ended = true;
                }
            }
        }
        TrackRef::Light { value: which, .. } => {
            let Some(keyed) = value_keys(&doc.timeline, &track).and_then(|keys| key_at(keys, time)).cloned() else { return true };
            let range = if *which == LightValue::Color { None } else { Some((0.0, 1.0e6)) };
            ended |= value_rows(ui, t, (tl(which.label()), range), &keyed, &mut |extra, what| set(asks, extra, what));
        }
        TrackRef::Post { value: which } => {
            let Some(keyed) = value_keys(&doc.timeline, &track).and_then(|keys| key_at(keys, time)).cloned() else { return true };
            ended |= value_rows(ui, t, (tl(which.label()), Some(which.range())), &keyed, &mut |extra, what| set(asks, extra, what));
        }
    }
    if ui.button(tl("Delete Key")).clicked() {
        asks.push(Ask::Run("cutscene.key.remove", json!({ "track": track, "time": key.time })));
        editor.keyframes_view.scene_key = None;
        editor.keyframes_view.announcement = tl("Key deleted").to_owned();
    }
    if ended {
        editor.gesture += 1;
    }
    true
}

/// Where a sound track's sounds are heard from: Everywhere, or an object's place and how far
/// away. Returns whether an edit was finished.
fn sound_place(editor: &Editor, ui: &mut egui::Ui, track: &TrackRef, sounds: &bayleaf_engine::scene::timeline::SoundTrack, asks: &mut Vec<Ask>) -> bool {
    let t = theme::tokens(ui);
    let gesture = editor.gesture;
    let mut ended = false;
    let scene = editor.session.scene();
    let objects: Vec<(StableId, String)> = scene.world_matrices().into_iter().map(|(id, _)| (id, scene.name(id).unwrap_or("Object").to_owned())).collect();
    let shown = sounds.at.map_or_else(|| tl("Everywhere").to_owned(), |at| object_name(editor, at.object));
    crate::value_editor::row(ui, t, "Heard From", |ui, label, width| {
        let combo = craft_ui::ComboBox::from_id_salt("cutscene sound place").width(width).selected_text(&shown).show_ui(ui, |ui| {
            if ui.selectable_label(sounds.at.is_none(), tl("Everywhere")).clicked() {
                asks.push(Ask::Run("cutscene.track.set", json!({ "track": track, "at": null })));
            }
            for (id, name) in &objects {
                if ui.selectable_label(sounds.at.is_some_and(|a| a.object == *id), name).clicked() {
                    asks.push(Ask::Run("cutscene.track.set", json!({ "track": track, "at": id })));
                }
            }
        });
        combo
            .response
            .labelled_by(label)
            .on_hover_text(tl("The track's sounds play from this object's place in the world and follow it; Everywhere, the same on both sides"));
    });
    if let Some(at) = sounds.at {
        crate::value_editor::row(ui, t, "Range", |ui, label, width| {
            let mut range = at.range;
            let drag = ui
                .add_sized(
                    [width, ROW_HEIGHT - 4.0],
                    egui::DragValue::new(&mut range).range(0.01..=bayleaf_engine::scene::timeline::MAX_SOUND_RANGE).speed(0.1),
                )
                .labelled_by(label)
                .on_hover_text(tl("How far away, in world units, the track's sounds are heard"));
            if drag.changed() {
                asks.push(Ask::Merged("cutscene.track.set", json!({ "track": track, "range": range }), format!("cutscene range {gesture}")));
            }
            ended |= drag.drag_stopped() || drag.lost_focus();
        });
    }
    ended
}

/// A light's or the picture's key: its value (a number within `range`, or a colour without one)
/// and how it eases to the next. `set` sends a change. Returns whether an edit was finished.
fn value_rows(
    ui: &mut egui::Ui,
    t: &theme::Tokens,
    (label, range): (&str, Option<(f32, f32)>),
    key: &bayleaf_engine::scene::timeline::Key,
    set: &mut dyn FnMut(Value, &str),
) -> bool {
    let mut ended = false;
    crate::value_editor::row(ui, t, label, |ui, label, width| match range {
        Some((low, high)) => {
            let mut amount = key.value.as_f64().unwrap_or_default() as f32;
            let drag = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut amount).range(low..=high).speed(0.01)).labelled_by(label);
            if drag.changed() {
                set(json!({ "value": amount }), "value");
            }
            ended |= drag.drag_stopped() || drag.lost_focus();
        }
        None => {
            let numbers: Vec<f32> = key.value.as_array().map(|c| c.iter().map(|v| v.as_f64().unwrap_or_default() as f32).collect()).unwrap_or_default();
            let mut rgb = [numbers.first().copied().unwrap_or(1.0), numbers.get(1).copied().unwrap_or(1.0), numbers.get(2).copied().unwrap_or(1.0)];
            let response = egui::color_picker::color_edit_button_rgb(ui, &mut rgb).labelled_by(label);
            if response.changed() {
                set(json!({ "value": rgb.map(|c| c.clamp(0.0, 1.0)) }), "value");
            }
            ended |= response.drag_stopped() || response.lost_focus();
        }
    });
    crate::value_editor::row(ui, t, "Eases", |ui, label, width| {
        let combo = craft_ui::ComboBox::from_id_salt("cutscene value ease").width(width).selected_text(tl(key.ease.label())).show_ui(ui, |ui| {
            for ease in Ease::ALL.into_iter().filter(|e| *e != Ease::Curve || key.ease == Ease::Curve) {
                if ui.selectable_label(key.ease == ease, tl(ease.label())).clicked() {
                    set(json!({ "ease": ease }), "ease");
                }
            }
        });
        combo.response.labelled_by(label);
    });
    ended
}

/// Bind Selected Objects, and Add Cutscene Track.
pub(super) fn tools(editor: &mut Editor, ui: &mut egui::Ui, doc: &TimelineDoc, asks: &mut Vec<Ask>) {
    let t = theme::tokens(ui);
    let selection = editor.selection();
    let unbound: Vec<StableId> = selection.iter().copied().filter(|id| doc.timeline.part(*id).is_none()).collect();
    let bind = ui
        .add_enabled(!unbound.is_empty(), egui::Button::new(tl("Bind Selected Objects")))
        .on_hover_text(tl("Make the objects selected in the scene parts of the cutscene, to give them tracks"))
        .on_disabled_hover_text(tl("Select objects in the scene that are not parts yet"));
    if bind.clicked() {
        for part in &unbound {
            asks.push(Ask::Run("timeline.part.add", json!({ "part": part })));
        }
        editor.keyframes_view.announcement = tf("{count} bound", &[("count", &tn(unbound.len() as u64, "1 object", "{n} objects"))]);
    }
    ui.menu_button(tl("Add Cutscene Track"), |ui| {
        if ui.button(tl("Sound Track")).clicked() {
            asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "sound", "name": tl("Sound") })));
            ui.close();
        }
        if ui.button(tl("Event Track")).clicked() {
            asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "event", "name": tl("Events") })));
            ui.close();
        }
        let cutscene = doc.timeline.cutscene.clone().unwrap_or_default();
        let free: Vec<PostValue> = PostValue::ALL.into_iter().filter(|v| cutscene.post_track(*v).is_none()).collect();
        if !free.is_empty() {
            ui.menu_button(tl("Post-processing Track"), |ui| {
                for value in free {
                    if ui.button(tl(value.label())).clicked() {
                        asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "post", "value": value })));
                        ui.close();
                    }
                }
            });
        }
        let mut any = false;
        for id in &selection {
            let name = object_name(editor, *id);
            let part = doc.timeline.part(*id);
            let light = bayleaf_engine::scene::timeline::light_component(editor.session.scene(), *id);
            let values: Vec<LightValue> =
                LightValue::ALL.into_iter().filter(|v| light.is_some_and(|l| v.field(l).is_some()) && part.is_none_or(|p| p.light(*v).is_none())).collect();
            if !values.is_empty() {
                any = true;
                ui.menu_button(tf("Light Track for {object}", &[("object", &name)]), |ui| {
                    for value in values {
                        if ui.button(tl(value.label())).clicked() {
                            asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "light", "part": id, "value": value })));
                            ui.close();
                        }
                    }
                });
            }
            if part.is_none_or(|p| p.active.is_none()) {
                any = true;
                if ui.button(tf("On/Off Track for {object}", &[("object", &name)])).clicked() {
                    asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "active", "part": id })));
                    ui.close();
                }
            }
            if part.is_none_or(|p| p.clips.is_none()) {
                any = true;
                if ui.button(tf("Clip Track for {object}", &[("object", &name)])).clicked() {
                    asks.push(Ask::Run("cutscene.track.add", json!({ "kind": "clips", "part": id })));
                    ui.close();
                }
            }
        }
        if !any {
            ui.label(egui::RichText::new(tl("Select an object in the scene to give it an On/Off, a clip or a light track")).color(t.text_muted));
        }
    });
}

/// Makes a cutscene for the open scene, beside its file, and opens it.
pub(crate) fn new_cutscene(editor: &mut Editor) {
    let Some(scene) = editor.session.scene_path().map(std::path::Path::to_path_buf) else {
        editor.keyframes_view.announcement = tl("Save the scene first: a cutscene is kept beside it.").to_owned();
        return;
    };
    let folder = scene.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let stem = scene.file_stem().map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
    let extension = bayleaf_engine::scene::timeline::EXTENSION;
    let mut path = folder.join(format!("{stem} Cutscene.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} Cutscene {n}.{extension}"));
        n += 1;
    }
    if editor.dispatch("timeline.new", &json!({ "cutscene": true, "path": path }), None).is_some() {
        editor.keyframes_view = super::KeyframesView { show_pose: true, ..super::KeyframesView::default() };
        editor.project.rescan_soon();
    }
}

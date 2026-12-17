//! The profiler: while it records, each play step's time by part (scripts, each script, physics,
//! streaming, sound, particles) and, from the views, the time to gather and draw the frame, the
//! GPU's own time where the device measures it, and what was drawn. It keeps the last few thousand frames; `profile.*` commands read them.
//!
//! The Frame Readout watches too, recording or not: while it shows, the frames the Game view drew
//! in the last half second are kept for it (`profile.readout`); while it is hidden nothing is.

use std::collections::VecDeque;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Frames kept, the oldest dropped first.
pub const MAX_FRAMES: usize = 3000;
/// Seconds of shown frames the Frame Readout averages.
pub const READOUT_SPAN: f64 = 0.5;

/// What one frame took, in milliseconds, and what it drew.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameProfile {
    /// Play time at the frame's end, seconds.
    pub time: f64,
    /// The whole play step.
    pub step: f32,
    pub scripts: f32,
    /// Each script's time, by its name, slowest first.
    pub by_script: Vec<(String, f32)>,
    pub physics: f32,
    pub streaming: f32,
    pub sound: f32,
    pub particles: f32,
    /// Gathering the frame from the scene (the view's own work), when a view drew it.
    pub extract: Option<f32>,
    /// Recording and sending the drawing to the GPU.
    pub draw: Option<f32>,
    /// The GPU's own time for the newest frame it measured (a frame or two behind), where the
    /// device can measure it.
    pub gpu: Option<f32>,
    pub draw_calls: u32,
    pub triangles: u64,
    /// Bytes of meshes and of images on the GPU.
    pub mesh_bytes: u64,
    pub image_bytes: u64,
    /// Shapes in view left out as hidden behind others (Hide Covered Shapes).
    pub hidden: u32,
    /// Blended particle emitters on the GPU drawn unsorted, having room for more particles than
    /// are sorted back to front.
    pub unsorted: u32,
}

/// A part of the play step the profiler times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Scripts,
    Physics,
    Streaming,
    Sound,
    Particles,
}

/// What the renderer drew in a frame, as a view reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawnStats {
    pub extract: Duration,
    pub draw: Duration,
    pub draw_calls: u32,
    pub triangles: u64,
    pub mesh_bytes: u64,
    pub image_bytes: u64,
    /// Shapes in view left out as hidden behind others.
    pub hidden: u32,
    /// Blended particle emitters drawn unsorted.
    pub unsorted: u32,
    /// The GPU's time in milliseconds, see [`FrameProfile::gpu`].
    pub gpu: Option<f32>,
    /// Whether the view's device measures GPU time at all.
    pub gpu_timed: bool,
}

#[derive(Default)]
pub struct Profiler {
    recording: bool,
    /// Whether the views' devices measure GPU time; unknown until a view has drawn.
    gpu_timed: Option<bool>,
    frames: VecDeque<FrameProfile>,
    current: FrameProfile,
    /// The Frame Readout shows: parts are timed and shown frames kept, recording or not.
    watching: bool,
    /// The play steps since the Game view last drew, added up, while watching.
    stepped: FrameProfile,
    /// The frames the Game view drew in the last [`READOUT_SPAN`] (wall seconds), while watching.
    shown: VecDeque<Shown>,
}

/// A frame the Game view drew: when (wall seconds), how long since the one before, and what it took.
#[derive(Clone, Debug)]
struct Shown {
    at: f64,
    interval: Option<f32>,
    profile: FrameProfile,
}

/// What the Frame Readout shows: the frames the Game view drew in the last half second, averaged,
/// with the slowest frame beside them. Times in milliseconds; `None` where there is nothing to
/// tell (fewer than two frames, or no GPU timing on this device).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readout {
    /// Frames drawn in the span.
    pub frames: usize,
    pub fps: Option<f32>,
    pub frame_ms: Option<f32>,
    pub slowest_ms: Option<f32>,
    pub draw_calls: u32,
    pub triangles: u64,
    pub gpu_ms: Option<f32>,
    pub scripts_ms: f32,
    pub physics_ms: f32,
    pub sound_ms: f32,
    pub mesh_bytes: u64,
    pub image_bytes: u64,
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

impl Profiler {
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Whether GPU time is measured: unknown until a view has drawn while recording.
    pub fn gpu_timed(&self) -> Option<bool> {
        self.gpu_timed
    }

    /// Whether the Frame Readout shows (and so what it needs is gathered).
    pub fn is_watching(&self) -> bool {
        self.watching
    }

    /// Shows or hides the Frame Readout; shown afresh, it starts from no frames.
    pub fn set_watching(&mut self, on: bool) {
        if on != self.watching {
            self.shown.clear();
            self.stepped = FrameProfile::default();
            if !self.recording {
                self.current = FrameProfile::default();
            }
        }
        self.watching = on;
    }

    /// Whether play steps are timed: while recording or watching.
    fn gathering(&self) -> bool {
        self.recording || self.watching
    }

    /// Adds `took` to a part of the step being timed.
    pub fn add(&mut self, part: Part, took: Duration) {
        if !self.gathering() {
            return;
        }
        let slot = match part {
            Part::Scripts => &mut self.current.scripts,
            Part::Physics => &mut self.current.physics,
            Part::Streaming => &mut self.current.streaming,
            Part::Sound => &mut self.current.sound,
            Part::Particles => &mut self.current.particles,
        };
        *slot += ms(took);
    }

    /// Adds each script's time this step.
    pub fn add_scripts(&mut self, timings: Vec<(String, Duration)>) {
        if !self.gathering() {
            return;
        }
        for (name, took) in timings {
            match self.current.by_script.iter_mut().find(|(n, _)| *n == name) {
                Some((_, total)) => *total += ms(took),
                None => self.current.by_script.push((name, ms(took))),
            }
        }
    }

    /// Ends the frame's step: it took `took` in all, at play time `time`.
    pub fn end_step(&mut self, time: f64, took: Duration) {
        if !self.gathering() {
            return;
        }
        let mut frame = std::mem::take(&mut self.current);
        frame.time = time;
        frame.step = ms(took);
        frame.by_script.sort_by(|a, b| b.1.total_cmp(&a.1));
        if self.watching {
            let s = &mut self.stepped;
            s.step += frame.step;
            s.scripts += frame.scripts;
            s.physics += frame.physics;
            s.sound += frame.sound;
        }
        if !self.recording {
            return;
        }
        if self.frames.len() >= MAX_FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// What a view drew for the latest frame.
    pub fn add_drawn(&mut self, stats: DrawnStats) {
        if !self.recording {
            return;
        }
        self.gpu_timed = Some(self.gpu_timed.unwrap_or(false) || stats.gpu_timed);
        if let Some(frame) = self.frames.back_mut() {
            if let Some(gpu) = stats.gpu {
                frame.gpu = Some(frame.gpu.unwrap_or(0.0) + gpu);
            }
            frame.extract = Some(frame.extract.unwrap_or(0.0) + ms(stats.extract));
            frame.draw = Some(frame.draw.unwrap_or(0.0) + ms(stats.draw));
            frame.draw_calls += stats.draw_calls;
            frame.triangles += stats.triangles;
            frame.mesh_bytes = frame.mesh_bytes.max(stats.mesh_bytes);
            frame.image_bytes = frame.image_bytes.max(stats.image_bytes);
            frame.hidden += stats.hidden;
            frame.unsorted += stats.unsorted;
        }
    }

    pub fn frames(&self) -> &VecDeque<FrameProfile> {
        &self.frames
    }

    /// The Game view drew a frame at `at` (wall seconds), with `drawn`: kept for the Frame Readout
    /// while it shows, with the play steps since the last one. Nothing while it is hidden.
    pub fn frame_shown(&mut self, at: f64, drawn: DrawnStats) {
        if !self.watching || !at.is_finite() {
            return;
        }
        let mut profile = std::mem::take(&mut self.stepped);
        profile.draw_calls = drawn.draw_calls;
        profile.triangles = drawn.triangles;
        profile.gpu = drawn.gpu;
        profile.mesh_bytes = drawn.mesh_bytes;
        profile.image_bytes = drawn.image_bytes;
        let interval = self.shown.back().map(|last| ((at - last.at) * 1000.0) as f32).filter(|i| *i >= 0.0);
        self.shown.push_back(Shown { at, interval, profile });
        while self.shown.front().is_some_and(|first| at - first.at > READOUT_SPAN) {
            self.shown.pop_front();
        }
    }

    /// What the Frame Readout shows now; `None` while it is hidden.
    pub fn readout(&self) -> Option<Readout> {
        if !self.watching {
            return None;
        }
        let frames = self.shown.len();
        let intervals: Vec<f32> = self.shown.iter().filter_map(|s| s.interval).collect();
        let frame_ms = (!intervals.is_empty()).then(|| intervals.iter().sum::<f32>() / intervals.len() as f32);
        let n = frames.max(1);
        let mean = |f: &dyn Fn(&FrameProfile) -> f32| self.shown.iter().map(|s| f(&s.profile)).sum::<f32>() / n as f32;
        let timed: Vec<f32> = self.shown.iter().filter_map(|s| s.profile.gpu).collect();
        let latest = self.shown.back().map(|s| &s.profile);
        Some(Readout {
            frames,
            fps: frame_ms.filter(|ms| *ms > 0.0).map(|ms| 1000.0 / ms),
            frame_ms,
            slowest_ms: intervals.iter().copied().reduce(f32::max),
            draw_calls: (self.shown.iter().map(|s| u64::from(s.profile.draw_calls)).sum::<u64>() / n as u64) as u32,
            triangles: self.shown.iter().map(|s| s.profile.triangles).sum::<u64>() / n as u64,
            gpu_ms: (!timed.is_empty()).then(|| timed.iter().sum::<f32>() / timed.len() as f32),
            scripts_ms: mean(&|p| p.scripts),
            physics_ms: mean(&|p| p.physics),
            sound_ms: mean(&|p| p.sound),
            mesh_bytes: latest.map_or(0, |p| p.mesh_bytes),
            image_bytes: latest.map_or(0, |p| p.image_bytes),
        })
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    vec![
        spec("profile.start", "Record Profile", "none: records each play step's time by part, and what the views draw, until profile.stop", profile_start),
        spec("profile.stop", "Stop Profile", "none: stops recording; the frames recorded stay", profile_stop),
        spec("profile.clear", "Clear Profile", "none: forgets the frames recorded", profile_clear),
        spec(
            "profile.frames",
            "Profile Frames",
            "{last?}: the last frames recorded (all, at most 3000): {recording, gpuMeasured, frames: [{time, step, scripts, byScript, physics, streaming, sound, particles, extract, draw, gpu, drawCalls, triangles, meshBytes, imageBytes, hidden, unsorted}], average}; hidden counts shapes left out as covered, unsorted blended particle emitters on the GPU with room for more than 4096 particles, drawn in the order their particles started rather than back to front; gpu is the GPU's own time (null where the device gives no timestamps: gpuMeasured false; null while unknown)",
            profile_frames,
        ),
        spec(
            "profile.readout",
            "Frame Readout",
            "{show?}: shows (true) or hides (false) the Frame Readout over the Game view, or leaves it; returns {shown} and, while it shows, what it says: {frames, fps, frameMs, slowestMs, drawCalls, triangles, gpuMs, scriptsMs, physicsMs, soundMs, meshBytes, imageBytes} over the frames the Game view drew in the last half second (frames 0 and the times null where no view draws, as headless)",
            profile_readout,
        ),
    ]
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadoutParams {
    #[serde(default)]
    show: Option<bool>,
}

fn profile_readout(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ReadoutParams = parse(params)?;
    if let Some(show) = p.show {
        session.profiler.set_watching(show);
    }
    let mut said = json!({ "shown": session.profiler.watching });
    if let (Some(readout), Some(fields)) = (session.profiler.readout(), said.as_object_mut())
        && let Value::Object(numbers) = serde_json::to_value(readout).unwrap_or_default()
    {
        fields.extend(numbers);
    }
    Ok(said)
}

fn profile_start(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    session.profiler.recording = true;
    Ok(json!({ "recording": true }))
}

fn profile_stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    session.profiler.recording = false;
    session.profiler.current = FrameProfile::default();
    Ok(json!({ "recording": false, "frames": session.profiler.frames.len() }))
}

fn profile_clear(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    session.profiler.frames.clear();
    Ok(json!({}))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FramesParams {
    #[serde(default)]
    last: Option<usize>,
}

fn profile_frames(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FramesParams = parse(params)?;
    let frames = &session.profiler.frames;
    let take = p.last.unwrap_or(MAX_FRAMES).min(frames.len());
    let chosen: Vec<&FrameProfile> = frames.iter().skip(frames.len() - take).collect();
    let n = chosen.len().max(1) as f32;
    let average = |f: &dyn Fn(&FrameProfile) -> f32| chosen.iter().map(|frame| f(frame)).sum::<f32>() / n;
    let timed: Vec<f32> = chosen.iter().filter_map(|f| f.gpu).collect();
    let gpu = (!timed.is_empty()).then(|| timed.iter().sum::<f32>() / timed.len() as f32);
    Ok(json!({
        "recording": session.profiler.recording,
        "gpuMeasured": session.profiler.gpu_timed,
        "frames": chosen,
        "average": {
            "step": average(&|f| f.step),
            "scripts": average(&|f| f.scripts),
            "physics": average(&|f| f.physics),
            "streaming": average(&|f| f.streaming),
            "sound": average(&|f| f.sound),
            "particles": average(&|f| f.particles),
            "draw": average(&|f| f.draw.unwrap_or(0.0)),
            "gpu": gpu,
        },
    }))
}

#[cfg(test)]
mod readout_tests {
    use super::{DrawnStats, Part, Profiler};
    use std::time::Duration;

    #[test]
    fn the_readout_keeps_the_last_half_second_only_while_it_shows_and_without_recording() {
        let mut profiler = Profiler::default();
        let drawn = DrawnStats { draw_calls: 10, triangles: 1000, ..DrawnStats::default() };
        profiler.add(Part::Physics, Duration::from_millis(3));
        profiler.end_step(0.0, Duration::from_millis(4));
        profiler.frame_shown(0.0, drawn);
        assert!(profiler.readout().is_none(), "hidden, nothing is kept");

        profiler.set_watching(true);
        for (i, at) in [10.0, 10.016, 10.032, 10.1].into_iter().enumerate() {
            profiler.add(Part::Physics, Duration::from_millis(2));
            profiler.end_step(i as f64, Duration::from_millis(3));
            profiler.frame_shown(at, drawn);
        }
        let readout = profiler.readout().unwrap();
        assert_eq!(readout.frames, 4);
        let (frame, slowest) = (readout.frame_ms.unwrap(), readout.slowest_ms.unwrap());
        assert!(slowest > frame && slowest > 60.0, "the hitch shows beside the average: {readout:?}");
        assert!((readout.fps.unwrap() * frame / 1000.0 - 1.0).abs() < 1e-3, "frames per second match the frame time");
        assert!(readout.physics_ms > 1.5 && readout.draw_calls == 10, "the parts are timed without recording: {readout:?}");
        assert!(profiler.frames().is_empty(), "and nothing is recorded");

        profiler.frame_shown(11.0, drawn);
        assert_eq!(profiler.readout().unwrap().frames, 1, "frames older than half a second go");
    }
}

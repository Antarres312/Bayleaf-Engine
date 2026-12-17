//! Keyframe animations (`.btimeline`): values of a prefab's parts that change over time.
//!
//! A [`Timeline`] is made for one prefab. It lists the parts that take part (objects of the
//! prefab's hierarchy, by their ids in the prefab file) and gives each part tracks: one value each,
//! a component's field (`transform.position`, `pointLight.color`) or a script's property. A track's
//! keys hold the value at a moment and say how it eases to the next key.
//!
//! The interface other code plays a timeline through (play mode, the editor's playhead, animation
//! states) is small: [`Timeline::local_time`] maps a clock to a moment of the timeline,
//! [`Timeline::sample`] gives every track's value at that moment, and [`apply`] writes those values
//! to the objects a [`Binding`] names.
//!
//! A cutscene is a timeline for a whole scene ([`Timeline::cutscene`]): its parts are the scene's
//! own objects, by their ids, and it adds tracks of its own: the camera cuts, sounds and events
//! ([`Cutscene`]), and, per part, when the object is on or off and which animation clip or state
//! it plays. From version 4 a cutscene's sounds may play at an object's place in the world, a
//! part's light tracks animate the main values of whichever light it has ([`LightTrack`]), and
//! post-processing tracks animate the main values of the picture's post-processing
//! ([`PostTrack`]).

use std::collections::BTreeMap;

use bayleaf_core::StableId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Scene;
use crate::components::{PropertyValue, Scripts};

/// `format` of timeline files.
pub const FORMAT: &str = "bayleaf.timeline";
/// Version of the timeline file format. 2 adds the frame rate keys snap to and keys whose easing
/// follows a curve of their own; 3 adds cutscenes (`cutscene`, and a part's `active` and `clips`);
/// 4 adds a cutscene's sounds placed in the world (a sound track's `at`), light tracks (a part's
/// `lights`) and post-processing tracks (`cutscene.post`).
pub const VERSION: u32 = 4;
/// File extension of timeline files.
pub const EXTENSION: &str = "btimeline";

/// Longest timeline, in seconds.
pub const MAX_LENGTH: f32 = 3600.0;
/// Most parts one timeline may animate.
pub const MAX_PARTS: usize = 1024;
/// Most tracks one part may have.
pub const MAX_TRACKS: usize = 64;
/// Most keys one track may have.
pub const MAX_KEYS: usize = 10_000;
/// Most numbers one key's value may hold (a colour has four).
pub const MAX_NUMBERS: usize = 16;
/// Longest text value, in bytes.
pub const MAX_TEXT: usize = 1024;
/// Keys closer in time than this are at the same moment.
pub const SAME_TIME: f32 = 0.0005;
/// Frames a second, for snapping keys, when a timeline does not say.
pub const FRAME_RATE: u32 = 30;
/// Most frames a second a timeline counts.
pub const MAX_FRAME_RATE: u32 = 240;
/// The handles a key that eases along a curve starts with: gently out and in, as Smooth.
pub const CURVE: [f32; 4] = [0.33, 0.0, 0.67, 1.0];
/// How far beyond the two keys' values a curve's handles may reach, as a share of the change.
pub const CURVE_REACH: f32 = 2.0;
/// Most sound tracks, and most event tracks, one cutscene has.
pub const MAX_SCENE_TRACKS: usize = 64;
/// Longest blend between two cameras, and longest fade between two clips, in seconds.
pub const MAX_BLEND: f32 = 60.0;
/// Longest track name, message or function name, in bytes. A function is called by the message
/// `call:` and its name, which is at most 64 bytes too.
pub const MAX_NAME: usize = 59;
/// Longest clip or state name, in bytes.
pub const MAX_CLIP_NAME: usize = 256;
/// Loudest a cutscene's sound plays (1 as recorded).
pub const MAX_VOLUME: f32 = 4.0;
/// How far a cutscene's sound placed in the world is heard when its track does not say, in world
/// units.
pub const SOUND_RANGE: f32 = 30.0;
/// Farthest a cutscene's sound placed in the world is heard.
pub const MAX_SOUND_RANGE: f32 = 100_000.0;

/// How a key's value changes towards the next key's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ease {
    /// Holds the value, then jumps to the next at its moment.
    Step,
    /// Changes at an even rate.
    Linear,
    /// Starts and ends gently (smooth step).
    #[default]
    Smooth,
    /// Follows the key's own curve, shaped by two handles.
    Curve,
}

impl Ease {
    pub const ALL: [Ease; 4] = [Ease::Step, Ease::Linear, Ease::Smooth, Ease::Curve];

    /// How far along (0 to 1, a curve may go past) the value is at `t` (0 to 1) of the way to the
    /// next key; `curve` gives a curve's handles.
    pub fn progress(self, t: f32, curve: [f32; 4]) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Ease::Step => 0.0,
            Ease::Linear => t,
            Ease::Smooth => t * t * (3.0 - 2.0 * t),
            Ease::Curve => bezier(curve, t),
        }
    }

    /// English label; the translation key.
    pub fn label(self) -> &'static str {
        match self {
            Ease::Step => "Step",
            Ease::Linear => "Linear",
            Ease::Smooth => "Smooth",
            Ease::Curve => "Curve",
        }
    }
}

/// A curve from (0, 0) to (1, 1) through handles `[x1, y1, x2, y2]`: its height where it is `t`
/// of the way across. The handles' x is kept within 0 and 1, so the curve never turns back.
fn bezier([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let along = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // The point of the curve at t across: halve the range until it is found.
    let (mut low, mut high) = (0.0f32, 1.0f32);
    let mut s = t;
    for _ in 0..32 {
        let x = along(x1, x2, s);
        if (x - t).abs() < 1e-6 {
            break;
        }
        if x < t {
            low = s;
        } else {
            high = s;
        }
        s = (low + high) / 2.0;
    }
    along(y1, y2, s)
}

/// What a track animates.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// A component's field, such as `transform` `position` or `pointLight` `color`. A field inside
    /// an object field is named with dots (`a.b`).
    Field { component: String, field: String },
    /// A property of the object's script whose module is `script` (its first script with it).
    Property { script: String, property: String },
}

impl Target {
    pub fn field(component: &str, field: &str) -> Self {
        Self::Field { component: component.to_owned(), field: field.to_owned() }
    }

    pub fn property(script: &str, property: &str) -> Self {
        Self::Property { script: script.to_owned(), property: property.to_owned() }
    }

    /// Short text for messages: `transform.position`, `scripts/mover.wasm#speed`.
    pub fn describe(&self) -> String {
        match self {
            Target::Field { component, field } => format!("{component}.{field}"),
            Target::Property { script, property } => format!("{script}#{property}"),
        }
    }

    fn check(&self) -> Result<(), String> {
        let (a, b) = match self {
            Target::Field { component, field } => (component, field),
            Target::Property { script, property } => (script, property),
        };
        if a.is_empty() || b.is_empty() || a.len() > 256 || b.len() > 128 || a.contains('\0') || b.contains('\0') {
            return Err("a track names a component and field (or a script and property) of 1 to 256 bytes, without NUL".to_owned());
        }
        if matches!(self, Target::Field { component, .. } if component == "name" || component == "prefab") {
            return Err("an object's name and prefab link are not animated".to_owned());
        }
        Ok(())
    }
}

/// One moment of a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// Seconds from the timeline's start.
    pub time: f32,
    /// The value at that moment: a number, a list of numbers, true/false or text.
    pub value: Value,
    /// How it eases to the next key.
    #[serde(default)]
    pub ease: Ease,
    /// The handles of a curve (`ease` `curve`), as `[x1, y1, x2, y2]`: across from 0 (this key's
    /// moment) to 1 (the next's) and up from 0 (this key's value) to 1 (the next's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<[f32; 4]>,
}

impl Key {
    /// A key that eases as `ease` says, with no curve of its own.
    pub fn new(time: f32, value: Value, ease: Ease) -> Self {
        Self { time, value, ease, curve: None }
    }

    /// The handles its curve follows: its own, or [`CURVE`].
    pub fn handles(&self) -> [f32; 4] {
        self.curve.unwrap_or(CURVE)
    }
}

/// One animated value of a part, with its keys in time order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub target: Target,
    #[serde(default)]
    pub keys: Vec<Key>,
}

impl Track {
    /// The value at `time`: the first key's before it, the last key's after the last. `None`
    /// without keys.
    pub fn value_at(&self, time: f32) -> Option<Value> {
        value_at(&self.keys, time)
    }

    /// The index of the key at `time` (within [`SAME_TIME`]).
    pub fn key_at(&self, time: f32) -> Option<usize> {
        self.keys.iter().position(|k| (k.time - time).abs() <= SAME_TIME)
    }

    /// Puts a key in time order; one already at its moment is replaced. Returns its index.
    pub fn place(&mut self, key: Key) -> usize {
        if let Some(at) = self.key_at(key.time) {
            self.keys[at] = key;
            return at;
        }
        let at = self.keys.partition_point(|k| k.time < key.time);
        self.keys.insert(at, key);
        at
    }
}

/// The value `keys` (in time order) have at `time`: the first key's before it, the last key's
/// after the last, eased between. `None` without keys.
pub fn value_at(keys: &[Key], time: f32) -> Option<Value> {
    let after = keys.partition_point(|k| k.time <= time);
    if after == 0 {
        return keys.first().map(|k| k.value.clone());
    }
    let key = &keys[after - 1];
    let Some(next) = keys.get(after) else { return Some(key.value.clone()) };
    let span = next.time - key.time;
    let t = if span > 0.0 { (time - key.time) / span } else { 1.0 };
    Some(blend(&key.value, &next.value, key.ease.progress(t, key.handles())))
}

/// The light components a light track animates, in the order an object's light is looked for.
pub const LIGHT_COMPONENTS: [&str; 4] = ["pointLight", "spotLight", "directionalLight", "light2d"];

/// The light component object `id` has, which its light tracks animate.
pub fn light_component(scene: &Scene, id: StableId) -> Option<&'static str> {
    LIGHT_COMPONENTS.into_iter().find(|c| scene.component(id, c).is_ok())
}

/// A main value of a light, which a light track animates on whichever light its object has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LightValue {
    /// Three numbers, red, green and blue, each 0 to 1.
    Color,
    Intensity,
    /// How far it reaches (a 2D light's radius); a directional light has none.
    Range,
}

impl LightValue {
    pub const ALL: [LightValue; 3] = [LightValue::Color, LightValue::Intensity, LightValue::Range];

    /// English label; the translation key.
    pub fn label(self) -> &'static str {
        match self {
            LightValue::Color => "Color",
            LightValue::Intensity => "Intensity",
            LightValue::Range => "Range",
        }
    }

    /// The field of light `component` it animates, if that light has one.
    pub fn field(self, component: &str) -> Option<&'static str> {
        match (self, component) {
            (LightValue::Color, _) => Some("color"),
            (LightValue::Intensity, _) => Some("intensity"),
            (LightValue::Range, "pointLight" | "spotLight") => Some("range"),
            (LightValue::Range, "light2d") => Some("radius"),
            (LightValue::Range, _) => None,
        }
    }

    /// Checks a key's value: a colour of three numbers 0 to 1, or a number from 0 to 1000000.
    pub fn check(self, value: &Value) -> Result<(), String> {
        let fits = match self {
            LightValue::Color => value.as_array().is_some_and(|c| c.len() == 3 && c.iter().all(|v| v.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)))),
            LightValue::Intensity | LightValue::Range => value.as_f64().is_some_and(|v| (0.0..=1.0e6).contains(&v)),
        };
        match (fits, self) {
            (true, _) => Ok(()),
            (false, LightValue::Color) => Err("a light's colour key is three numbers, each 0 to 1".to_owned()),
            (false, _) => Err("a light's intensity or range key is a number from 0 to 1000000".to_owned()),
        }
    }
}

/// A cutscene part's light track: one main value of the object's light, keyed (version 4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightTrack {
    pub value: LightValue,
    #[serde(default)]
    pub keys: Vec<Key>,
}

/// A main value of the picture's post-processing, which a cutscene's post-processing track sets
/// over the scene's (or the camera's) post-processing and Effects Areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PostValue {
    /// Brightness before tone mapping, 0 to 16; 1 as drawn.
    Exposure,
    /// How strongly bright parts glow, 0 to 4.
    Bloom,
    /// 0 to 2; 1 as drawn.
    Contrast,
    /// 0 (grey) to 2; 1 as drawn.
    Saturation,
    /// How dark the corners go, 0 to 1.
    Vignette,
}

impl PostValue {
    pub const ALL: [PostValue; 5] = [PostValue::Exposure, PostValue::Bloom, PostValue::Contrast, PostValue::Saturation, PostValue::Vignette];

    /// English label; the translation key.
    pub fn label(self) -> &'static str {
        match self {
            PostValue::Exposure => "Exposure",
            PostValue::Bloom => "Bloom",
            PostValue::Contrast => "Contrast",
            PostValue::Saturation => "Saturation",
            PostValue::Vignette => "Vignette",
        }
    }

    /// The lowest and highest value a key holds, as in a post-processing asset.
    pub fn range(self) -> (f32, f32) {
        match self {
            PostValue::Exposure => (0.0, 16.0),
            PostValue::Bloom => (0.0, 4.0),
            PostValue::Contrast | PostValue::Saturation => (0.0, 2.0),
            PostValue::Vignette => (0.0, 1.0),
        }
    }

    /// The value that leaves the picture as drawn: a likely first key.
    pub fn neutral(self) -> f32 {
        match self {
            PostValue::Exposure | PostValue::Contrast | PostValue::Saturation => 1.0,
            PostValue::Bloom | PostValue::Vignette => 0.0,
        }
    }

    /// Checks a key's value: a number within [`PostValue::range`].
    pub fn check(self, value: &Value) -> Result<(), String> {
        let (low, high) = self.range();
        if value.as_f64().is_some_and(|v| (f64::from(low)..=f64::from(high)).contains(&v)) {
            Ok(())
        } else {
            Err(format!("a key of {} is a number from {low} to {high}", self.label()))
        }
    }
}

/// A cutscene's post-processing track: one main value of the picture, keyed (version 4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostTrack {
    pub value: PostValue,
    #[serde(default)]
    pub keys: Vec<Key>,
}

/// Checks keyed values: at most [`MAX_KEYS`], in time order inside the length, each one `check`
/// allows, with sound curves.
fn check_keys(keys: &[Key], length: f32, what: &str, check: impl Fn(&Value) -> Result<(), String>) -> Result<(), String> {
    check_count(keys.len())?;
    check_order(keys, length, what)?;
    for key in keys {
        check(&key.value)?;
        if let Some(curve) = key.curve {
            check_curve(curve)?;
        }
    }
    Ok(())
}

/// A part of the prefab that the timeline animates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The object's id in the prefab file (in a cutscene, in the scene).
    pub id: StableId,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// A cutscene's On/Off track: from each key on, the object is shown or not (version 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<Vec<ActiveKey>>,
    /// A cutscene's Animation track: from each key on, the object's model plays that clip or goes
    /// to that state of its animation states (version 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<Vec<ClipKey>>,
    /// A cutscene's light tracks: main values of the object's light, one track each (version 4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<LightTrack>,
}

impl Part {
    /// A part with no tracks.
    pub fn new(id: StableId) -> Self {
        Self { id, tracks: Vec::new(), active: None, clips: None, lights: Vec::new() }
    }

    /// Its light track of `value`.
    pub fn light(&self, value: LightValue) -> Option<&LightTrack> {
        self.lights.iter().find(|t| t.value == value)
    }

    pub fn light_mut(&mut self, value: LightValue) -> Option<&mut LightTrack> {
        self.lights.iter_mut().find(|t| t.value == value)
    }

    /// Whether the object is on at `time`, by its On/Off track; `None` before its first key or
    /// without one.
    pub fn active_at(&self, time: f32) -> Option<bool> {
        self.active.as_deref().and_then(|keys| last_at(keys, time)).map(|k| k.on)
    }

    /// The clip key in force at `time`, by its Animation track.
    pub fn clip_at(&self, time: f32) -> Option<&ClipKey> {
        self.clips.as_deref().and_then(|keys| last_at(keys, time))
    }

    pub fn track(&self, target: &Target) -> Option<&Track> {
        self.tracks.iter().find(|t| &t.target == target)
    }

    pub fn track_mut(&mut self, target: &Target) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| &t.target == target)
    }
}

/// A keyframe animation made for one prefab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timeline {
    pub format: String,
    pub version: u32,
    /// The prefab it animates, as prefab links name it (relative to the project folder); empty
    /// for a cutscene.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefab: String,
    /// Seconds, more than 0.
    pub length: f32,
    /// Starts over at its end; otherwise it stays at its last moment.
    #[serde(default)]
    pub looping: bool,
    /// Frames a second: where keys snap to in the editor.
    #[serde(default = "frame_rate")]
    pub frame_rate: u32,
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Present in a cutscene, a timeline for a whole scene: its parts are the scene's objects and
    /// `prefab` is empty (version 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutscene: Option<Cutscene>,
}

fn frame_rate() -> u32 {
    FRAME_RATE
}

fn full_volume() -> f32 {
    1.0
}

/// Something at a moment of a track.
pub trait Timed {
    fn time(&self) -> f32;
}

/// The last of time-ordered `keys` at or before `time`.
pub fn last_at<T: Timed>(keys: &[T], time: f32) -> Option<&T> {
    let after = keys.partition_point(|k| k.time() <= time + SAME_TIME * 0.5);
    after.checked_sub(1).map(|i| &keys[i])
}

/// The index of the key at `time` (within [`SAME_TIME`]).
pub fn index_at<T: Timed>(keys: &[T], time: f32) -> Option<usize> {
    keys.iter().position(|k| (k.time() - time).abs() <= SAME_TIME)
}

/// Puts a key in time order; one already at its moment is replaced. Returns its index.
pub fn place_at<T: Timed>(keys: &mut Vec<T>, key: T) -> usize {
    if let Some(at) = index_at(keys, key.time()) {
        keys[at] = key;
        return at;
    }
    let at = keys.partition_point(|k| k.time() < key.time());
    keys.insert(at, key);
    at
}

/// The keys a playhead passes going from `from` to `to`: after `from` and up to `to`, and also at
/// `from` itself when `from_inclusive` (the start of a play).
pub fn passed<T: Timed>(keys: &[T], from: f32, to: f32, from_inclusive: bool) -> &[T] {
    let first = if from_inclusive { keys.partition_point(|k| k.time() < from) } else { keys.partition_point(|k| k.time() <= from) };
    let last = keys.partition_point(|k| k.time() <= to);
    if first < last { &keys[first..last] } else { &[] }
}

/// A camera cut: from `time` the cutscene shows what `camera` sees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub time: f32,
    /// The scene object with the Camera.
    pub camera: StableId,
    /// Seconds over which the view goes from the camera before to this one; 0 cuts at once.
    #[serde(default)]
    pub blend: f32,
}

/// A sound the cutscene plays at a moment: heard the same everywhere, or from where its track
/// places it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundKey {
    pub time: f32,
    /// A sound file, relative to the project folder.
    pub sound: String,
    /// 0 silent, 1 as recorded, up to [`MAX_VOLUME`].
    #[serde(default = "full_volume")]
    pub volume: f32,
}

/// A message the cutscene sends at a moment, or a visual script's function it calls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventKey {
    pub time: f32,
    /// The scene object whose scripts get it; every object's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<StableId>,
    /// The message's name; empty when the key calls a function.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// A visual script's function to call (the message `call:` and its name); empty for a message.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub function: String,
    /// The message's number.
    #[serde(default)]
    pub value: f32,
}

impl EventKey {
    /// The message the scripts get: the message, or `call:` and the function.
    pub fn message_name(&self) -> String {
        if self.function.is_empty() { self.message.clone() } else { format!("call:{}", self.function) }
    }
}

/// From `time` on the object is shown (`on`) or not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveKey {
    pub time: f32,
    pub on: bool,
}

/// From `time` on the object's model plays a clip, or goes to a state of its animation states.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipKey {
    pub time: f32,
    /// The clip, by its name in the model; empty when the key names a state.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clip: String,
    /// The state of the object's animation states; empty when the key names a clip.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// Seconds over which it fades from what played.
    #[serde(default)]
    pub fade: f32,
    /// A clip starts over at its end.
    #[serde(default)]
    pub looping: bool,
}

impl Timed for Key {
    fn time(&self) -> f32 {
        self.time
    }
}

impl Timed for Cut {
    fn time(&self) -> f32 {
        self.time
    }
}

impl Timed for SoundKey {
    fn time(&self) -> f32 {
        self.time
    }
}

impl Timed for EventKey {
    fn time(&self) -> f32 {
        self.time
    }
}

impl Timed for ActiveKey {
    fn time(&self) -> f32 {
        self.time
    }
}

impl Timed for ClipKey {
    fn time(&self) -> f32 {
        self.time
    }
}

/// A named track of sounds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundTrack {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub keys: Vec<SoundKey>,
    /// Where its sounds play in the world; heard the same everywhere without (version 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<SoundPlace>,
}

/// A sound track's place in the world: its sounds play from an object and follow it, louder on
/// the side of the listener (the camera the game shows) it is on, fading out with distance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundPlace {
    /// The scene object the sounds play from.
    pub object: StableId,
    /// Beyond this distance, in world units, they are silent.
    #[serde(default = "sound_range")]
    pub range: f32,
}

fn sound_range() -> f32 {
    SOUND_RANGE
}

/// Checks a sound's range: more than 0, at most [`MAX_SOUND_RANGE`].
pub fn check_sound_range(range: f32) -> Result<(), String> {
    if range.is_finite() && range > 0.0 && range <= MAX_SOUND_RANGE {
        Ok(())
    } else {
        Err(format!("a sound's range is more than 0 and at most {MAX_SOUND_RANGE}"))
    }
}

/// A named track of messages and function calls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventTrack {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub keys: Vec<EventKey>,
}

/// The tracks a cutscene has beside its parts' own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cutscene {
    /// The camera cuts, in time order: which camera is live.
    #[serde(default)]
    pub cuts: Vec<Cut>,
    #[serde(default)]
    pub sounds: Vec<SoundTrack>,
    #[serde(default)]
    pub events: Vec<EventTrack>,
    /// Post-processing tracks, at most one for each value (version 4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub post: Vec<PostTrack>,
}

/// Which camera a cutscene shows at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// The camera cut to.
    pub camera: StableId,
    /// While a blend runs, the camera it comes from.
    pub from: Option<StableId>,
    /// How far the blend went, 0 to 1 (1 without one).
    pub blend: f32,
}

impl Cutscene {
    /// The camera live at `time`: none before the first cut (the scene's own camera shows); a cut
    /// with a blend goes from the camera of the cut before it over its seconds. The first cut has
    /// none to blend from, so it cuts.
    pub fn shot_at(&self, time: f32) -> Option<Shot> {
        let after = self.cuts.partition_point(|c| c.time <= time + SAME_TIME * 0.5);
        let cut = self.cuts.get(after.checked_sub(1)?)?;
        let before = after.checked_sub(2).and_then(|i| self.cuts.get(i)).map(|c| c.camera).filter(|c| *c != cut.camera);
        let blend = if cut.blend > 0.0 { ((time - cut.time) / cut.blend).clamp(0.0, 1.0) } else { 1.0 };
        let from = before.filter(|_| blend < 1.0);
        Some(Shot { camera: cut.camera, from, blend: if from.is_some() { blend } else { 1.0 } })
    }

    /// Its post-processing tracks' values at `time`.
    pub fn post_at(&self, time: f32) -> crate::post::PostKeys {
        let mut keys = crate::post::PostKeys::default();
        for track in &self.post {
            let Some(value) = value_at(&track.keys, time).and_then(|v| v.as_f64()) else { continue };
            let slot = match track.value {
                PostValue::Exposure => &mut keys.exposure,
                PostValue::Bloom => &mut keys.bloom,
                PostValue::Contrast => &mut keys.contrast,
                PostValue::Saturation => &mut keys.saturation,
                PostValue::Vignette => &mut keys.vignette,
            };
            let (low, high) = track.value.range();
            // A curve may overshoot its keys.
            *slot = Some((value as f32).clamp(low, high));
        }
        keys
    }

    /// Its post-processing track of `value`.
    pub fn post_track(&self, value: PostValue) -> Option<&PostTrack> {
        self.post.iter().find(|t| t.value == value)
    }

    fn validate(&self, length: f32) -> Result<(), String> {
        if self.cuts.len() > MAX_KEYS {
            return Err(format!("a cutscene has at most {MAX_KEYS} camera cuts"));
        }
        check_order(&self.cuts, length, "the camera cuts")?;
        for cut in &self.cuts {
            if !(cut.blend.is_finite() && (0.0..=MAX_BLEND).contains(&cut.blend)) {
                return Err(format!("a cut's blend is 0 to {MAX_BLEND} seconds"));
            }
        }
        if self.sounds.len() > MAX_SCENE_TRACKS || self.events.len() > MAX_SCENE_TRACKS {
            return Err(format!("a cutscene has at most {MAX_SCENE_TRACKS} sound tracks and {MAX_SCENE_TRACKS} event tracks"));
        }
        for track in &self.sounds {
            check_name(&track.name, "a track's name", true)?;
            check_count(track.keys.len())?;
            check_order(&track.keys, length, "a sound track's keys")?;
            for key in &track.keys {
                check_sound(&key.sound)?;
                if !(key.volume.is_finite() && (0.0..=MAX_VOLUME).contains(&key.volume)) {
                    return Err(format!("a sound's volume is 0 to {MAX_VOLUME}"));
                }
            }
            if let Some(at) = &track.at {
                check_sound_range(at.range)?;
            }
        }
        for (i, track) in self.post.iter().enumerate() {
            if self.post[..i].iter().any(|t| t.value == track.value) {
                return Err(format!("a cutscene has one {} track at most", track.value.label()));
            }
            check_keys(&track.keys, length, "a post-processing track's keys", |v| track.value.check(v))?;
        }
        for track in &self.events {
            check_name(&track.name, "a track's name", true)?;
            check_count(track.keys.len())?;
            check_order(&track.keys, length, "an event track's keys")?;
            for key in &track.keys {
                check_event(key)?;
            }
        }
        Ok(())
    }
}

/// Checks a key's sound file: a path of a sound's kind.
pub fn check_sound(sound: &str) -> Result<(), String> {
    let lower = sound.to_ascii_lowercase();
    if sound.is_empty() || sound.len() > 1024 || sound.contains('\0') || !crate::components::SOUND_EXTENSIONS.iter().any(|e| lower.ends_with(&format!(".{e}")))
    {
        return Err(format!("a sound key plays a sound file (.{}) of at most 1024 bytes", crate::components::SOUND_EXTENSIONS.join(", .")));
    }
    Ok(())
}

/// Checks an event key: a message or a function, named in 1 to [`MAX_NAME`] bytes, and a finite number.
pub fn check_event(key: &EventKey) -> Result<(), String> {
    if key.message.is_empty() == key.function.is_empty() {
        return Err("an event key sends a message or calls a function: one of them".to_owned());
    }
    check_name(&key.message, "a message's name", true)?;
    check_name(&key.function, "a function's name", true)?;
    if !key.value.is_finite() {
        return Err("an event's value is a finite number".to_owned());
    }
    Ok(())
}

/// Checks a clip key: a clip or a state, named in 1 to [`MAX_CLIP_NAME`] bytes, and a fade.
pub fn check_clip(key: &ClipKey) -> Result<(), String> {
    if key.clip.is_empty() == key.state.is_empty() {
        return Err("an animation key names a clip or a state: one of them".to_owned());
    }
    for name in [&key.clip, &key.state] {
        if name.len() > MAX_CLIP_NAME || name.chars().any(char::is_control) {
            return Err(format!("a clip's or state's name is at most {MAX_CLIP_NAME} bytes, without control characters"));
        }
    }
    if !(key.fade.is_finite() && (0.0..=MAX_BLEND).contains(&key.fade)) {
        return Err(format!("a fade is 0 to {MAX_BLEND} seconds"));
    }
    Ok(())
}

fn check_name(name: &str, what: &str, may_be_empty: bool) -> Result<(), String> {
    if (name.is_empty() && !may_be_empty) || name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!("{what} is at most {MAX_NAME} bytes, without control characters"));
    }
    Ok(())
}

fn check_count(count: usize) -> Result<(), String> {
    if count > MAX_KEYS { Err(format!("a track has at most {MAX_KEYS} keys")) } else { Ok(()) }
}

/// Checks that keys are inside the length and in time order, none two at one moment.
fn check_order<T: Timed>(keys: &[T], length: f32, what: &str) -> Result<(), String> {
    for (k, key) in keys.iter().enumerate() {
        check_time(key.time(), length)?;
        if k > 0 && key.time() - keys[k - 1].time() <= SAME_TIME {
            return Err(format!("{what} are not in time order, or two share a moment"));
        }
    }
    Ok(())
}

/// One track's value at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample<'a> {
    pub part: StableId,
    pub target: &'a Target,
    pub value: Value,
}

impl Timeline {
    /// An empty timeline for `prefab`, `length` seconds long.
    pub fn new(prefab: &str, length: f32) -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            prefab: prefab.to_owned(),
            length,
            looping: false,
            frame_rate: FRAME_RATE,
            parts: Vec::new(),
            cutscene: None,
        }
    }

    /// An empty cutscene, `length` seconds long.
    pub fn new_cutscene(length: f32) -> Self {
        Self { cutscene: Some(Cutscene::default()), ..Self::new("", length) }
    }

    /// Whether it is a cutscene: a timeline for a whole scene.
    pub fn is_cutscene(&self) -> bool {
        self.cutscene.is_some()
    }

    /// Reads a timeline file's text.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let timeline: Self = serde_json::from_str(text).map_err(|e| format!("not a timeline: {e}"))?;
        if timeline.format != FORMAT {
            return Err(format!("not a timeline (format \"{}\")", timeline.format));
        }
        if !(1..=VERSION).contains(&timeline.version) {
            return Err(format!("unsupported timeline version {}", timeline.version));
        }
        timeline.validate()?;
        Ok(timeline)
    }

    /// The file's text.
    pub fn to_json(&self) -> String {
        // Plain data: writing it does not fail.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Checks limits, finite times inside the length, keys in time order and values of a kind a
    /// track can hold.
    pub fn validate(&self) -> Result<(), String> {
        check_length(self.length)?;
        check_frame_rate(self.frame_rate)?;
        match &self.cutscene {
            Some(cutscene) => {
                if !self.prefab.is_empty() {
                    return Err("a cutscene is made for a scene, not a prefab: it names none".to_owned());
                }
                if self.version < 3 {
                    return Err("cutscenes are in timeline files from version 3".to_owned());
                }
                cutscene.validate(self.length)?;
            }
            None => {
                if self.prefab.is_empty() || self.prefab.len() > 1024 || self.prefab.contains('\0') {
                    return Err("a timeline names its prefab, in 1 to 1024 bytes".to_owned());
                }
            }
        }
        if self.parts.len() > MAX_PARTS {
            return Err(format!("a timeline animates at most {MAX_PARTS} parts"));
        }
        for (i, part) in self.parts.iter().enumerate() {
            if self.parts[..i].iter().any(|p| p.id == part.id) {
                return Err(format!("part {} appears twice", part.id));
            }
            if part.tracks.len() > MAX_TRACKS {
                return Err(format!("a part has at most {MAX_TRACKS} tracks"));
            }
            for (j, track) in part.tracks.iter().enumerate() {
                track.target.check()?;
                if part.tracks[..j].iter().any(|t| t.target == track.target) {
                    return Err(format!("part {} has the track {} twice", part.id, track.target.describe()));
                }
                if track.keys.len() > MAX_KEYS {
                    return Err(format!("a track has at most {MAX_KEYS} keys"));
                }
                for (k, key) in track.keys.iter().enumerate() {
                    check_time(key.time, self.length)?;
                    check_value(&key.value)?;
                    if let Some(curve) = key.curve {
                        check_curve(curve)?;
                    }
                    if k > 0 && key.time - track.keys[k - 1].time <= SAME_TIME {
                        return Err(format!("the keys of {} are not in time order, or two share a moment", track.target.describe()));
                    }
                }
            }
            if (part.active.is_some() || part.clips.is_some() || !part.lights.is_empty()) && !self.is_cutscene() {
                return Err("only a cutscene's parts have On/Off, Animation and light tracks".to_owned());
            }
            for (j, track) in part.lights.iter().enumerate() {
                if part.lights[..j].iter().any(|t| t.value == track.value) {
                    return Err(format!("part {} has two light {} tracks", part.id, track.value.label()));
                }
                check_keys(&track.keys, self.length, "a light track's keys", |v| track.value.check(v))?;
            }
            if let Some(keys) = &part.active {
                check_count(keys.len())?;
                check_order(keys, self.length, "the On/Off keys")?;
            }
            if let Some(keys) = &part.clips {
                check_count(keys.len())?;
                check_order(keys, self.length, "the Animation keys")?;
                for key in keys {
                    check_clip(key)?;
                }
            }
        }
        Ok(())
    }

    pub fn part(&self, id: StableId) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }

    pub fn part_mut(&mut self, id: StableId) -> Option<&mut Part> {
        self.parts.iter_mut().find(|p| p.id == id)
    }

    /// The moment of the timeline a clock `seconds` after it started shows: it wraps when the
    /// timeline loops and stops at the end when it plays once.
    pub fn local_time(&self, seconds: f64) -> f32 {
        let length = f64::from(self.length.max(SAME_TIME));
        let t = if self.looping { seconds.rem_euclid(length) } else { seconds.clamp(0.0, length) };
        t as f32
    }

    /// Whether a timeline that plays once is over `seconds` after it started.
    pub fn finished(&self, seconds: f64) -> bool {
        !self.looping && seconds >= f64::from(self.length)
    }

    /// Every track's value at `time` (seconds of the timeline), tracks without keys left out.
    pub fn sample(&self, time: f32) -> Vec<Sample<'_>> {
        self.parts
            .iter()
            .flat_map(|part| part.tracks.iter().filter_map(move |track| Some(Sample { part: part.id, target: &track.target, value: track.value_at(time)? })))
            .collect()
    }
}

/// Checks a frame rate: 1 to [`MAX_FRAME_RATE`] frames a second.
pub fn check_frame_rate(rate: u32) -> Result<(), String> {
    if (1..=MAX_FRAME_RATE).contains(&rate) { Ok(()) } else { Err(format!("a frame rate is 1 to {MAX_FRAME_RATE} frames a second")) }
}

/// Checks a curve's handles: finite, across within 0 and 1, up within [`CURVE_REACH`] of the keys.
pub fn check_curve(curve: [f32; 4]) -> Result<(), String> {
    let [x1, y1, x2, y2] = curve;
    let across = |x: f32| (0.0..=1.0).contains(&x);
    let up = |y: f32| y.is_finite() && (-CURVE_REACH..=1.0 + CURVE_REACH).contains(&y);
    if across(x1) && across(x2) && up(y1) && up(y2) {
        Ok(())
    } else {
        Err(format!("a curve's handles are [x1, y1, x2, y2]: x from 0 to 1, y from {} to {}", -CURVE_REACH, 1.0 + CURVE_REACH))
    }
}

/// Checks a timeline length.
pub fn check_length(length: f32) -> Result<(), String> {
    if length.is_finite() && length > SAME_TIME && length <= MAX_LENGTH {
        Ok(())
    } else {
        Err(format!("a timeline's length is more than 0 and at most {MAX_LENGTH} seconds"))
    }
}

/// Checks a key's time against the timeline's length.
pub fn check_time(time: f32, length: f32) -> Result<(), String> {
    if time.is_finite() && (0.0..=length + SAME_TIME).contains(&time) {
        Ok(())
    } else {
        Err(format!("a key's time is between 0 and the timeline's length ({length} seconds)"))
    }
}

/// Checks that a key's value is one a track can hold: a finite number, up to [`MAX_NUMBERS`]
/// finite numbers, true/false or text.
pub fn check_value(value: &Value) -> Result<(), String> {
    let ok = match value {
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        Value::Bool(_) => true,
        Value::String(s) => s.len() <= MAX_TEXT && !s.contains('\0'),
        Value::Array(items) => !items.is_empty() && items.len() <= MAX_NUMBERS && items.iter().all(|v| v.as_f64().is_some_and(f64::is_finite)),
        Value::Null | Value::Object(_) => false,
    };
    if ok { Ok(()) } else { Err(format!("a key's value is a finite number, 1 to {MAX_NUMBERS} finite numbers, true/false or text")) }
}

/// The value `amount` (0 to 1) of the way from `a` to `b`. Numbers and lists of numbers of the same
/// length blend; anything else holds `a` until `b`'s moment.
pub fn blend(a: &Value, b: &Value, amount: f32) -> Value {
    let amount = f64::from(amount);
    let mix = |x: f64, y: f64| x + (y - x) * amount;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => number(mix(x, y)),
            _ => a.clone(),
        },
        (Value::Array(xs), Value::Array(ys)) if xs.len() == ys.len() => {
            let mixed: Option<Vec<Value>> = xs.iter().zip(ys).map(|(x, y)| Some(number(mix(x.as_f64()?, y.as_f64()?)))).collect();
            mixed.map_or_else(|| a.clone(), Value::Array)
        }
        _ if amount >= 1.0 => b.clone(),
        _ => a.clone(),
    }
}

fn number(v: f64) -> Value {
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

/// Which object of a scene stands for each part of a timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    pub objects: BTreeMap<StableId, StableId>,
}

impl Binding {
    /// Parts whose ids are the scene's own (the prefab open on its own).
    pub fn same_ids(scene: &Scene, timeline: &Timeline) -> Self {
        Self { objects: timeline.parts.iter().filter(|p| scene.contains(p.id)).map(|p| (p.id, p.id)).collect() }
    }

    /// Parts of a placed copy whose root is `root`: the prefab file lists its objects in hierarchy
    /// order (`file_ids`), and the copy holds them in the same order.
    pub fn by_order(scene: &Scene, root: StableId, file_ids: &[StableId], timeline: &Timeline) -> Self {
        let copy: Vec<StableId> = scene.export(&[root]).map(|objects| objects.into_iter().map(|o| o.id).collect()).unwrap_or_default();
        let objects = timeline
            .parts
            .iter()
            .filter_map(|p| {
                let at = file_ids.iter().position(|id| *id == p.id)?;
                Some((p.id, *copy.get(at)?))
            })
            .collect();
        Self { objects }
    }

    pub fn object(&self, part: StableId) -> Option<StableId> {
        self.objects.get(&part).copied()
    }

    /// The part `object` stands for.
    pub fn part_of(&self, object: StableId) -> Option<StableId> {
        self.objects.iter().find(|(_, o)| **o == object).map(|(p, _)| *p)
    }
}

/// The current value of `target` on `object`, as a track holds it.
pub fn read(scene: &Scene, object: StableId, target: &Target) -> Option<Value> {
    match target {
        Target::Field { component, field } => {
            let value = scene.component(object, component).ok()?;
            field_of(&value, field).cloned()
        }
        Target::Property { script, property } => {
            let scripts = scene.get::<Scripts>(object)?;
            let entry = scripts.0.iter().find(|s| &s.module == script)?;
            serde_json::to_value(entry.properties.get(property)?).ok()
        }
    }
}

/// The field at a dotted path inside a component's value.
pub fn field_of<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, name| v.get(name))
}

fn field_of_mut<'a>(value: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    path.split('.').try_fold(value, |v, name| v.get_mut(name))
}

/// Writes `samples` to the objects `binding` names, each component once. Parts with no object,
/// fields the object lacks and values its component refuses are skipped; what went wrong is
/// returned, once per track.
pub fn apply(scene: &mut Scene, binding: &Binding, samples: &[Sample<'_>]) -> Vec<String> {
    let mut problems = Vec::new();
    // Each object's changed components, written once.
    let mut changed: BTreeMap<(StableId, String), Value> = BTreeMap::new();
    let mut scripts: BTreeMap<StableId, Scripts> = BTreeMap::new();
    for sample in samples {
        let Some(object) = binding.object(sample.part) else { continue };
        match sample.target {
            Target::Field { component, field } => {
                let key = (object, component.clone());
                if !changed.contains_key(&key) {
                    match scene.component(object, component) {
                        Ok(value) => {
                            changed.insert(key.clone(), value);
                        }
                        Err(_) => {
                            problems.push(format!("{} has no {component} component", scene.name(object).unwrap_or("Object")));
                            continue;
                        }
                    }
                }
                let Some(slot) = changed.get_mut(&key).and_then(|v| field_of_mut(v, field)) else {
                    problems.push(format!("the {component} component has no field {field}"));
                    continue;
                };
                *slot = fit(slot, &sample.value);
            }
            Target::Property { script, property } => {
                if let std::collections::btree_map::Entry::Vacant(slot) = scripts.entry(object) {
                    let Some(current) = scene.get::<Scripts>(object).cloned() else {
                        problems.push(format!("{} has no scripts", scene.name(object).unwrap_or("Object")));
                        continue;
                    };
                    slot.insert(current);
                }
                let Some(entry) = scripts.get_mut(&object).and_then(|s| s.0.iter_mut().find(|s| &s.module == script)) else {
                    problems.push(format!("{} has no script {script}", scene.name(object).unwrap_or("Object")));
                    continue;
                };
                match serde_json::from_value::<PropertyValue>(sample.value.clone()) {
                    Ok(value) => {
                        entry.properties.insert(property.clone(), value);
                    }
                    Err(_) => problems.push(format!("{property} of {script} cannot hold {}", sample.value)),
                }
            }
        }
    }
    for ((object, component), value) in changed {
        if let Err(e) = scene.set_component(object, &component, value) {
            problems.push(format!("{component} of {}: {e}", scene.name(object).unwrap_or("Object")));
        }
    }
    for (object, value) in scripts {
        if let Err(e) = scene.set(object, value) {
            problems.push(format!("scripts of {}: {e}", scene.name(object).unwrap_or("Object")));
        }
    }
    problems
}

/// Writes the light tracks of `timeline`'s parts at `time` to the objects `binding` names, each to
/// whichever light its object has. Returns what could not be set.
pub fn apply_lights(scene: &mut Scene, binding: &Binding, timeline: &Timeline, time: f32) -> Vec<String> {
    let mut problems = Vec::new();
    let mut found: Vec<(StableId, Target, Value)> = Vec::new();
    for part in timeline.parts.iter().filter(|p| !p.lights.is_empty()) {
        let Some(object) = binding.object(part.id) else { continue };
        let Some(component) = light_component(scene, object) else {
            problems.push(format!("{} has no light for its light tracks", scene.name(object).unwrap_or("Object")));
            continue;
        };
        for track in &part.lights {
            let Some(value) = value_at(&track.keys, time) else { continue };
            match track.value.field(component) {
                Some(field) => found.push((part.id, Target::field(component, field), value)),
                None => problems.push(format!("a {component} has no {}", track.value.label().to_lowercase())),
            }
        }
    }
    let samples: Vec<Sample<'_>> = found.iter().map(|(part, target, value)| Sample { part: *part, target, value: value.clone() }).collect();
    problems.extend(apply(scene, binding, &samples));
    problems
}

/// `value` in the shape of the field it goes into: a colour key of three numbers keeps the
/// field's alpha, a whole number stays whole.
fn fit(current: &Value, value: &Value) -> Value {
    match (current, value) {
        (Value::Array(now), Value::Array(new)) if new.len() < now.len() => {
            let mut out = new.clone();
            out.extend(now[new.len()..].iter().cloned());
            Value::Array(out)
        }
        (Value::Number(now), Value::Number(new)) if now.is_u64() || now.is_i64() => {
            new.as_f64().map(f64::round).map_or_else(|| value.clone(), |v| if v >= 0.0 && now.is_u64() { Value::from(v as u64) } else { Value::from(v as i64) })
        }
        _ => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::components::{ScriptRef, Transform};

    fn track(target: Target, keys: &[(f32, Value, Ease)]) -> Track {
        Track { target, keys: keys.iter().map(|(time, value, ease)| Key::new(*time, value.clone(), *ease)).collect() }
    }

    fn at(track: &Track, time: f32) -> f64 {
        track.value_at(time).and_then(|v| v.as_f64()).unwrap_or(f64::NAN)
    }

    #[test]
    fn each_ease_reaches_the_next_key_its_own_way() {
        let keys = |ease| track(Target::field("pointLight", "intensity"), &[(0.0, json!(0.0), ease), (2.0, json!(10.0), Ease::Linear)]);
        let (step, linear, smooth) = (keys(Ease::Step), keys(Ease::Linear), keys(Ease::Smooth));
        assert_eq!(at(&step, 1.9), 0.0, "a step holds its value");
        assert_eq!(at(&step, 2.0), 10.0, "and jumps at the next key");
        assert!((at(&linear, 1.0) - 5.0).abs() < 1e-6, "linear is halfway at half the time");
        assert!(at(&smooth, 0.5) < at(&linear, 0.5), "smooth starts more gently than linear");
        assert!(at(&smooth, 1.5) > at(&linear, 1.5), "and ends more gently");
        assert!((at(&smooth, 1.0) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn a_curve_follows_its_handles_and_may_overshoot() {
        let curved = |handles: [f32; 4]| {
            let mut t = track(Target::field("pointLight", "intensity"), &[(0.0, json!(0.0), Ease::Curve), (2.0, json!(10.0), Ease::Linear)]);
            t.keys[0].curve = Some(handles);
            t
        };
        let linear = track(Target::field("pointLight", "intensity"), &[(0.0, json!(0.0), Ease::Linear), (2.0, json!(10.0), Ease::Linear)]);
        let (slow_start, overshoot) = (curved([0.6, 0.0, 1.0, 1.0]), curved([0.2, 0.5, 0.5, 1.8]));
        assert!(at(&slow_start, 1.0) < at(&linear, 1.0) - 1.0, "handles held back start slowly");
        assert!(at(&overshoot, 1.5) > 10.0, "a handle above the next key's value goes past it");
        for curve in [&slow_start, &overshoot] {
            assert!(at(curve, 0.0).abs() < 1e-4 && (at(curve, 2.0) - 10.0).abs() < 1e-4, "a curve starts and ends on its keys");
        }
        let unset = track(Target::field("pointLight", "intensity"), &[(0.0, json!(0.0), Ease::Curve), (2.0, json!(10.0), Ease::Linear)]);
        assert!(at(&unset, 0.5) < at(&linear, 0.5), "without handles of its own a curve eases in as Smooth does");
    }

    #[test]
    fn values_hold_before_the_first_key_and_after_the_last() {
        let t = track(Target::field("transform", "position"), &[(1.0, json!([1, 2, 3]), Ease::Linear), (2.0, json!([3, 2, 1]), Ease::Linear)]);
        assert_eq!(t.value_at(0.0), Some(json!([1, 2, 3])));
        assert_eq!(t.value_at(5.0), Some(json!([3, 2, 1])));
        assert_eq!(t.value_at(1.5), Some(json!([2.0, 2.0, 2.0])), "lists of numbers blend item by item");
        let text = track(Target::property("a.wasm", "say"), &[(0.0, json!("hi"), Ease::Linear), (1.0, json!("bye"), Ease::Linear)]);
        assert_eq!(text.value_at(0.9), Some(json!("hi")), "what cannot blend holds until the next key");
    }

    #[test]
    fn a_looping_timeline_wraps_and_one_that_plays_once_stops_at_its_end() {
        let mut timeline = Timeline::new("door.bprefab", 2.0);
        assert_eq!(timeline.local_time(5.0), 2.0);
        assert!(timeline.finished(2.5));
        timeline.looping = true;
        assert!((timeline.local_time(5.0) - 1.0).abs() < 1e-6);
        assert!(!timeline.finished(100.0));
    }

    #[test]
    fn placing_a_key_keeps_time_order_and_replaces_one_at_the_same_moment() {
        let mut t = track(Target::field("transform", "scale"), &[]);
        for time in [2.0, 0.5, 1.0] {
            t.place(Key::new(time, json!(time), Ease::Linear));
        }
        t.place(Key::new(1.0002, json!(9), Ease::Step));
        let times: Vec<f32> = t.keys.iter().map(|k| k.time).collect();
        assert_eq!(times, [0.5, 1.0002, 2.0]);
        assert_eq!(t.keys[1].value, json!(9));
    }

    #[test]
    fn broken_timelines_are_refused() {
        let good = || {
            let mut timeline = Timeline::new("door.bprefab", 2.0);
            timeline.parts.push(Part {
                tracks: vec![track(Target::field("transform", "position"), &[(0.0, json!([0, 0, 0]), Ease::Smooth)])],
                ..Part::new(StableId::from_u128(1))
            });
            timeline
        };
        assert!(Timeline::from_json(&good().to_json()).is_ok_and(|t| t == good()), "a timeline reads back as written");
        let mut late = good();
        late.parts[0].tracks[0].keys[0].time = 3.0;
        let mut unordered = good();
        unordered.parts[0].tracks[0].keys.push(Key::new(0.0, json!([1, 1, 1]), Ease::Step));
        let mut object = good();
        object.parts[0].tracks[0].keys[0].value = json!({"x": 1});
        let mut twice = good();
        twice.parts.push(twice.parts[0].clone());
        let mut name = good();
        name.parts[0].tracks[0].target = Target::field("name", "x");
        let mut long = good();
        long.length = f32::INFINITY;
        let mut backwards = good();
        backwards.parts[0].tracks[0].keys[0].curve = Some([1.5, 0.0, 0.5, 1.0]);
        let mut far = good();
        far.parts[0].tracks[0].keys[0].curve = Some([0.5, 9.0, 0.5, 1.0]);
        let mut no_frames = good();
        no_frames.frame_rate = 0;
        for broken in [late, unordered, object, twice, name, long, backwards, far, no_frames] {
            assert!(broken.validate().is_err(), "{broken:?}");
        }
        assert!(Timeline::from_json(&good().to_json().replace(FORMAT, "bayleaf.scene")).is_err());
        let first = good().to_json().replace(&format!("\"version\": {VERSION}"), "\"version\": 1").replace(
            "  \"frameRate\": 30,
",
            "",
        );
        assert!(!first.contains("frameRate"), "{first}");
        assert_eq!(Timeline::from_json(&first).map(|t| t.frame_rate), Ok(FRAME_RATE), "a first-version file counts the usual frames");
    }

    #[test]
    fn applying_samples_writes_each_part_on_its_bound_object() {
        let mut scene = Scene::new();
        let root = scene.create_object(None, "Lamp").unwrap();
        let bulb = scene.create_object(Some(root), "Bulb").unwrap();
        scene.add_component(bulb, "pointLight").unwrap();
        scene.set(bulb, Scripts(vec![ScriptRef { module: "flicker.wasm".to_owned(), properties: BTreeMap::new() }])).unwrap();
        // The prefab file's ids differ from the copy's: the copy is found by hierarchy order.
        let (file_root, file_bulb) = (StableId::from_u128(10), StableId::from_u128(11));
        let mut timeline = Timeline::new("lamp.bprefab", 1.0);
        timeline
            .parts
            .push(Part { tracks: vec![track(Target::field("transform", "position"), &[(0.0, json!([0, 5, 0]), Ease::Step)])], ..Part::new(file_root) });
        timeline.parts.push(Part {
            tracks: vec![
                track(Target::field("pointLight", "color"), &[(0.0, json!([1, 0, 0]), Ease::Step)]),
                track(Target::property("flicker.wasm", "rate"), &[(0.0, json!(3.0), Ease::Step)]),
                track(Target::field("mesh", "color"), &[(0.0, json!([1, 0, 0]), Ease::Step)]),
            ],
            ..Part::new(file_bulb)
        });
        let binding = Binding::by_order(&scene, root, &[file_root, file_bulb], &timeline);
        let problems = apply(&mut scene, &binding, &timeline.sample(0.5));
        assert_eq!(scene.get::<Transform>(root).map(|t| t.position), Some([0.0, 5.0, 0.0]));
        assert_eq!(read(&scene, bulb, &Target::field("pointLight", "color")), Some(json!([1.0, 0.0, 0.0])));
        assert_eq!(read(&scene, bulb, &Target::property("flicker.wasm", "rate")), Some(json!(3.0)));
        assert_eq!(problems.len(), 1, "the missing mesh is reported and the rest still applies: {problems:?}");
    }

    fn cut(time: f32, camera: u128, blend: f32) -> Cut {
        Cut { time, camera: StableId::from_u128(camera), blend }
    }

    #[test]
    fn a_cutscene_shows_each_cut_s_camera_from_its_moment_and_blends_from_the_one_before() {
        let cutscene = Cutscene { cuts: vec![cut(1.0, 1, 0.5), cut(2.0, 2, 1.0), cut(4.0, 3, 0.0)], ..Cutscene::default() };
        assert_eq!(cutscene.shot_at(0.5), None, "before the first cut the scene's own camera shows");
        let first = cutscene.shot_at(1.1).map(|s| (s.camera, s.from));
        assert_eq!(first, Some((StableId::from_u128(1), None)), "the first cut has nothing to blend from");
        let blending = cutscene.shot_at(2.5).unwrap_or_else(|| panic!("a shot"));
        assert_eq!((blending.camera, blending.from), (StableId::from_u128(2), Some(StableId::from_u128(1))));
        assert!(blending.blend > 0.0 && blending.blend < 1.0, "halfway through its blend: {}", blending.blend);
        let done = cutscene.shot_at(3.5).map(|s| (s.camera, s.from));
        assert_eq!(done, Some((StableId::from_u128(2), None)), "after its blend the camera alone");
        assert_eq!(cutscene.shot_at(4.0).map(|s| s.camera), Some(StableId::from_u128(3)), "a cut shows from its own moment");
    }

    #[test]
    fn the_playhead_passes_each_key_once_going_forward() {
        let keys = vec![ActiveKey { time: 0.0, on: false }, ActiveKey { time: 1.0, on: true }, ActiveKey { time: 2.0, on: false }];
        let times = |from: f32, to: f32, inclusive: bool| passed(&keys, from, to, inclusive).iter().map(|k| k.time).collect::<Vec<_>>();
        assert_eq!(times(0.0, 1.0, true), [0.0, 1.0], "a play that starts at 0 passes the key at 0");
        assert_eq!(times(1.0, 2.5, false), [2.0], "the key at the step's start was passed by the step before");
        assert!(times(2.0, 1.0, false).is_empty(), "going back passes nothing");
        let part = Part { active: Some(keys.clone()), ..Part::new(StableId::from_u128(9)) };
        assert_eq!(part.active_at(1.5), Some(true));
        assert_eq!(part.active_at(2.0), Some(false));
        assert_eq!(Part::new(StableId::from_u128(9)).active_at(1.0), None, "without an On/Off track the object stays as it is");
    }

    fn good_cutscene() -> Timeline {
        let mut timeline = Timeline::new_cutscene(5.0);
        let mut part = Part::new(StableId::from_u128(7));
        part.active = Some(vec![ActiveKey { time: 0.0, on: true }]);
        part.clips = Some(vec![ClipKey { time: 1.0, clip: "Wave".to_owned(), state: String::new(), fade: 0.2, looping: true }]);
        timeline.parts.push(part);
        if let Some(cutscene) = timeline.cutscene.as_mut() {
            cutscene.cuts.push(cut(0.0, 1, 0.0));
            cutscene.sounds.push(SoundTrack {
                name: "Music".to_owned(),
                keys: vec![SoundKey { time: 0.5, sound: "sounds/theme.ogg".to_owned(), volume: 0.8 }],
                at: None,
            });
            let event = EventKey { time: 2.0, target: Some(StableId::from_u128(7)), message: "open".to_owned(), function: String::new(), value: 1.0 };
            cutscene.events.push(EventTrack { name: "Story".to_owned(), keys: vec![event] });
            cutscene.sounds[0].at = Some(SoundPlace { object: StableId::from_u128(7), range: SOUND_RANGE });
            cutscene.post.push(PostTrack { value: PostValue::Saturation, keys: vec![Key::new(1.0, json!(0.5), Ease::Smooth)] });
        }
        timeline.parts[0].lights = vec![light(LightValue::Color, json!([1.0, 0.5, 0.0])), light(LightValue::Intensity, json!(4.0))];
        timeline
    }

    #[test]
    fn a_cutscene_reads_back_as_written_and_broken_ones_are_refused() {
        let good = good_cutscene();
        assert!(Timeline::from_json(&good.to_json()).is_ok_and(|t| t == good), "a cutscene reads back as written");
        assert!(!good.to_json().contains("prefab"), "a cutscene names no prefab");
        type Break = Box<dyn Fn(&mut Timeline)>;
        let broken: Vec<(&str, Break)> = vec![
            ("a prefab", Box::new(|t| t.prefab = "door.bprefab".to_owned())),
            ("an older version", Box::new(|t| t.version = 2)),
            ("cuts out of order", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.cuts.push(cut(0.0, 2, 0.0))))),
            ("a cut after the end", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.cuts[0].time = 9.0))),
            ("a blend too long", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.cuts[0].blend = f32::NAN))),
            ("a sound that is not one", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.sounds[0].keys[0].sound = "notes.txt".to_owned()))),
            ("too loud", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.sounds[0].keys[0].volume = 5.0))),
            ("an event both", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.events[0].keys[0].function = "go".to_owned()))),
            ("an event neither", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.events[0].keys[0].message.clear()))),
            ("a long name", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.events[0].name = "x".repeat(MAX_NAME + 1)))),
            ("a clip and a state", Box::new(|t| t.parts[0].clips.iter_mut().for_each(|k| k[0].state = "Idle".to_owned()))),
            ("a fade below 0", Box::new(|t| t.parts[0].clips.iter_mut().for_each(|k| k[0].fade = -1.0))),
            ("a colour above 1", Box::new(|t| t.parts[0].lights[0].keys[0].value = json!([2.0, 0.0, 0.0]))),
            ("an intensity that is a colour", Box::new(|t| t.parts[0].lights[1].keys[0].value = json!([1.0, 1.0, 1.0]))),
            ("a light value twice", Box::new(|t| t.parts[0].lights.push(light(LightValue::Color, json!([1.0, 1.0, 1.0]))))),
            ("saturation past its range", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.post[0].keys[0].value = json!(9.0)))),
            ("a post value twice", Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.post.push(c.post[0].clone())))),
            (
                "a sound heard nowhere",
                Box::new(|t| t.cutscene.iter_mut().for_each(|c| c.sounds[0].at = Some(SoundPlace { object: StableId::from_u128(7), range: 0.0 }))),
            ),
        ];
        for (what, change) in broken {
            let mut timeline = good_cutscene();
            change(&mut timeline);
            assert!(timeline.validate().is_err(), "{what} is refused");
        }
        let mut prefab_timeline = Timeline::new("door.bprefab", 1.0);
        prefab_timeline.parts.push(Part { active: Some(Vec::new()), ..Part::new(StableId::from_u128(1)) });
        assert!(prefab_timeline.validate().is_err(), "a prefab's keyframe animation has no On/Off tracks");
        let mut prefab_timeline = Timeline::new("door.bprefab", 1.0);
        prefab_timeline.parts.push(Part { lights: vec![light(LightValue::Intensity, json!(1.0))], ..Part::new(StableId::from_u128(1)) });
        assert!(prefab_timeline.validate().is_err(), "nor light tracks");
    }

    fn light(value: LightValue, at: Value) -> LightTrack {
        LightTrack { value, keys: vec![Key::new(0.0, at, Ease::Linear)] }
    }

    #[test]
    fn a_cutscenes_post_processing_eases_between_its_keys_within_each_effects_range() {
        let mut cutscene = Cutscene::default();
        let grey = vec![Key::new(0.0, json!(1.0), Ease::Linear), Key::new(4.0, json!(0.0), Ease::Linear)];
        cutscene.post.push(PostTrack { value: PostValue::Saturation, keys: grey });
        let overshoot = vec![Key { curve: Some([0.0, 3.0, 1.0, 3.0]), ..Key::new(0.0, json!(0.0), Ease::Curve) }, Key::new(1.0, json!(1.0), Ease::Linear)];
        cutscene.post.push(PostTrack { value: PostValue::Vignette, keys: overshoot });
        assert!(cutscene.post_at(0.0).saturation > cutscene.post_at(2.0).saturation, "saturation falls over time");
        let halfway = cutscene.post_at(2.0).saturation.unwrap_or(f32::NAN);
        assert!(halfway > 0.0 && halfway < 1.0, "{halfway}");
        let (low, high) = PostValue::Vignette.range();
        assert!(
            (0..=10).map(|i| cutscene.post_at(i as f32 * 0.1).vignette.unwrap_or(f32::NAN)).all(|v| v >= low && v <= high),
            "a curve's overshoot stays in range"
        );
        assert_eq!(cutscene.post_at(1.0).exposure, None, "an effect without a track is left to the scene");
        assert!(Cutscene::default().post_at(1.0).is_empty());
    }

    #[test]
    fn a_cutscene_of_timeline_version_3_still_reads() {
        let mut old = good_cutscene();
        old.parts[0].lights.clear();
        old.cutscene.iter_mut().for_each(|c| c.post.clear());
        old.cutscene.iter_mut().for_each(|c| c.sounds[0].at = None);
        let text = old.to_json().replace(&format!("\"version\": {VERSION}"), "\"version\": 3");
        assert!(text.contains("\"version\": 3") && !text.contains("lights") && !text.contains("\"at\""), "{text}");
        let read = Timeline::from_json(&text).expect("a version 3 cutscene reads");
        assert_eq!(read.cutscene.map(|c| c.sounds[0].at), Some(None), "its sounds are heard everywhere, as before");
    }
}

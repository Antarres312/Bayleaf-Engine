//! Input actions: named controls (`Player/Jump`, `Player/MoveForward`) in maps, one of them active at
//! a time, bound to keys, mouse buttons and gamepad
//! buttons and sticks, so scripts ask for the action rather than the key and players can rebind.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bayleaf_core::StableId;

use crate::{Input, PAD_AXES, PAD_BUTTONS};

/// How far a stick must lean before it counts.
pub const STICK_DEAD_ZONE: f32 = 0.15;
/// Most actions in a project, and most bindings per action.
pub const MAX_ACTIONS: usize = 128;
pub const MAX_BINDINGS: usize = 16;
/// Most maps in an Input Map.
pub const MAX_MAPS: usize = 32;
/// How far the pointer moves in one step (in the pointer's units, 2 across the view) for a mouse
/// movement binding to count fully as a value.
pub const MOTION_FULL: f32 = 0.05;
/// How far two fingers spread or close in one step (as a share of how far apart they were) for a
/// pinch binding to count fully.
pub const PINCH_FULL: f32 = 0.05;
/// How far two fingers turn in one step, in radians, for a turn binding to count fully.
pub const ROTATE_FULL: f32 = 0.05;
/// Longest on-screen control name a binding names, as an element inside a part may be.
pub const MAX_SCREEN_NAME: usize = 56;

/// [`InputState::state`]: the action is held now.
pub const HELD: i32 = 1;
/// [`InputState::state`]: the action went down in this step.
pub const PRESSED: i32 = 2;
/// [`InputState::state`]: the action came up in this step.
pub const RELEASED: i32 = 4;

const BINDING_FORMS: &str =
    "write key:NAME, mouse:Left, mouse:MoveX+, mouse:DeltaX, pad:BUTTON, axis:AXIS+ / axis:AXIS-, touch:GESTURE or screen:CONTROL (screen:STICK/X+)";

/// The gestures a binding names after `touch:`.
pub const GESTURE_NAMES: [&str; 16] = [
    "Touching",
    "Tap",
    "DoubleTap",
    "LongPress",
    "SwipeLeft",
    "SwipeRight",
    "SwipeUp",
    "SwipeDown",
    "DragX+",
    "DragX-",
    "DragY+",
    "DragY-",
    "PinchOut",
    "PinchIn",
    "RotateLeft",
    "RotateRight",
];

/// What fingers do that a binding reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Any finger is on the view.
    Touching,
    Tap,
    DoubleTap,
    LongPress,
    Swipe(crate::touch::Swipe),
    /// One finger dragging along X (0) or Y (1), one direction: `true` right or up.
    Drag(u8, bool),
    /// Two fingers spreading (`true`) or closing.
    Pinch(bool),
    /// Two fingers turning counterclockwise (`true`, left) or clockwise.
    Rotate(bool),
}

impl Gesture {
    fn parse(name: &str) -> Option<Self> {
        use crate::touch::Swipe;
        Some(match name {
            "Touching" => Gesture::Touching,
            "Tap" => Gesture::Tap,
            "DoubleTap" => Gesture::DoubleTap,
            "LongPress" => Gesture::LongPress,
            "SwipeLeft" => Gesture::Swipe(Swipe::Left),
            "SwipeRight" => Gesture::Swipe(Swipe::Right),
            "SwipeUp" => Gesture::Swipe(Swipe::Up),
            "SwipeDown" => Gesture::Swipe(Swipe::Down),
            "DragX+" => Gesture::Drag(0, true),
            "DragX-" => Gesture::Drag(0, false),
            "DragY+" => Gesture::Drag(1, true),
            "DragY-" => Gesture::Drag(1, false),
            "PinchOut" => Gesture::Pinch(true),
            "PinchIn" => Gesture::Pinch(false),
            "RotateLeft" => Gesture::Rotate(true),
            "RotateRight" => Gesture::Rotate(false),
            _ => return None,
        })
    }
}

/// One way to press an action.
#[derive(Clone, Debug, PartialEq)]
pub enum Binding {
    /// A keyboard key by name, as in `docs/script-abi.md` (`W`, `Space`, `ArrowUp`).
    Key(String),
    /// Mouse button 0 left, 1 right, 2 middle.
    Mouse(u8),
    /// A gamepad button by index in [`PAD_BUTTONS`].
    Pad(u8),
    /// A gamepad axis by index in [`PAD_AXES`], counting one direction: `true` positive.
    Axis(u8, bool),
    /// The pointer moving over the game view along X (0) or Y (1), one direction: `true` right or up.
    Motion(u8, bool),
    /// The mouse wheel turning one way in a step: `true` up.
    Wheel(bool),
    /// The mouse itself moving along X (0) or Y (1), signed and unclamped, in about pixels: what a
    /// locked pointer looks around by.
    Delta(u8),
    /// A gesture of the fingers on the view.
    Gesture(Gesture),
    /// An on-screen control (an interface stick or button) by its element name: pressed, or a
    /// stick leaning along X (0) or Y (1) one way (`true` right or up).
    Screen(String, Option<(u8, bool)>),
}

impl Binding {
    /// Reads `key:W`, `mouse:Left`, `mouse:MoveX+` (the pointer moving right; `MoveY-` down),
    /// `mouse:DeltaX` / `mouse:DeltaY`, `mouse:WheelUp` / `mouse:WheelDown`, `pad:South`,
    /// `axis:LeftX+` / `axis:LeftY-`, a gesture (`touch:Tap`, [`GESTURE_NAMES`]) or an on-screen
    /// control (`screen:Jump`, or a stick's lean `screen:Move/X+`).
    pub fn parse(text: &str) -> Result<Self, String> {
        let (kind, name) = text.split_once(':').ok_or_else(|| format!("{text:?}: {BINDING_FORMS}"))?;
        match kind {
            "key" if !name.is_empty() && name.len() <= 32 => Ok(Binding::Key(name.to_owned())),
            "mouse" => match name {
                "Left" => Ok(Binding::Mouse(0)),
                "Right" => Ok(Binding::Mouse(1)),
                "Middle" => Ok(Binding::Mouse(2)),
                "MoveX+" => Ok(Binding::Motion(0, true)),
                "MoveX-" => Ok(Binding::Motion(0, false)),
                "MoveY+" => Ok(Binding::Motion(1, true)),
                "MoveY-" => Ok(Binding::Motion(1, false)),
                "WheelUp" => Ok(Binding::Wheel(true)),
                "WheelDown" => Ok(Binding::Wheel(false)),
                "DeltaX" => Ok(Binding::Delta(0)),
                "DeltaY" => Ok(Binding::Delta(1)),
                _ => Err(format!(
                    "{text:?}: the mouse buttons are Left, Right and Middle, its movement MoveX+, MoveX-, MoveY+ and MoveY- (or DeltaX and DeltaY, signed), and its wheel WheelUp and WheelDown"
                )),
            },
            "pad" => PAD_BUTTONS
                .iter()
                .position(|b| *b == name)
                .map(|i| Binding::Pad(i as u8))
                .ok_or_else(|| format!("{text:?}: gamepad buttons are {}", PAD_BUTTONS.join(", "))),
            "touch" => Gesture::parse(name).map(Binding::Gesture).ok_or_else(|| format!("{text:?}: the gestures are {}", GESTURE_NAMES.join(", "))),
            "screen" => {
                let (control, lean) = match name.rsplit_once('/') {
                    Some((control, "X+")) => (control, Some((0, true))),
                    Some((control, "X-")) => (control, Some((0, false))),
                    Some((control, "Y+")) => (control, Some((1, true))),
                    Some((control, "Y-")) => (control, Some((1, false))),
                    _ => (name, None),
                };
                if control.is_empty() || control.len() > MAX_SCREEN_NAME || control.chars().any(char::is_control) {
                    return Err(format!(
                        "{text:?}: name an on-screen control (an interface stick or button) of at most {MAX_SCREEN_NAME} bytes, and for a stick's lean add /X+, /X-, /Y+ or /Y-"
                    ));
                }
                Ok(Binding::Screen(control.to_owned(), lean))
            }
            "axis" => {
                let (axis, positive) = match name.strip_suffix('+') {
                    Some(axis) => (axis, true),
                    None => (name.strip_suffix('-').ok_or_else(|| format!("{text:?}: end an axis with + or -"))?, false),
                };
                PAD_AXES
                    .iter()
                    .position(|a| *a == axis)
                    .map(|i| Binding::Axis(i as u8, positive))
                    .ok_or_else(|| format!("{text:?}: gamepad axes are {}", PAD_AXES.join(", ")))
            }
            _ => Err(format!("{text:?}: {BINDING_FORMS}")),
        }
    }

    /// How far this binding is pressed now, from 0 to 1; a `Delta` binding reads the mouse's own
    /// motion instead, signed and unclamped.
    pub fn value(&self, input: &Input) -> f32 {
        match self {
            Binding::Key(name) => f32::from(u8::from(input.keys.contains(name))),
            Binding::Mouse(b) => f32::from((input.buttons >> b) & 1),
            Binding::Pad(b) => input.pad.map_or(0.0, |p| f32::from(u8::from((p.buttons >> b) & 1 == 1))),
            Binding::Axis(a, positive) => input.pad.map_or(0.0, |p| {
                let v = p.axes.get(usize::from(*a)).copied().unwrap_or(0.0);
                let v = if *positive { v } else { -v };
                if v < STICK_DEAD_ZONE { 0.0 } else { ((v - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE)).min(1.0) }
            }),
            Binding::Motion(..) => (self.moved(input) / MOTION_FULL).min(1.0),
            Binding::Wheel(up) => {
                let turned = if *up { input.wheel } else { -input.wheel };
                f32::from(u8::from(turned > 0.0))
            }
            Binding::Delta(axis) => input.motion_raw.get(usize::from(*axis)).copied().filter(|v| v.is_finite()).unwrap_or(0.0),
            Binding::Gesture(gesture) => {
                let g = &input.gestures;
                let flag = |on: bool| f32::from(u8::from(on));
                let share = |v: f32, full: f32| if v.is_finite() { (v / full).clamp(0.0, 1.0) } else { 0.0 };
                match gesture {
                    Gesture::Touching => flag(!input.touches.is_empty()),
                    Gesture::Tap => flag(g.tap),
                    Gesture::DoubleTap => flag(g.double_tap),
                    Gesture::LongPress => flag(g.long_press),
                    Gesture::Swipe(way) => flag(g.swipe == Some(*way)),
                    Gesture::Drag(..) => (self.moved(input) / MOTION_FULL).min(1.0),
                    Gesture::Pinch(out) => share(if *out { g.pinch - 1.0 } else { 1.0 - g.pinch }, PINCH_FULL),
                    Gesture::Rotate(left) => share(if *left { g.rotate } else { -g.rotate }, ROTATE_FULL),
                }
            }
            Binding::Screen(name, lean) => input.screen.get(name).map_or(0.0, |control| match lean {
                None => f32::from(u8::from(control.pressed)),
                Some((axis, positive)) => {
                    let v = control.value.get(usize::from(*axis)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                    (if *positive { v } else { -v }).clamp(0.0, 1.0)
                }
            }),
        }
    }

    /// The binding as written in an Input Map (`key:W`, `axis:LeftX+`): what [`Binding::parse`] reads.
    pub fn text(&self) -> String {
        let sign = |positive: bool| if positive { '+' } else { '-' };
        let xy = |axis: u8| if axis == 0 { 'X' } else { 'Y' };
        match self {
            Binding::Key(name) => format!("key:{name}"),
            Binding::Mouse(b) => format!("mouse:{}", ["Left", "Right", "Middle"].get(usize::from(*b)).copied().unwrap_or("Left")),
            Binding::Pad(b) => format!("pad:{}", PAD_BUTTONS.get(usize::from(*b)).copied().unwrap_or("South")),
            Binding::Axis(a, positive) => format!("axis:{}{}", PAD_AXES.get(usize::from(*a)).copied().unwrap_or("LeftX"), sign(*positive)),
            Binding::Motion(axis, positive) => format!("mouse:Move{}{}", xy(*axis), sign(*positive)),
            Binding::Wheel(up) => format!("mouse:Wheel{}", if *up { "Up" } else { "Down" }),
            Binding::Delta(axis) => format!("mouse:Delta{}", xy(*axis)),
            Binding::Gesture(gesture) => {
                let name = GESTURE_NAMES.iter().find(|n| Gesture::parse(n) == Some(*gesture)).copied().unwrap_or("Tap");
                format!("touch:{name}")
            }
            Binding::Screen(name, None) => format!("screen:{name}"),
            Binding::Screen(name, Some((axis, positive))) => format!("screen:{name}/{}{}", xy(*axis), sign(*positive)),
        }
    }

    /// The binding as a player reads it in a game's menu: `Space`, `Left Mouse Button`, `Left
    /// Stick Up`, `Gamepad South`, `Double Tap`.
    pub fn label(&self) -> String {
        let way = |axis: u8, positive: bool| match (axis, positive) {
            (0, true) => "Right",
            (0, false) => "Left",
            (_, true) => "Up",
            (_, false) => "Down",
        };
        match self {
            Binding::Key(name) => match name.strip_prefix("Arrow") {
                Some(way) if !way.is_empty() => format!("{way} Arrow"),
                _ => name.clone(),
            },
            Binding::Mouse(b) => format!("{} Mouse Button", ["Left", "Right", "Middle"].get(usize::from(*b)).copied().unwrap_or("Left")),
            Binding::Pad(b) => {
                let name = PAD_BUTTONS.get(usize::from(*b)).copied().unwrap_or("South");
                match name {
                    "Up" | "Down" | "Left" | "Right" => format!("D-Pad {name}"),
                    "LeftBumper" => "Left Bumper".to_owned(),
                    "RightBumper" => "Right Bumper".to_owned(),
                    "LeftTrigger" => "Left Trigger".to_owned(),
                    "RightTrigger" => "Right Trigger".to_owned(),
                    "LeftStick" => "Left Stick Press".to_owned(),
                    "RightStick" => "Right Stick Press".to_owned(),
                    other => format!("Gamepad {other}"),
                }
            }
            Binding::Axis(a, positive) => match *a {
                0..=3 => format!("{} Stick {}", if *a < 2 { "Left" } else { "Right" }, way(a % 2, *positive)),
                4 => "Left Trigger".to_owned(),
                _ => "Right Trigger".to_owned(),
            },
            Binding::Motion(axis, positive) => format!("Mouse {}", way(*axis, *positive)),
            Binding::Wheel(up) => format!("Wheel {}", if *up { "Up" } else { "Down" }),
            Binding::Delta(axis) => format!("Mouse {}", if *axis == 0 { "X" } else { "Y" }),
            Binding::Gesture(gesture) => match gesture {
                Gesture::Touching => "Touch".to_owned(),
                Gesture::Tap => "Tap".to_owned(),
                Gesture::DoubleTap => "Double Tap".to_owned(),
                Gesture::LongPress => "Long Press".to_owned(),
                Gesture::Swipe(s) => format!("Swipe {}", ["Left", "Right", "Up", "Down"][(*s as usize).saturating_sub(1).min(3)]),
                Gesture::Drag(axis, positive) => format!("Drag {}", way(*axis, *positive)),
                Gesture::Pinch(out) => if *out { "Pinch Out" } else { "Pinch In" }.to_owned(),
                Gesture::Rotate(left) => if *left { "Turn Left" } else { "Turn Right" }.to_owned(),
            },
            Binding::Screen(name, None) => format!("On-Screen {name}"),
            Binding::Screen(name, Some((axis, positive))) => format!("On-Screen {name} {}", way(*axis, *positive)),
        }
    }

    /// How far the pointer moved this step in the bound direction, in the pointer's units; 0 for
    /// other bindings.
    pub fn moved(&self, input: &Input) -> f32 {
        let (along, axis, positive) = match self {
            Binding::Motion(axis, positive) => (input.motion, axis, positive),
            Binding::Gesture(Gesture::Drag(axis, positive)) => (input.gestures.drag, axis, positive),
            _ => return 0.0,
        };
        let v = along.get(usize::from(*axis)).copied().unwrap_or(0.0);
        let v = if *positive { v } else { -v };
        if v.is_finite() { v.max(0.0) } else { 0.0 }
    }
}

/// How an action reports itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    /// 1 in the one step it goes down, else 0: a jump, a shot.
    Trigger,
    /// 1 from the step it goes down for as long as it is held, else 0.
    #[default]
    Held,
    /// How far it is pressed, 0 to 1 (a stick or trigger leans part way): walking, steering.
    Value,
}

/// One action of an input map: `map/action`, its kind and what presses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub map: String,
    pub name: String,
    pub kind: ActionKind,
    pub bindings: Vec<Binding>,
}

impl Action {
    /// `map/action`.
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.map, self.name)
    }

    /// The strongest of its bindings, 0 to 1.
    fn raw(&self, input: &Input) -> f32 {
        // The binding that reads farthest from 0: the most pressed, or a mouse delta either way.
        self.bindings.iter().map(|b| b.value(input)).fold(0.0, |far, v| if v.abs() > far.abs() { v } else { far })
    }
}

/// Whether `name` is 1 to 64 letters, digits or `_`.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// An action as written: its name, its kind, and its bindings as text (`key:W`).
pub type ActionSpec = (String, ActionKind, Vec<String>);
/// A map as written: its name and its actions.
pub type MapSpec = (String, Vec<ActionSpec>);

/// The actions of an Input Map asset, checked and sorted into maps. One map is active at a time;
/// `start` is the one a game starts with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputMaps {
    actions: Vec<Action>,
    maps: Vec<String>,
    start: String,
    touch: crate::touch::TouchSettings,
}

impl InputMaps {
    /// Maps, each named and holding its actions (name, kind, binding texts). `start` names the
    /// first active map; empty for the first map. Refuses bad or repeated names, unknown bindings,
    /// and too many of any.
    pub fn new(list: &[MapSpec], start: &str) -> Result<Self, String> {
        if list.len() > MAX_MAPS {
            return Err(format!("an Input Map may have at most {MAX_MAPS} maps"));
        }
        if list.iter().map(|(_, actions)| actions.len()).sum::<usize>() > MAX_ACTIONS {
            return Err(format!("an Input Map may have at most {MAX_ACTIONS} actions"));
        }
        let mut actions = Vec::new();
        let mut maps: Vec<String> = Vec::new();
        for (map, list) in list {
            if !is_name(map) {
                return Err(format!("map name {map:?} must be 1 to 64 letters, digits or _"));
            }
            if maps.contains(map) {
                return Err(format!("map {map} is named twice"));
            }
            maps.push(map.clone());
            let mut seen = HashSet::new();
            for (name, kind, bindings) in list {
                if !is_name(name) {
                    return Err(format!("action name {name:?} in {map} must be 1 to 64 letters, digits or _"));
                }
                if !seen.insert(name.clone()) {
                    return Err(format!("action {map}/{name} is named twice"));
                }
                if bindings.len() > MAX_BINDINGS {
                    return Err(format!("action {map}/{name} may have at most {MAX_BINDINGS} bindings"));
                }
                let parsed = bindings.iter().map(|b| Binding::parse(b)).collect::<Result<Vec<_>, _>>().map_err(|e| format!("action {map}/{name}: {e}"))?;
                actions.push(Action { map: map.clone(), name: name.clone(), kind: *kind, bindings: parsed });
            }
        }
        let start = if start.is_empty() { maps.first().cloned().unwrap_or_default() } else { start.to_owned() };
        if !maps.is_empty() && !maps.contains(&start) {
            return Err(format!("there is no map {start} to start with; the maps are {}", maps.join(", ")));
        }
        Ok(Self { actions, maps, start, touch: crate::touch::TouchSettings::default() })
    }

    /// These maps with how touch and the mouse stand in for each other.
    #[must_use]
    pub fn with_touch(mut self, touch: crate::touch::TouchSettings) -> Self {
        self.touch = touch;
        self
    }

    /// How touch and the mouse stand in for each other.
    pub fn touch(&self) -> crate::touch::TouchSettings {
        self.touch
    }

    /// The maps, in their order.
    pub fn maps(&self) -> &[String] {
        &self.maps
    }

    /// The map that is active when play starts.
    pub fn start(&self) -> &str {
        &self.start
    }

    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// The action `name` means while `active` is the active map: `map/action` when `map` is
    /// active, or a plain `action` of the active map. Actions of other maps are not active.
    fn find(&self, active: &str, name: &str) -> Option<&Action> {
        let (map, action) = name.split_once('/').unwrap_or((active, name));
        if map != active {
            return None;
        }
        self.actions.iter().find(|a| a.map == map && a.name == action)
    }

    /// The action `name` means for rebinding, whether its map is active or not: `map/action`, or a
    /// plain `action` of the active map, else of the first map that has one.
    pub fn named(&self, active: &str, name: &str) -> Option<&Action> {
        match name.split_once('/') {
            Some((map, action)) => self.actions.iter().find(|a| a.map == map && a.name == action),
            None => self.find(active, name).or_else(|| self.actions.iter().find(|a| a.name == name)),
        }
    }

    /// The actions of the same map as `full` (`map/action`) that share a binding with it, each
    /// with the binding they share, as players read it.
    pub fn conflicts(&self, full: &str) -> Vec<(String, String)> {
        let Some(action) = self.actions.iter().find(|a| a.full_name() == full) else { return Vec::new() };
        let mut out = Vec::new();
        for other in self.actions.iter().filter(|o| o.map == action.map && o.name != action.name) {
            for binding in other.bindings.iter().filter(|b| action.bindings.contains(b)) {
                out.push((other.full_name(), binding.label()));
            }
        }
        out
    }
}

/// A player rebinding an action: which (`map/action`), the place among its bindings the next
/// input takes, and what was held when listening began (left out until let go).
#[derive(Clone, Debug, Default, PartialEq)]
struct Listening {
    action: String,
    slot: usize,
    /// `None` until the first step after listening began.
    held: Option<Vec<String>>,
}

/// What a rebinding set last: the action, the binding (as written) and the actions of its map
/// that share it, each with the binding as players read it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rebound {
    pub action: String,
    pub binding: String,
    pub conflicts: Vec<(String, String)>,
}

/// What a script or the player asks of rebinding.
#[derive(Clone, Debug, PartialEq)]
pub enum RebindAsk {
    /// Listen for the next input for the action, to take the binding at a place (past the last,
    /// a new one).
    Listen(String, usize),
    /// Stop listening.
    Cancel,
    /// Give an action (`None`: every action) its bindings from the Input Map again.
    Reset(Option<String>),
}

/// An Input Map in play: which map is active, and which actions were down in the last step and
/// this one, so a trigger counts only in the step it goes down. Players may change the bindings
/// (rebinding); the Input Map's own stay as the defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputState {
    maps: Arc<InputMaps>,
    defaults: Arc<InputMaps>,
    active: String,
    down_before: HashSet<String>,
    down_now: HashSet<String>,
    listening: Option<Listening>,
    /// Rebinding listened in this step: no action reads until the next.
    quiet: bool,
    /// The bindings changed since [`InputState::take_changed`] was last asked.
    changed: bool,
    rebound: Option<Rebound>,
}

/// The inputs held now, as bindings are written, keys first (by name), then mouse buttons,
/// gamepad buttons and sticks and triggers leaning past half: what rebinding listens for.
fn held_inputs(input: &Input) -> Vec<String> {
    let mut keys: Vec<&String> = input.keys.iter().collect();
    keys.sort();
    let mut out: Vec<String> = keys.into_iter().filter(|k| !k.is_empty() && k.len() <= 32).map(|k| format!("key:{k}")).collect();
    for (bit, name) in ["Left", "Right", "Middle"].iter().enumerate() {
        if (input.buttons >> bit) & 1 == 1 {
            out.push(format!("mouse:{name}"));
        }
    }
    if let Some(pad) = input.pad {
        for (bit, name) in PAD_BUTTONS.iter().enumerate() {
            if (pad.buttons >> bit) & 1 == 1 {
                out.push(format!("pad:{name}"));
            }
        }
        for (axis, v) in PAD_AXES.iter().zip(pad.axes) {
            if v > 0.5 {
                out.push(format!("axis:{axis}+"));
            } else if v < -0.5 {
                out.push(format!("axis:{axis}-"));
            }
        }
    }
    out
}

impl InputState {
    pub fn new(maps: Arc<InputMaps>) -> Self {
        let active = maps.start().to_owned();
        Self { defaults: Arc::clone(&maps), maps, active, ..Self::default() }
    }

    /// The Input Map's own bindings, before players changed any.
    pub fn defaults(&self) -> &InputMaps {
        &self.defaults
    }

    /// The action rebinding listens for (`map/action`), while it listens.
    pub fn listening(&self) -> Option<&str> {
        self.listening.as_ref().map(|l| l.action.as_str())
    }

    /// What the last rebinding set, if one did.
    pub fn rebound(&self) -> Option<&Rebound> {
        self.rebound.as_ref()
    }

    /// Whether the bindings changed since this was last asked (so they are kept).
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// The full name (`map/action`) of the action `name` means for rebinding.
    pub fn resolve(&self, name: &str) -> Option<String> {
        self.maps.named(&self.active, name).map(Action::full_name)
    }

    /// Does what was asked of rebinding; false when the action is unknown, the place is past the
    /// end (or the most bindings an action has), or there was nothing to cancel.
    pub fn rebind(&mut self, ask: &RebindAsk) -> bool {
        match ask {
            RebindAsk::Listen(name, slot) => {
                let Some(action) = self.maps.named(&self.active, name) else { return false };
                if *slot > action.bindings.len() || *slot >= MAX_BINDINGS {
                    return false;
                }
                self.listening = Some(Listening { action: action.full_name(), slot: *slot, held: None });
                true
            }
            RebindAsk::Cancel => self.listening.take().is_some(),
            RebindAsk::Reset(None) => {
                if self.maps != self.defaults {
                    self.maps = Arc::clone(&self.defaults);
                    self.changed = true;
                }
                true
            }
            RebindAsk::Reset(Some(name)) => {
                let Some(full) = self.resolve(name) else { return false };
                let Some(bindings) = self.defaults.actions.iter().find(|a| a.full_name() == full).map(|a| a.bindings.clone()) else { return false };
                self.replace(&full, bindings);
                true
            }
        }
    }

    /// Gives the action `name` these bindings (as written); returns its full name and the actions
    /// of its map that share a binding with it now, or why it cannot.
    pub fn set_bindings(&mut self, name: &str, bindings: &[String]) -> Result<(String, Vec<(String, String)>), String> {
        let full = self.resolve(name).ok_or_else(|| format!("there is no action {name}"))?;
        if bindings.len() > MAX_BINDINGS {
            return Err(format!("an action has at most {MAX_BINDINGS} bindings"));
        }
        let parsed = bindings.iter().map(|b| Binding::parse(b)).collect::<Result<Vec<_>, _>>()?;
        self.replace(&full, parsed);
        let conflicts = self.maps.conflicts(&full);
        Ok((full, conflicts))
    }

    /// Bindings that differ from the Input Map's, by action (`map/action`), as written: what is
    /// kept for the player.
    pub fn overrides(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        self.maps
            .actions
            .iter()
            .filter(|a| self.defaults.actions.iter().find(|d| d.map == a.map && d.name == a.name).is_none_or(|d| d.bindings != a.bindings))
            .map(|a| (a.full_name(), a.bindings.iter().map(Binding::text).collect()))
            .collect()
    }

    fn replace(&mut self, full: &str, bindings: Vec<Binding>) {
        let maps = Arc::make_mut(&mut self.maps);
        if let Some(action) = maps.actions.iter_mut().find(|a| a.full_name() == full)
            && action.bindings != bindings
        {
            action.bindings = bindings;
            self.changed = true;
        }
    }

    /// While listening: takes the first input pressed since listening began as the binding (Esc
    /// cancels instead). Returns whether anything was taken or cancelled.
    fn listen(&mut self, input: &Input) -> bool {
        let Some(listening) = self.listening.as_mut() else { return false };
        let held_now = held_inputs(input);
        let Some(held) = listening.held.as_mut() else {
            listening.held = Some(held_now);
            return false;
        };
        held.retain(|h| held_now.contains(h));
        let Some(fresh) = held_now.into_iter().find(|h| !held.contains(h)) else { return false };
        let Some(listening) = self.listening.take() else { return false };
        if fresh == "key:Escape" {
            return true;
        }
        let Ok(binding) = Binding::parse(&fresh) else { return true };
        let Some(mut bindings) = self.maps.actions.iter().find(|a| a.full_name() == listening.action).map(|a| a.bindings.clone()) else { return true };
        // The same input in another place of this action goes, so it is listed once.
        if let Some(twice) = bindings.iter().position(|b| *b == binding).filter(|i| *i != listening.slot) {
            bindings.remove(twice);
        }
        let slot = listening.slot.min(bindings.len());
        if slot < bindings.len() {
            bindings[slot] = binding;
        } else {
            bindings.push(binding);
        }
        self.replace(&listening.action, bindings);
        let conflicts = self.maps.conflicts(&listening.action);
        self.rebound = Some(Rebound { action: listening.action, binding: fresh, conflicts });
        true
    }

    pub fn maps(&self) -> &InputMaps {
        &self.maps
    }

    /// The active map.
    pub fn active(&self) -> &str {
        &self.active
    }

    /// Makes `map` the active map; false when the asset has no such map.
    pub fn set_active(&mut self, map: &str) -> bool {
        let known = self.maps.maps.iter().any(|m| m == map);
        if known {
            self.active = map.to_owned();
        }
        known
    }

    /// Takes the step's input: which actions of every map are down now. Every map is tracked, so
    /// an action held while its map becomes active does not count as going down then.
    pub fn step(&mut self, input: &Input) {
        let was_listening = self.listening.is_some();
        self.listen(input);
        self.down_before = std::mem::take(&mut self.down_now);
        self.down_now = self.maps.actions.iter().filter(|a| a.raw(input) > 0.5).map(Action::full_name).collect();
        // What is pressed while rebinding, and to rebind, does not also press an action.
        self.quiet = was_listening;
        if was_listening {
            self.down_before.clone_from(&self.down_now);
        }
    }

    /// The action's value now, by its kind: a trigger 1 in the step it went down, held 1 while
    /// down, value how far it is pressed. 0 for an action of an inactive map or an unknown one.
    pub fn value(&self, name: &str, input: &Input) -> f32 {
        let Some(action) = self.answering(name) else { return 0.0 };
        let full = action.full_name();
        match action.kind {
            ActionKind::Value => action.raw(input),
            ActionKind::Held => f32::from(u8::from(self.down_now.contains(&full))),
            ActionKind::Trigger => f32::from(u8::from(self.down_now.contains(&full) && !self.down_before.contains(&full))),
        }
    }

    /// What turns a view by the action: how far its sticks, keys and buttons press it (0 to 1, to
    /// go on at a rate) and how far the pointer moved by its mouse movement bindings this step (to
    /// go by at once). Zeros for an action of an inactive map or an unknown one.
    pub fn turn(&self, name: &str, input: &Input) -> (f32, f32) {
        let Some(action) = self.answering(name) else { return (0.0, 0.0) };
        // A mouse delta is for scripts: it neither presses nor moves the view here.
        let bindings = action.bindings.iter().filter(|b| !matches!(b, Binding::Delta(..)));
        let (moves, presses): (Vec<&Binding>, Vec<&Binding>) = bindings.partition(|b| matches!(b, Binding::Motion(..) | Binding::Gesture(Gesture::Drag(..))));
        let pressed = presses.iter().map(|b| b.value(input)).fold(0.0, f32::max);
        (pressed, moves.iter().map(|b| b.moved(input)).sum())
    }

    /// The active map's action `name`, unless rebinding listens: then no action answers.
    fn answering(&self, name: &str) -> Option<&Action> {
        if self.listening.is_some() || self.quiet {
            return None;
        }
        self.maps.find(&self.active, name)
    }

    /// Whether the active map has the action.
    pub fn knows(&self, name: &str) -> bool {
        self.maps.find(&self.active, name).is_some()
    }

    /// How the action stands, whatever its kind: [`HELD`] while it reads more than half,
    /// [`PRESSED`] in the step it went down, [`RELEASED`] in the step it came up. 0 for an action of
    /// an inactive map or an unknown one.
    pub fn state(&self, name: &str) -> i32 {
        let Some(action) = self.answering(name) else { return 0 };
        let full = action.full_name();
        let (now, before) = (self.down_now.contains(&full), self.down_before.contains(&full));
        let mut state = 0;
        if now {
            state |= HELD;
        }
        if now && !before {
            state |= PRESSED;
        }
        if before && !now {
            state |= RELEASED;
        }
        state
    }

    /// True in the step the action went down, whatever its kind.
    pub fn pressed(&self, name: &str) -> bool {
        self.answering(name).is_some_and(|a| {
            let full = a.full_name();
            self.down_now.contains(&full) && !self.down_before.contains(&full)
        })
    }
}

/// The Input Maps scripts read in play: the project's, and objects' own (an Input Map component).
#[derive(Clone, Debug, Default)]
pub struct InputSet {
    pub project: Option<InputState>,
    pub objects: HashMap<StableId, InputState>,
    /// The Input Map file each object's own map was read from, as its component names it: what a
    /// player's bindings for it are kept by.
    pub assets: HashMap<StableId, String>,
}

impl InputSet {
    /// What an object's scripts read: its own Input Map, else the project's.
    pub fn of(&self, object: StableId) -> Option<&InputState> {
        self.objects.get(&object).or(self.project.as_ref())
    }

    /// Whose Input Map an object's scripts read and rebind: the object itself when it has its own,
    /// else the project's (`None`).
    pub fn owner(&self, object: StableId) -> Option<StableId> {
        self.objects.contains_key(&object).then_some(object)
    }

    /// The project's map (`None`) or an object's own.
    pub fn get_mut(&mut self, object: Option<StableId>) -> Option<&mut InputState> {
        match object {
            Some(id) => self.objects.get_mut(&id),
            None => self.project.as_mut(),
        }
    }

    /// Takes the step's input in every map.
    pub fn step(&mut self, input: &Input) {
        for state in self.project.iter_mut().chain(self.objects.values_mut()) {
            state.step(input);
        }
    }
}

/// The input maps every script of a play session shares; switching a map is seen by all.
pub type SharedInput = Arc<Mutex<InputSet>>;

/// The input maps, also after a script panicked while holding them.
pub fn lock(input: &SharedInput) -> std::sync::MutexGuard<'_, InputSet> {
    input.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{ActionKind, Binding, InputMaps, InputState};
    use crate::{Input, Pad};

    fn maps() -> InputMaps {
        let action = |name: &str, kind, bindings: &[&str]| (name.to_owned(), kind, bindings.iter().map(|b| (*b).to_owned()).collect());
        InputMaps::new(
            &[
                (
                    "Player".to_owned(),
                    vec![
                        action("MoveRight", ActionKind::Value, &["key:D", "axis:LeftX+"]),
                        action("Jump", ActionKind::Trigger, &["key:Space", "pad:South", "mouse:Right"]),
                        action("Fire", ActionKind::Held, &["key:F"]),
                    ],
                ),
                ("Menu".to_owned(), vec![action("Confirm", ActionKind::Trigger, &["key:Space"])]),
            ],
            "",
        )
        .unwrap()
    }

    fn keys(names: &[&str]) -> Input {
        Input { keys: names.iter().map(|k| (*k).to_owned()).collect(), ..Input::default() }
    }

    #[test]
    fn gesture_bindings_read_this_steps_gestures_and_drags_turn_views_like_the_mouse() {
        use crate::touch::{Gestures, Swipe, Touch};
        let read = |text: &str, input: &Input| Binding::parse(text).unwrap().value(input);
        let with = |gestures: Gestures| Input { gestures, ..Input::default() };
        let tapped = with(Gestures { tap: true, ..Gestures::default() });
        assert_eq!((read("touch:Tap", &tapped), read("touch:DoubleTap", &tapped)), (1.0, 0.0));
        let swiped = with(Gestures { swipe: Some(Swipe::Left), ..Gestures::default() });
        assert_eq!((read("touch:SwipeLeft", &swiped), read("touch:SwipeRight", &swiped)), (1.0, 0.0));
        let spread = with(Gestures { pinch: 1.5, rotate: -0.02, ..Gestures::default() });
        assert_eq!((read("touch:PinchOut", &spread), read("touch:PinchIn", &spread)), (1.0, 0.0), "spread far enough counts fully");
        assert!(read("touch:RotateRight", &spread) > 0.0 && read("touch:RotateLeft", &spread) == 0.0, "clockwise is right");
        assert_eq!(read("touch:PinchOut", &Input::default()), 0.0, "no pinch without two fingers");
        let touching = Input { touches: vec![Touch { id: 1, position: [0.0, 0.0] }], ..Input::default() };
        assert_eq!((read("touch:Touching", &touching), read("touch:Touching", &Input::default())), (1.0, 0.0));
        // A drag looks around as far as it went, as mouse movement does.
        let maps = InputMaps::new(&[("Player".to_owned(), vec![("LookRight".to_owned(), ActionKind::Value, vec!["touch:DragX+".to_owned()])])], "").unwrap();
        let state = InputState::new(Arc::new(maps));
        let dragged = with(Gestures { drag: [0.03, 0.0], dragging: true, ..Gestures::default() });
        let (pressed, went) = state.turn("LookRight", &dragged);
        assert!(pressed == 0.0 && (went - 0.03).abs() < 1e-6, "{pressed} {went}");
        assert!(Binding::parse("touch:Wave").is_err());
    }

    #[test]
    fn screen_bindings_read_a_button_held_and_a_stick_leaning_one_way() {
        use crate::ScreenControl;
        let mut input = Input::default();
        input.screen.insert("Jump".to_owned(), ScreenControl { value: [0.0, 0.0], pressed: true });
        input.screen.insert("Pad/Move".to_owned(), ScreenControl { value: [0.6, -1.0], pressed: true });
        let read = |text: &str| Binding::parse(text).unwrap().value(&input);
        assert_eq!(read("screen:Jump"), 1.0);
        assert_eq!(read("screen:Missing"), 0.0, "a control not shown reads nothing");
        assert!((read("screen:Pad/Move/X+") - 0.6).abs() < 1e-6, "a stick inside a part keeps its whole name");
        assert_eq!((read("screen:Pad/Move/X-"), read("screen:Pad/Move/Y-"), read("screen:Pad/Move/Y+")), (0.0, 1.0, 0.0));
        assert!(Binding::parse("screen:").is_err() && Binding::parse(&format!("screen:{}", "x".repeat(80))).is_err());
    }

    #[test]
    fn rebinding_takes_the_next_input_pressed_after_what_was_held_and_esc_cancels() {
        use super::RebindAsk;
        let mut state = InputState::new(Arc::new(maps()));
        assert!(!state.rebind(&RebindAsk::Listen("Nothing".to_owned(), 0)), "an unknown action");
        assert!(!state.rebind(&RebindAsk::Listen("Fire".to_owned(), 2)), "past the place after the last binding");
        assert!(state.rebind(&RebindAsk::Listen("Menu/Confirm".to_owned(), 0)), "an action of a map that is not active");
        assert!(state.rebind(&RebindAsk::Cancel) && !state.rebind(&RebindAsk::Cancel), "cancelled once");
        // Enter is held as listening begins (it chose the menu entry): it is left out until let go.
        assert!(state.rebind(&RebindAsk::Listen("Jump".to_owned(), 0)));
        assert_eq!(state.listening(), Some("Player/Jump"));
        let enter = keys(&["Enter"]);
        state.step(&enter);
        state.step(&enter);
        assert_eq!(state.listening(), Some("Player/Jump"), "a key held from before is not taken");
        assert_eq!(state.value("Fire", &keys(&["F"])), 0.0, "no action answers while listening");
        state.step(&Input::default());
        state.step(&keys(&["K"]));
        assert_eq!(state.listening(), None);
        let rebound = state.rebound().unwrap();
        assert_eq!((rebound.action.as_str(), rebound.binding.as_str()), ("Player/Jump", "key:K"));
        assert!(!state.pressed("Jump"), "the key that rebound it does not also press it");
        let bindings: Vec<String> = state.maps().actions().iter().find(|a| a.name == "Jump").unwrap().bindings.iter().map(super::Binding::text).collect();
        assert_eq!(bindings, ["key:K", "pad:South", "mouse:Right"], "the first place was taken");
        assert!(state.take_changed() && !state.take_changed());
        state.step(&Input::default());
        state.step(&keys(&["K"]));
        assert!(state.pressed("Jump"), "the new key jumps");
        // A gamepad stick leaning, in a new place; Esc cancels another.
        assert!(state.rebind(&RebindAsk::Listen("Fire".to_owned(), 1)));
        state.step(&Input::default());
        state.step(&Input { pad: Some(Pad { axes: [0.0, -0.9, 0.0, 0.0, 0.0, 0.0], buttons: 0 }), ..Input::default() });
        assert_eq!(state.overrides().get("Player/Fire").unwrap(), &["key:F".to_owned(), "axis:LeftY-".to_owned()]);
        assert!(state.rebind(&RebindAsk::Listen("Fire".to_owned(), 0)));
        state.step(&Input::default());
        state.step(&keys(&["Escape"]));
        assert_eq!((state.listening(), state.overrides().get("Player/Fire").map(Vec::len)), (None, Some(2)), "Esc changed nothing");
        // Back to the Input Map's own.
        assert!(state.rebind(&RebindAsk::Reset(Some("Jump".to_owned()))));
        assert!(!state.overrides().contains_key("Player/Jump") && state.overrides().contains_key("Player/Fire"));
        assert!(state.rebind(&RebindAsk::Reset(None)) && state.overrides().is_empty());
    }

    #[test]
    fn bindings_set_by_name_report_the_actions_of_their_map_that_share_them() {
        let mut state = InputState::new(Arc::new(maps()));
        let (full, conflicts) = state.set_bindings("Fire", &["key:Space".to_owned(), "mouse:Right".to_owned()]).unwrap();
        assert_eq!(full, "Player/Fire");
        assert_eq!(
            conflicts,
            [("Player/Jump".to_owned(), "Space".to_owned()), ("Player/Jump".to_owned(), "Right Mouse Button".to_owned())],
            "Menu/Confirm also has Space but is in another map"
        );
        assert!(state.set_bindings("Fire", &["key:".to_owned()]).is_err());
        assert!(state.set_bindings("Nothing", &[]).is_err());
        assert!(state.set_bindings("Fire", &vec!["key:A".to_owned(); 17]).is_err());
    }

    #[test]
    fn every_binding_writes_back_as_it_reads_and_has_a_name_for_players() {
        for text in [
            "key:W",
            "key:ArrowUp",
            "mouse:Left",
            "mouse:Middle",
            "mouse:MoveY-",
            "mouse:WheelDown",
            "mouse:DeltaX",
            "pad:LeftBumper",
            "pad:Up",
            "axis:RightY+",
            "axis:LeftTrigger+",
            "touch:DoubleTap",
            "touch:SwipeDown",
            "touch:DragX-",
            "touch:PinchIn",
            "touch:RotateLeft",
            "screen:Jump",
            "screen:Move/Y-",
        ] {
            let binding = Binding::parse(text).unwrap();
            assert_eq!(binding.text(), text);
            assert!(!binding.label().is_empty() && !binding.label().contains(':'), "{text} reads as {}", binding.label());
        }
        assert_eq!(Binding::parse("key:ArrowUp").unwrap().label(), "Up Arrow");
        assert_eq!(Binding::parse("axis:LeftY-").unwrap().label(), "Left Stick Down");
        for name in super::GESTURE_NAMES {
            assert!(Binding::parse(&format!("touch:{name}")).is_ok(), "{name}");
        }
    }

    #[test]
    fn the_wheel_bindings_read_one_way_each() {
        let (up, down) = (Binding::parse("mouse:WheelUp").unwrap(), Binding::parse("mouse:WheelDown").unwrap());
        let turned = |wheel| Input { wheel, ..Input::default() };
        assert_eq!((up.value(&turned(1.0)), down.value(&turned(1.0))), (1.0, 0.0));
        assert_eq!((up.value(&turned(-0.5)), down.value(&turned(-0.5))), (0.0, 1.0));
        assert_eq!((up.value(&turned(0.0)), down.value(&turned(0.0))), (0.0, 0.0));
        assert!(Binding::parse("mouse:WheelLeft").is_err());
    }

    #[test]
    fn every_kind_of_action_says_when_it_goes_down_stays_held_and_comes_up() {
        use super::{HELD, PRESSED, RELEASED};
        let mut state = InputState::new(Arc::new(maps()));
        for (action, key) in [("Jump", "Space"), ("Fire", "F"), ("MoveRight", "D")] {
            let mut seen = Vec::new();
            for held in [false, true, true, false, false] {
                let pressed = [key];
                state.step(&keys(if held { &pressed } else { &[] }));
                seen.push(state.state(action));
            }
            assert_eq!(seen, [0, HELD | PRESSED, HELD, RELEASED, 0], "{action}");
        }
        assert_eq!(state.state("Menu/Confirm"), 0, "an inactive map's action reads nothing");
    }

    #[test]
    fn bindings_read_keys_buttons_and_sticks_past_the_dead_zone() {
        let mut state = InputState::new(Arc::new(maps()));
        let lean = |x: f32| Input { pad: Some(Pad { axes: [x, 0.0, 0.0, 0.0, 0.0, 0.0], buttons: 0 }), ..Input::default() };
        state.step(&lean(0.1));
        assert_eq!(state.value("MoveRight", &lean(0.1)), 0.0, "inside the dead zone");
        assert!(state.value("MoveRight", &lean(0.6)) > 0.4 && state.value("MoveRight", &lean(-0.6)) == 0.0, "only the bound direction");
        assert!(Binding::parse("pad:Jump").is_err());
        assert!(Binding::parse("axis:LeftX").is_err(), "a direction is needed");
    }

    #[test]
    fn a_mouse_delta_reads_the_mouse_signed_and_unclamped_and_turns_no_view() {
        let maps = InputMaps::new(
            &[("Player".to_owned(), vec![("Look".to_owned(), ActionKind::Value, vec!["mouse:DeltaX".to_owned(), "axis:RightX+".to_owned()])])],
            "",
        )
        .unwrap();
        let state = InputState::new(Arc::new(maps));
        let moved = |x: f32| Input { motion_raw: [x, 7.0], pad: Some(Pad { axes: [0.0, 0.0, 0.5, 0.0, 0.0, 0.0], buttons: 0 }), ..Input::default() };
        assert_eq!(state.value("Look", &moved(-40.0)), -40.0, "leftward, past 1, beats the stick's lean");
        assert_eq!(state.value("Look", &moved(25.0)), 25.0);
        let leaned = state.value("Look", &moved(0.0));
        assert!(leaned > 0.0 && leaned < 1.0, "with the mouse still, the stick reads: {leaned}");
        assert_eq!(Binding::parse("mouse:DeltaY").unwrap().value(&moved(0.0)), 7.0, "DeltaY reads Y");
        assert!(state.turn("Look", &moved(25.0)).0 < 1.0, "a delta presses no view turn: only the stick does");
        assert!(Binding::parse("mouse:DeltaZ").is_err());
    }

    #[test]
    fn mouse_movement_turns_by_how_far_it_went_and_reads_as_a_value_too() {
        let maps = InputMaps::new(
            &[("Player".to_owned(), vec![("LookRight".to_owned(), ActionKind::Value, vec!["mouse:MoveX+".to_owned(), "axis:RightX+".to_owned()])])],
            "",
        )
        .unwrap();
        let mut state = InputState::new(Arc::new(maps));
        let moved = |x: f32| Input { motion: [x, 0.0], ..Input::default() };
        state.step(&moved(0.02));
        let (pressed, went) = state.turn("LookRight", &moved(0.02));
        assert!(pressed == 0.0 && (went - 0.02).abs() < 1e-6, "the movement goes apart from the stick: {pressed} {went}");
        assert_eq!(state.turn("LookRight", &moved(-0.02)).1, 0.0, "only the bound direction");
        assert!(state.value("LookRight", &moved(0.02)) > 0.0 && state.value("LookRight", &moved(1.0)) == 1.0, "as a value it reaches 1 at most");
        assert!(Binding::parse("mouse:MoveZ+").is_err());
    }

    #[test]
    fn a_trigger_counts_once_held_while_down_and_only_the_active_map_answers() {
        let mut state = InputState::new(Arc::new(maps()));
        assert_eq!(state.active(), "Player", "the first map starts");
        let space = keys(&["Space", "F"]);
        state.step(&space);
        assert_eq!(state.value("Player/Jump", &space), 1.0, "a trigger in the step it goes down");
        assert_eq!(state.value("Fire", &space), 1.0, "a plain name is in the active map");
        assert_eq!(state.value("Menu/Confirm", &space), 0.0, "another map's action is not active");
        state.step(&space);
        assert_eq!(state.value("Jump", &space), 0.0, "and not while it stays down");
        assert_eq!(state.value("Fire", &space), 1.0, "held stays on");

        assert!(state.set_active("Menu") && !state.set_active("Nowhere"));
        state.step(&space);
        assert_eq!(state.value("Confirm", &space), 0.0, "held from before the switch, it does not go down now");
        assert_eq!(state.value("Player/Jump", &space), 0.0);
        let idle = Input::default();
        state.step(&idle);
        state.step(&space);
        assert!(state.pressed("Confirm") && state.value("Confirm", &space) == 1.0);
    }

    #[test]
    fn maps_hold_their_own_actions_names_are_unique_and_the_start_map_exists() {
        let map = |map: &str, actions: &[&str]| (map.to_owned(), actions.iter().map(|a| ((*a).to_owned(), ActionKind::Held, Vec::new())).collect::<Vec<_>>());
        assert!(InputMaps::new(&[map("Player", &["Jump/High"])], "").is_err(), "an action name is one name");
        assert!(InputMaps::new(&[map("Pla yer", &["Jump"])], "").is_err());
        assert!(InputMaps::new(&[map("A", &["B", "B"])], "").is_err(), "names are unique in a map");
        assert!(InputMaps::new(&[map("A", &["B"]), map("A", &[])], "").is_err(), "and maps are unique");
        let both = InputMaps::new(&[map("A", &["Jump"]), map("B", &["Jump"])], "B").unwrap();
        assert_eq!(both.start(), "B", "two maps may each have a Jump");
        assert!(InputMaps::new(&[map("A", &["B"])], "C").is_err(), "the starting map exists");
        assert_eq!(InputMaps::new(&[map("A", &["B"]), map("Empty", &[])], "").unwrap().maps(), ["A", "Empty"], "a map may be empty for now");
    }
}

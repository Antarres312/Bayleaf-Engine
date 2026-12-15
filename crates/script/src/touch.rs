//! Touch: the fingers on the game view and the gestures they make (tap, double tap, long press,
//! drag, swipe, pinch and two-finger turn), recognised step by step from the touches the window
//! reports, so scripts and Input Map bindings read gestures rather than raw fingers.
//!
//! Distances are in points (the window's units, about a pixel), so a gesture means the same on a
//! small and a large view; what scripts read is in the pointer's units, -1 to 1 across the view
//! (+Y up).

/// Most fingers followed at once; more are left out until one lifts.
pub const MAX_TOUCHES: usize = 10;
/// How far a finger may wander, in points, and still tap or press long.
pub const TAP_SLOP: f32 = 12.0;
/// Longest a tap may last, in seconds.
pub const TAP_TIME: f64 = 0.3;
/// Longest from the end of one tap to the end of the next for a double tap, in seconds, and how
/// far apart they may be, in points.
pub const DOUBLE_TAP_TIME: f64 = 0.35;
pub const DOUBLE_TAP_SLOP: f32 = 40.0;
/// How long a finger rests for a long press, in seconds.
pub const LONG_PRESS_TIME: f64 = 0.5;
/// How far, in points, and how quickly, in seconds, a finger must go for a swipe.
pub const SWIPE_DISTANCE: f32 = 60.0;
pub const SWIPE_TIME: f64 = 0.5;

/// One finger on the game view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// The finger's number while it is down, from 1; a finger put down later gets a new one.
    pub id: u32,
    /// Where it is, from -1 to 1 across the view (x right, y up).
    pub position: [f32; 2],
}

/// Which way a swipe went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swipe {
    Left = 1,
    Right = 2,
    Up = 3,
    Down = 4,
}

/// What the fingers did in one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gestures {
    /// A finger tapped (down and up quickly, without moving).
    pub tap: bool,
    /// A second tap came soon after the first, near it.
    pub double_tap: bool,
    /// A finger has rested without moving long enough (once per press).
    pub long_press: bool,
    /// A finger swept quickly across the view and lifted.
    pub swipe: Option<Swipe>,
    /// One finger drags: how far it moved in this step, in the view's units (+Y up).
    pub drag: [f32; 2],
    /// Whether one finger is dragging now.
    pub dragging: bool,
    /// Two fingers: how far apart they are now over how far they were at the last step (above 1
    /// spreading, below 1 pinching; 1 when they did not change or there are not two).
    pub pinch: f32,
    /// Two fingers: how far they turned in this step, in radians, counterclockwise positive.
    pub rotate: f32,
    /// Where this step's gesture is, in the view's units: the tap, the long press, where the swipe
    /// started, the dragging finger, or between two fingers.
    pub at: Option<[f32; 2]>,
}

impl Default for Gestures {
    fn default() -> Self {
        Self { tap: false, double_tap: false, long_press: false, swipe: None, drag: [0.0; 2], dragging: false, pinch: 1.0, rotate: 0.0, at: None }
    }
}

/// What happened to a finger, as the window reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Start,
    Move,
    End,
    /// The system took the finger back (a call came in); no gesture ends with it.
    Cancel,
}

/// One report of a finger: the window's number for it, what happened, and where, in points from
/// the view's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchEvent {
    pub finger: u64,
    pub phase: Phase,
    pub position: [f32; 2],
}

/// How touch and the mouse stand in for each other (an Input Map's `touch` settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TouchSettings {
    /// A finger also moves the pointer and holds the left mouse button, so a game made for the
    /// mouse works on a touch screen.
    #[serde(default = "yes")]
    pub mouse_from_touch: bool,
    /// The left mouse button and the pointer act as one finger, so touch games can be tried with
    /// a mouse.
    #[serde(default)]
    pub touch_from_mouse: bool,
}

fn yes() -> bool {
    true
}

impl Default for TouchSettings {
    fn default() -> Self {
        Self { mouse_from_touch: true, touch_from_mouse: false }
    }
}

#[derive(Clone, Debug)]
struct Finger {
    /// The window's number for it.
    finger: u64,
    id: u32,
    start: [f32; 2],
    started: f64,
    now: [f32; 2],
    /// Where it was at the last step.
    before: [f32; 2],
    /// It went farther than [`TAP_SLOP`] from where it started.
    moved: bool,
    /// It was down with another finger, so it neither taps nor swipes.
    shared: bool,
    long_pressed: bool,
}

/// Follows the fingers from step to step and tells the gestures they make.
#[derive(Clone, Debug, Default)]
pub struct GestureTracker {
    fingers: Vec<Finger>,
    time: f64,
    next_id: u32,
    /// The last tap: when it ended and where, for a double tap.
    last_tap: Option<(f64, [f32; 2])>,
    /// The two fingers' spread and angle at the last step.
    pair: Option<(u32, u32, f32, f32)>,
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl GestureTracker {
    /// The fingers down now, in the view's units for a view `view` points wide and high.
    pub fn touches(&self, view: [f32; 2]) -> Vec<Touch> {
        self.fingers.iter().map(|f| Touch { id: f.id, position: to_view(f.now, view) }).collect()
    }

    /// Lifts every finger without a gesture (play stopped, the window lost them).
    pub fn clear(&mut self) {
        self.fingers.clear();
        self.pair = None;
    }

    /// Takes a step of `dt` seconds with the reports since the last one, over a view `view` points
    /// wide and high, and returns what the fingers did.
    pub fn step(&mut self, events: &[TouchEvent], view: [f32; 2], dt: f32) -> Gestures {
        let view = [view[0].max(1.0), view[1].max(1.0)];
        if dt.is_finite() && dt > 0.0 {
            self.time += f64::from(dt);
        }
        let mut out = Gestures::default();
        for finger in &mut self.fingers {
            finger.before = finger.now;
        }
        for event in events {
            if !event.position.iter().all(|v| v.is_finite()) {
                continue;
            }
            let found = self.fingers.iter().position(|f| f.finger == event.finger);
            match (event.phase, found) {
                (Phase::Start, None) if self.fingers.len() < MAX_TOUCHES => {
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    let shared = !self.fingers.is_empty();
                    for other in &mut self.fingers {
                        other.shared = true;
                    }
                    self.fingers.push(Finger {
                        finger: event.finger,
                        id: self.next_id,
                        start: event.position,
                        started: self.time,
                        now: event.position,
                        before: event.position,
                        moved: false,
                        shared,
                        long_pressed: false,
                    });
                }
                (Phase::Start | Phase::Move, Some(i)) => {
                    let finger = &mut self.fingers[i];
                    finger.now = event.position;
                    if distance(finger.start, finger.now) > TAP_SLOP {
                        finger.moved = true;
                    }
                }
                (Phase::End, Some(i)) => {
                    let mut finger = self.fingers.remove(i);
                    finger.now = event.position;
                    if distance(finger.start, finger.now) > TAP_SLOP {
                        finger.moved = true;
                    }
                    self.ended(&finger, view, &mut out);
                }
                (Phase::Cancel, Some(i)) => {
                    self.fingers.remove(i);
                }
                _ => {}
            }
        }
        // Long presses: one finger resting long enough, once.
        if let [finger] = self.fingers.as_mut_slice()
            && !finger.moved
            && !finger.shared
            && !finger.long_pressed
            && self.time - finger.started >= LONG_PRESS_TIME
        {
            finger.long_pressed = true;
            out.long_press = true;
            out.at = Some(to_view(finger.now, view));
        }
        match self.fingers.as_slice() {
            [finger] if finger.moved && !finger.shared => {
                let (now, before) = (to_view(finger.now, view), to_view(finger.before, view));
                out.drag = [now[0] - before[0], now[1] - before[1]];
                out.dragging = true;
                out.at = out.at.or(Some(now));
                self.pair = None;
            }
            [a, b, ..] => {
                let spread = distance(a.now, b.now);
                let angle = (b.now[1] - a.now[1]).atan2(b.now[0] - a.now[0]);
                if let Some((ia, ib, spread_before, angle_before)) = self.pair
                    && ia == a.id
                    && ib == b.id
                {
                    if spread_before > 1.0 && spread > 1.0 {
                        out.pinch = spread / spread_before;
                    }
                    // Points go down the view, so a turn on the screen counterclockwise is a
                    // smaller angle here.
                    let mut turned = angle_before - angle;
                    while turned > std::f32::consts::PI {
                        turned -= std::f32::consts::TAU;
                    }
                    while turned < -std::f32::consts::PI {
                        turned += std::f32::consts::TAU;
                    }
                    out.rotate = turned;
                }
                self.pair = Some((a.id, b.id, spread, angle));
                let middle = [(a.now[0] + b.now[0]) / 2.0, (a.now[1] + b.now[1]) / 2.0];
                out.at = out.at.or(Some(to_view(middle, view)));
            }
            _ => self.pair = None,
        }
        out
    }

    /// A finger lifted: a tap, a double tap or a swipe, when it made one.
    fn ended(&mut self, finger: &Finger, view: [f32; 2], out: &mut Gestures) {
        if finger.shared {
            return;
        }
        let held = self.time - finger.started;
        if !finger.moved && !finger.long_pressed && held <= TAP_TIME {
            out.tap = true;
            out.at = Some(to_view(finger.now, view));
            match self.last_tap {
                Some((when, place)) if self.time - when <= DOUBLE_TAP_TIME && distance(place, finger.now) <= DOUBLE_TAP_SLOP => {
                    out.double_tap = true;
                    self.last_tap = None;
                }
                _ => self.last_tap = Some((self.time, finger.now)),
            }
            return;
        }
        let (dx, dy) = (finger.now[0] - finger.start[0], finger.now[1] - finger.start[1]);
        if finger.moved && held <= SWIPE_TIME && dx.hypot(dy) >= SWIPE_DISTANCE {
            // Points go down the view.
            out.swipe = Some(if dx.abs() >= dy.abs() {
                if dx > 0.0 { Swipe::Right } else { Swipe::Left }
            } else if dy > 0.0 {
                Swipe::Down
            } else {
                Swipe::Up
            });
            out.at = Some(to_view(finger.start, view));
        }
    }
}

/// What `gesture(kind)` reads (`docs/script-abi.md`): 0 tap, 1 double tap, 2 long press (each 1 in
/// the step it happens), 3 the swipe's way (1 left, 2 right, 3 up, 4 down; 0 none), 4 and 5 the
/// drag's motion along X and Y, 6 the pinch (1 none), 7 the turn in radians, 8 whether one finger
/// drags. 0 for another kind.
pub fn gesture_value(gestures: &Gestures, kind: i32) -> f32 {
    let flag = |on: bool| f32::from(u8::from(on));
    match kind {
        0 => flag(gestures.tap),
        1 => flag(gestures.double_tap),
        2 => flag(gestures.long_press),
        3 => gestures.swipe.map_or(0.0, |s| f32::from(s as u8)),
        4 => gestures.drag[0],
        5 => gestures.drag[1],
        6 => gestures.pinch,
        7 => gestures.rotate,
        8 => flag(gestures.dragging),
        _ => 0.0,
    }
}

/// Points from the view's top left corner to the view's units, -1 to 1 (+Y up).
fn to_view(point: [f32; 2], view: [f32; 2]) -> [f32; 2] {
    [point[0] / view[0] * 2.0 - 1.0, 1.0 - point[1] / view[1] * 2.0]
}

#[cfg(test)]
mod tests {
    use super::{GestureTracker, LONG_PRESS_TIME, Phase, Swipe, TouchEvent};

    const VIEW: [f32; 2] = [800.0, 600.0];
    const STEP: f32 = 1.0 / 60.0;

    fn at(finger: u64, phase: Phase, x: f32, y: f32) -> TouchEvent {
        TouchEvent { finger, phase, position: [x, y] }
    }

    #[test]
    fn a_quick_still_touch_taps_and_a_second_soon_after_double_taps() {
        let mut tracker = GestureTracker::default();
        assert!(!tracker.step(&[at(1, Phase::Start, 400.0, 300.0)], VIEW, STEP).tap, "a tap is told when the finger lifts");
        let first = tracker.step(&[at(1, Phase::End, 403.0, 301.0)], VIEW, STEP);
        assert!(first.tap && !first.double_tap);
        let place = first.at.unwrap();
        assert!(place[0].abs() < 0.05 && place[1].abs() < 0.05, "the middle of the view is near 0, 0: {place:?}");
        tracker.step(&[at(7, Phase::Start, 405.0, 298.0)], VIEW, STEP);
        let second = tracker.step(&[at(7, Phase::End, 405.0, 298.0)], VIEW, STEP);
        assert!(second.tap && second.double_tap);
        // A third tap starts a new pair.
        tracker.step(&[at(8, Phase::Start, 405.0, 298.0)], VIEW, STEP);
        assert!(!tracker.step(&[at(8, Phase::End, 405.0, 298.0)], VIEW, STEP).double_tap);
    }

    #[test]
    fn a_touch_that_moves_or_lasts_is_no_tap() {
        let mut tracker = GestureTracker::default();
        tracker.step(&[at(1, Phase::Start, 100.0, 100.0)], VIEW, STEP);
        tracker.step(&[at(1, Phase::Move, 130.0, 100.0)], VIEW, STEP);
        assert!(!tracker.step(&[at(1, Phase::End, 100.0, 100.0)], VIEW, STEP).tap, "a finger that went past the slop and came back drags");
        tracker.step(&[at(2, Phase::Start, 100.0, 100.0)], VIEW, STEP);
        for _ in 0..30 {
            tracker.step(&[], VIEW, STEP);
        }
        assert!(!tracker.step(&[at(2, Phase::End, 100.0, 100.0)], VIEW, STEP).tap, "half a second is too long for a tap");
        // Within the slop it is still a tap.
        tracker.step(&[at(3, Phase::Start, 100.0, 100.0)], VIEW, STEP);
        tracker.step(&[at(3, Phase::Move, 108.0, 104.0)], VIEW, STEP);
        assert!(tracker.step(&[at(3, Phase::End, 108.0, 104.0)], VIEW, STEP).tap);
    }

    #[test]
    fn resting_long_enough_presses_long_once() {
        let mut tracker = GestureTracker::default();
        tracker.step(&[at(1, Phase::Start, 200.0, 200.0)], VIEW, STEP);
        let mut presses = 0;
        let mut seconds = 0.0;
        while seconds < LONG_PRESS_TIME * 3.0 {
            seconds += f64::from(STEP);
            if tracker.step(&[], VIEW, STEP).long_press {
                presses += 1;
                assert!(seconds >= LONG_PRESS_TIME - f64::from(STEP) * 2.0, "not before its time: {seconds}");
            }
        }
        assert_eq!(presses, 1);
        assert!(!tracker.step(&[at(1, Phase::End, 200.0, 200.0)], VIEW, STEP).tap, "a long press does not also tap");
    }

    #[test]
    fn one_finger_drags_by_how_far_it_moved_and_a_quick_sweep_swipes() {
        let mut tracker = GestureTracker::default();
        tracker.step(&[at(1, Phase::Start, 400.0, 300.0)], VIEW, STEP);
        let small = tracker.step(&[at(1, Phase::Move, 405.0, 300.0)], VIEW, STEP);
        assert!(!small.dragging, "a move within the slop is no drag yet");
        let drag = tracker.step(&[at(1, Phase::Move, 480.0, 300.0)], VIEW, STEP);
        assert!(drag.dragging && drag.drag[0] > 0.0 && drag.drag[1].abs() < 1e-6, "dragging right: {:?}", drag.drag);
        let up = tracker.step(&[at(1, Phase::Move, 480.0, 260.0)], VIEW, STEP);
        assert!(up.drag[1] > 0.0 && up.drag[0].abs() < 1e-6, "up the screen is +Y: {:?}", up.drag);
        let still = tracker.step(&[], VIEW, STEP);
        assert!(still.dragging && still.drag == [0.0, 0.0], "a resting dragging finger moves by nothing");
        let swiped = tracker.step(&[at(1, Phase::End, 480.0, 260.0)], VIEW, STEP);
        assert_eq!(swiped.swipe, Some(Swipe::Right), "mostly right");
        // Slowly across is no swipe.
        tracker.step(&[at(2, Phase::Start, 400.0, 300.0)], VIEW, STEP);
        tracker.step(&[at(2, Phase::Move, 400.0, 500.0)], VIEW, STEP);
        for _ in 0..60 {
            tracker.step(&[], VIEW, STEP);
        }
        assert_eq!(tracker.step(&[at(2, Phase::End, 400.0, 500.0)], VIEW, STEP).swipe, None);
        tracker.step(&[at(3, Phase::Start, 400.0, 300.0)], VIEW, STEP);
        assert_eq!(tracker.step(&[at(3, Phase::End, 400.0, 150.0)], VIEW, STEP).swipe, Some(Swipe::Up));
    }

    #[test]
    fn two_fingers_pinch_by_their_spread_and_turn_by_their_angle() {
        let mut tracker = GestureTracker::default();
        tracker.step(&[at(1, Phase::Start, 300.0, 300.0), at(2, Phase::Start, 500.0, 300.0)], VIEW, STEP);
        let apart = tracker.step(&[at(1, Phase::Move, 250.0, 300.0), at(2, Phase::Move, 550.0, 300.0)], VIEW, STEP);
        assert!((apart.pinch - 1.5).abs() < 1e-4, "200 points apart, then 300: {}", apart.pinch);
        assert!(apart.rotate.abs() < 1e-6);
        assert!(!apart.dragging, "two fingers do not drag");
        let together = tracker.step(&[at(1, Phase::Move, 325.0, 300.0), at(2, Phase::Move, 475.0, 300.0)], VIEW, STEP);
        assert!(together.pinch < 1.0, "closer together pinches: {}", together.pinch);
        // The second finger goes up the screen around the first: counterclockwise.
        let turned = tracker.step(&[at(2, Phase::Move, 325.0 + 150.0 * 0.5_f32.sqrt(), 300.0 - 150.0 * 0.5_f32.sqrt())], VIEW, STEP);
        assert!((turned.rotate - std::f32::consts::FRAC_PI_4).abs() < 1e-3, "a quarter of a half turn: {}", turned.rotate);
        assert!((turned.pinch - 1.0).abs() < 1e-3, "the same spread");
        let lifted = tracker.step(&[at(1, Phase::End, 325.0, 300.0), at(2, Phase::End, 400.0, 300.0)], VIEW, STEP);
        assert!(!lifted.tap && lifted.swipe.is_none(), "fingers that were down together neither tap nor swipe");
    }

    #[test]
    fn fingers_keep_their_numbers_and_cancelled_ones_make_nothing() {
        let mut tracker = GestureTracker::default();
        tracker.step(&[at(40, Phase::Start, 0.0, 0.0), at(41, Phase::Start, 800.0, 600.0)], VIEW, STEP);
        let touches = tracker.touches(VIEW);
        assert_eq!(touches.len(), 2);
        assert!(touches[0].id != touches[1].id && touches.iter().all(|t| t.id >= 1));
        assert_eq!(touches[0].position, [-1.0, 1.0], "the top left corner");
        assert_eq!(touches[1].position, [1.0, -1.0], "the bottom right corner");
        tracker.step(&[at(41, Phase::Cancel, 800.0, 600.0)], VIEW, STEP);
        assert_eq!(tracker.touches(VIEW).len(), 1);
        let ended = tracker.step(&[at(40, Phase::End, 0.0, 0.0)], VIEW, STEP);
        assert!(!ended.tap, "it was down with another finger");
        assert!(tracker.touches(VIEW).is_empty());
        // Numbers that are not finite are left out.
        tracker.step(&[at(5, Phase::Start, f32::NAN, 0.0)], VIEW, STEP);
        assert!(tracker.touches(VIEW).is_empty());
    }
}

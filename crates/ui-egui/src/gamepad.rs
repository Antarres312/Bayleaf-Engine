//! The first connected gamepad, read with gilrs, in the form scripts see it, and its vibration
//! where the system lets it vibrate: force feedback through gilrs (Windows, and Linux for gamepads
//! that offer it), and in the web player the browser's own gamepad vibration where the browser
//! offers it; not macOS.

use bayleaf_engine::script::{PAD_BUTTONS, Pad};
use gilrs::{Axis, Button};

/// Gamepad buttons in the order of [`PAD_BUTTONS`].
const BUTTONS: [Button; 16] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::LeftTrigger2,
    Button::RightTrigger2,
    Button::Select,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
];

/// Reads gamepads. The system is opened the first time one is asked for, so a session that never
/// plays never opens it; when it cannot be opened, there is no gamepad.
#[derive(Default)]
pub struct Gamepads {
    gilrs: Option<Option<gilrs::Gilrs>>,
    /// The gamepad last read, when it can vibrate here.
    vibrating_pad: Option<gilrs::GamepadId>,
    /// The vibration playing: it stops when dropped.
    effect: Option<gilrs::ff::Effect>,
    /// In the web player: whether the browser can vibrate the gamepad last read.
    web_vibrates: bool,
}

/// The longest vibration played, in milliseconds.
const MAX_VIBRATION_MS: f32 = 10_000.0;

/// A vibration as asked: the strong (low) and weak (high) motors' strengths, 0 to 1, and how long
/// in milliseconds, at most [`MAX_VIBRATION_MS`]. `None` when it stops instead (no strength, or no time).
fn rumble(strong: f32, weak: f32, seconds: f32) -> Option<(f32, f32, u32)> {
    let strength = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let (strong, weak) = (strength(strong), strength(weak));
    let seconds = if seconds.is_finite() { seconds } else { 0.0 };
    let ms = (seconds.clamp(0.0, MAX_VIBRATION_MS / 1000.0) * 1000.0).round() as u32;
    (ms > 0 && (strong > 0.0 || weak > 0.0)).then_some((strong, weak, ms))
}

/// The browser's gamepad vibration (the Gamepad API's vibration actuator and its two-motor
/// effect), reached through `web-sys` and `js-sys`: no script of our own runs in the page.
#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::{JsCast, JsValue};

    fn get(of: &JsValue, key: &str) -> Option<JsValue> {
        js_sys::Reflect::get(of, &JsValue::from_str(key)).ok().filter(|v| !v.is_null() && !v.is_undefined())
    }

    /// The vibration actuator of the first connected gamepad, when the browser offers one.
    pub(super) fn actuator() -> Option<JsValue> {
        let pads = web_sys::window()?.navigator().get_gamepads().ok()?;
        let pad = pads.iter().find(|p| !p.is_null() && !p.is_undefined() && get(p, "connected").and_then(|c| c.as_bool()).unwrap_or(false))?;
        let actuator = get(&pad, "vibrationActuator")?;
        get(&actuator, "playEffect")?;
        Some(actuator)
    }

    /// Plays a two-motor vibration on the first connected gamepad; whether the browser took it.
    pub(super) fn play(strong: f32, weak: f32, ms: u32) -> bool {
        let Some(actuator) = actuator() else { return false };
        let Some(play) = get(&actuator, "playEffect").and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return false };
        let params = js_sys::Object::new();
        let set = |key: &str, value: f64| js_sys::Reflect::set(&params, &JsValue::from_str(key), &JsValue::from_f64(value)).is_ok();
        let made =
            set("startDelay", 0.0) && set("duration", f64::from(ms)) && set("strongMagnitude", f64::from(strong)) && set("weakMagnitude", f64::from(weak));
        made && play.call2(&actuator, &JsValue::from_str("dual-rumble"), &params).is_ok()
    }

    /// Stops a vibration playing on the first connected gamepad.
    pub(super) fn stop() {
        if let Some(actuator) = actuator()
            && let Some(reset) = get(&actuator, "reset").and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        {
            let _ = reset.call0(&actuator);
        }
    }
}

impl Gamepads {
    /// The first connected gamepad now, or `None`.
    pub fn read(&mut self) -> Option<Pad> {
        self.vibrating_pad = None;
        #[cfg(target_arch = "wasm32")]
        {
            self.web_vibrates = web::actuator().is_some();
        }
        let gilrs = self.gilrs.get_or_insert_with(|| gilrs::Gilrs::new().ok()).as_mut()?;
        // Events must be taken for the state to stay current.
        while gilrs.next_event().is_some() {}
        let (id, pad) = gilrs.gamepads().find(|(_, g)| g.is_connected())?;
        if pad.is_ff_supported() {
            self.vibrating_pad = Some(id);
        }
        let trigger = |b: Button| pad.button_data(b).map_or(0.0, gilrs::ev::state::ButtonData::value);
        let axes = [
            pad.value(Axis::LeftStickX),
            pad.value(Axis::LeftStickY),
            pad.value(Axis::RightStickX),
            pad.value(Axis::RightStickY),
            trigger(Button::LeftTrigger2),
            trigger(Button::RightTrigger2),
        ];
        let buttons = BUTTONS.iter().enumerate().filter(|(_, b)| pad.is_pressed(**b)).fold(0u32, |bits, (i, _)| bits | (1 << i));
        debug_assert_eq!(BUTTONS.len(), PAD_BUTTONS.len());
        Some(Pad { axes, buttons })
    }

    /// Whether the gamepad last read can vibrate here.
    pub fn can_vibrate(&self) -> bool {
        self.vibrating_pad.is_some() || self.web_vibrates
    }

    /// Vibrates the gamepad last read: its strong (low) and weak (high) motors, each 0 to 1, for
    /// `seconds`, in place of a vibration playing. Strengths of 0 or no time stop it. Returns
    /// whether it vibrates (or stopped, as asked); false when it cannot vibrate here.
    pub fn vibrate(&mut self, strong: f32, weak: f32, seconds: f32) -> bool {
        self.effect = None;
        let asked = rumble(strong, weak, seconds);
        #[cfg(target_arch = "wasm32")]
        if self.web_vibrates {
            return match asked {
                Some((strong, weak, ms)) => web::play(strong, weak, ms),
                None => {
                    web::stop();
                    true
                }
            };
        }
        let (Some(id), Some(Some(gilrs))) = (self.vibrating_pad, self.gilrs.as_mut()) else { return false };
        let Some((strong, weak, ms)) = asked else { return true };
        let strength = |v: f32| (v * f32::from(u16::MAX)).round() as u16;
        let (strong, weak) = (strength(strong), strength(weak));
        let time = gilrs::ff::Ticks::from_ms(ms);
        let scheduling = gilrs::ff::Replay { after: gilrs::ff::Ticks::from_ms(0), play_for: time, with_delay: gilrs::ff::Ticks::from_ms(0) };
        let effect = gilrs::ff::EffectBuilder::new()
            .add_effect(gilrs::ff::BaseEffect { kind: gilrs::ff::BaseEffectType::Strong { magnitude: strong }, scheduling, ..Default::default() })
            .add_effect(gilrs::ff::BaseEffect { kind: gilrs::ff::BaseEffectType::Weak { magnitude: weak }, scheduling, ..Default::default() })
            .gamepads(&[id])
            .repeat(gilrs::ff::Repeat::For(time))
            .finish(gilrs);
        match effect {
            Ok(effect) if effect.play().is_ok() => {
                self.effect = Some(effect);
                true
            }
            _ => false,
        }
    }

    /// Stops a vibration playing.
    pub fn stop_vibrating(&mut self) {
        self.effect = None;
        #[cfg(target_arch = "wasm32")]
        if self.web_vibrates {
            web::stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rumble;

    #[test]
    fn a_vibration_keeps_its_strengths_and_time_in_range_and_none_of_either_stops_it() {
        let (strong, weak, ms) = rumble(2.0, -1.0, 30.0).expect("a strong motor at full");
        assert!(strong <= 1.0 && weak == 0.0, "strengths are 0 to 1: {strong} {weak}");
        let (_, _, short) = rumble(0.5, 0.5, 0.25).unwrap();
        assert!(short < ms, "a longer time plays longer, up to the longest: {short} {ms}");
        assert!(rumble(0.0, 0.0, 1.0).is_none() && rumble(1.0, 1.0, 0.0).is_none(), "no strength or no time stops it");
        assert!(rumble(f32::NAN, 0.0, 1.0).is_none() && rumble(1.0, 0.0, f32::NAN).is_none(), "what is not a number does nothing");
    }
}

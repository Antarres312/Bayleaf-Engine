//! The first connected gamepad, read with gilrs, in the form scripts see it, and its vibration
//! where the system lets it vibrate (force feedback through gilrs: Windows, and Linux for gamepads
//! that offer it; not the web or macOS).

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
}

/// The longest vibration played, in milliseconds.
const MAX_VIBRATION_MS: f32 = 10_000.0;

impl Gamepads {
    /// The first connected gamepad now, or `None`.
    pub fn read(&mut self) -> Option<Pad> {
        self.vibrating_pad = None;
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
        self.vibrating_pad.is_some()
    }

    /// Vibrates the gamepad last read: its strong (low) and weak (high) motors, each 0 to 1, for
    /// `seconds`, in place of a vibration playing. Strengths of 0 or no time stop it. Returns
    /// whether it vibrates (or stopped, as asked); false when it cannot vibrate here.
    pub fn vibrate(&mut self, strong: f32, weak: f32, seconds: f32) -> bool {
        self.effect = None;
        let (Some(id), Some(Some(gilrs))) = (self.vibrating_pad, self.gilrs.as_mut()) else { return false };
        let strength = |v: f32| (v.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
        let (strong, weak) = (strength(strong), strength(weak));
        let ms = (seconds.clamp(0.0, MAX_VIBRATION_MS / 1000.0) * 1000.0).round() as u32;
        if ms == 0 || (strong == 0 && weak == 0) {
            return true;
        }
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
    }
}

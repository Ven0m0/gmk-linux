//! General binding schema and validation.
//!
//! A binding connects one physical input to one virtual output. The schema
//! mirrors the twelve binding combinations in the Windows driver while staying
//! declarative: multiple entries may share an input, and their outputs combine
//! the same way the Windows driver combines them (buttons are ORed, axes and
//! triggers are added and clamped, keys are reference-counted).

pub mod engine;

pub use engine::{BindingSet, DesiredOutput, GamepadCapabilities, GamepadState, InputState, KeyboardState};

use serde::Deserialize;

use crate::keys::Key;
use crate::mapping::stick::ResponseCurve;

/// Upper bound on the number of binding entries accepted from one profile.
pub const MAX_BINDINGS: usize = 64;

/// Upper bound on distinct keyboard keys one profile may emit.
pub const MAX_KEYBOARD_KEYS: usize = 64;

/// Physical button inputs, in the Windows driver's bit order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonInput {
    Up,
    Down,
    Left,
    Right,
    Start,
    Back,
    LeftThumb,
    RightThumb,
    LeftBumper,
    RightBumper,
    Xbox,
    Reserved,
    A,
    B,
    X,
    Y,
}

impl ButtonInput {
    /// Zero-based bit in the two-byte report field.
    pub const fn bit(self) -> u8 {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::Left => 2,
            Self::Right => 3,
            Self::Start => 4,
            Self::Back => 5,
            Self::LeftThumb => 6,
            Self::RightThumb => 7,
            Self::LeftBumper => 8,
            Self::RightBumper => 9,
            Self::Xbox => 10,
            Self::Reserved => 11,
            Self::A => 12,
            Self::B => 13,
            Self::X => 14,
            Self::Y => 15,
        }
    }

    /// One-based HID usage, matching `protocol::Buttons::is_pressed`.
    pub const fn usage(self) -> u8 {
        self.bit() + 1
    }
}

/// Virtual gamepad buttons. The set is the standard Linux gamepad layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadButton {
    A,
    B,
    X,
    Y,
    Start,
    Back,
    Xbox,
    LeftThumb,
    RightThumb,
    LeftBumper,
    RightBumper,
    Up,
    Down,
    Left,
    Right,
}

impl GamepadButton {
    /// Bit in [`crate::bindings::engine::GamepadState::buttons`].
    pub const fn bit(self) -> u16 {
        1 << match self {
            Self::A => 0,
            Self::B => 1,
            Self::X => 2,
            Self::Y => 3,
            Self::Start => 4,
            Self::Back => 5,
            Self::Xbox => 6,
            Self::LeftThumb => 7,
            Self::RightThumb => 8,
            Self::LeftBumper => 9,
            Self::RightBumper => 10,
            Self::Up => 11,
            Self::Down => 12,
            Self::Left => 13,
            Self::Right => 14,
        }
    }
}

/// Physical stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoystickInput {
    Left,
    Right,
}

/// Physical analog trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerInput {
    Left,
    Right,
}

/// Axis selector. Positive Y is up, matching the Windows driver's convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    XPositive,
    XNegative,
    YPositive,
    YNegative,
}

impl Axis {
    /// Projects a mapped Linux vector (X right, Y down) onto this axis.
    pub fn value(self, x: f32, y: f32) -> f32 {
        match self {
            Self::XPositive => x,
            Self::XNegative => -x,
            Self::YPositive => -y,
            Self::YNegative => y,
        }
    }

    /// Converts one signed magnitude into a gamepad X/Y delta.
    ///
    /// `YPositive` means up, so it subtracts from the Linux Y-down axis.
    pub fn delta(self, value: i16) -> (i16, i16) {
        match self {
            Self::XPositive => (value, 0),
            Self::XNegative => (value.saturating_neg(), 0),
            Self::YPositive => (0, value.saturating_neg()),
            Self::YNegative => (0, value),
        }
    }
}

/// One physical input and its per-binding processing settings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BindingSource {
    Button {
        button: ButtonInput,
    },
    Joystick {
        joystick: JoystickInput,
        /// Required for button, trigger, and single-axis targets; omitted for
        /// whole-stick and four-direction targets.
        #[serde(default)]
        axis: Option<Axis>,
        #[serde(default)]
        rotation_deg: f64,
        #[serde(default = "default_deadzone")]
        deadzone: f64,
        #[serde(default)]
        response: ResponseCurve,
        #[serde(default)]
        snap76: bool,
        #[serde(default = "default_snap76_intensity")]
        snap76_intensity: u32,
        #[serde(default)]
        invert_x: bool,
        #[serde(default)]
        invert_y: bool,
    },
    Trigger {
        trigger: TriggerInput,
        #[serde(default = "default_deadzone")]
        deadzone: f64,
        #[serde(default)]
        response: ResponseCurve,
    },
}

/// One virtual output.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BindingTarget {
    Button {
        button: GamepadButton,
    },
    /// Whole stick: both axes, using radial deadzone and response.
    Joystick {
        joystick: JoystickInput,
    },
    /// One stick axis, used by button and trigger sources.
    JoystickAxis {
        joystick: JoystickInput,
        axis: Axis,
    },
    Trigger {
        trigger: TriggerInput,
    },
    /// One or more keys pressed together.
    Keyboard {
        keys: Vec<Key>,
    },
    /// Four direction keys derived from a whole stick.
    Directions {
        left: Key,
        up: Key,
        right: Key,
        down: Key,
    },
}

/// One declarative binding.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BindingConfig {
    pub source: BindingSource,
    pub target: BindingTarget,
}

const fn default_deadzone() -> f64 {
    0.10
}

const fn default_snap76_intensity() -> u32 {
    20
}

/// Validates binding compatibility and per-binding limits.
pub fn validate(bindings: &[BindingConfig]) -> Result<(), String> {
    if bindings.len() > MAX_BINDINGS {
        return Err(format!(
            "at most {MAX_BINDINGS} bindings are supported, got {}",
            bindings.len()
        ));
    }

    let mut keys: Vec<Key> = Vec::new();

    for (index, binding) in bindings.iter().enumerate() {
        let prefix = format!("bindings[{index}]");
        validate_source(&prefix, &binding.source)?;
        validate_target(&prefix, &binding.target)?;
        validate_combination(&prefix, &binding.source, &binding.target)?;

        match &binding.target {
            BindingTarget::Keyboard { keys: target_keys } => {
                if target_keys.is_empty() {
                    return Err(format!("{prefix}.target.keys must not be empty"));
                }
                for key in target_keys {
                    push_unique(&mut keys, *key);
                }
            }
            BindingTarget::Directions { left, up, right, down } => {
                for key in [left, up, right, down] {
                    push_unique(&mut keys, *key);
                }
            }
            _ => {}
        }
    }

    if keys.len() > MAX_KEYBOARD_KEYS {
        return Err(format!(
            "at most {MAX_KEYBOARD_KEYS} distinct keyboard keys are supported, got {}",
            keys.len()
        ));
    }

    Ok(())
}

fn validate_source(prefix: &str, source: &BindingSource) -> Result<(), String> {
    match source {
        BindingSource::Button { .. } => Ok(()),
        BindingSource::Joystick {
            rotation_deg,
            deadzone,
            snap76_intensity,
            ..
        } => {
            if !rotation_deg.is_finite() || !(-360.0..=360.0).contains(rotation_deg) {
                return Err(format!(
                    "{prefix}.source.rotation_deg must be finite and within -360..=360, got {rotation_deg}"
                ));
            }
            if !deadzone.is_finite() || !(0.0..=1.0).contains(deadzone) {
                return Err(format!(
                    "{prefix}.source.deadzone must be finite and within 0.0..=1.0, got {deadzone}"
                ));
            }
            if *snap76_intensity > 100 {
                return Err(format!(
                    "{prefix}.source.snap76_intensity must be within 0..=100, got {snap76_intensity}"
                ));
            }
            Ok(())
        }
        BindingSource::Trigger { deadzone, .. } => {
            if !deadzone.is_finite() || !(0.0..=1.0).contains(deadzone) {
                return Err(format!(
                    "{prefix}.source.deadzone must be finite and within 0.0..=1.0, got {deadzone}"
                ));
            }
            Ok(())
        }
    }
}

fn validate_target(prefix: &str, target: &BindingTarget) -> Result<(), String> {
    match target {
        BindingTarget::Keyboard { keys } => {
            let mut seen: Vec<Key> = Vec::new();
            for key in keys {
                if seen.contains(key) {
                    return Err(format!("{prefix}.target.keys contains '{key}' more than once"));
                }
                seen.push(*key);
            }
            Ok(())
        }
        BindingTarget::Directions { left, up, right, down } => {
            let keys = [*left, *up, *right, *down];
            for (index, key) in keys.iter().enumerate() {
                if keys[index + 1..].contains(key) {
                    return Err(format!(
                        "{prefix}.target direction keys must be distinct; '{key}' is repeated"
                    ));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_combination(prefix: &str, source: &BindingSource, target: &BindingTarget) -> Result<(), String> {
    let joystick_axis = match source {
        BindingSource::Joystick { axis, .. } => Some(*axis),
        _ => None,
    };

    match target {
        BindingTarget::Joystick { .. } | BindingTarget::Directions { .. } => match source {
            BindingSource::Joystick { axis: None, .. } => Ok(()),
            BindingSource::Joystick { axis: Some(_), .. } => Err(format!(
                "{prefix}.source.axis must be omitted for whole-stick and directions targets"
            )),
            _ => Err(format!(
                "{prefix}: only a joystick source can drive a whole stick or direction keys"
            )),
        },
        BindingTarget::Button { .. } | BindingTarget::JoystickAxis { .. } | BindingTarget::Trigger { .. } => {
            match joystick_axis {
                Some(None) => Err(format!("{prefix}.source.axis is required for this target")),
                _ => Ok(()),
            }
        }
        BindingTarget::Keyboard { .. } => match source {
            BindingSource::Joystick { .. } => {
                Err(format!("{prefix}: use a directions target to map a joystick to keys"))
            }
            _ => Ok(()),
        },
    }
}

fn push_unique(keys: &mut Vec<Key>, key: Key) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Key;

    fn button(button: ButtonInput) -> BindingSource {
        BindingSource::Button { button }
    }

    fn joystick(axis: Option<Axis>) -> BindingSource {
        BindingSource::Joystick {
            joystick: JoystickInput::Left,
            axis,
            rotation_deg: 0.0,
            deadzone: 0.1,
            response: ResponseCurve::Linear,
            snap76: false,
            snap76_intensity: 20,
            invert_x: false,
            invert_y: false,
        }
    }

    fn binding(source: BindingSource, target: BindingTarget) -> BindingConfig {
        BindingConfig { source, target }
    }

    #[test]
    fn accepts_all_twelve_combinations() {
        let bindings = vec![
            binding(
                button(ButtonInput::A),
                BindingTarget::Button {
                    button: GamepadButton::A,
                },
            ),
            binding(
                button(ButtonInput::A),
                BindingTarget::JoystickAxis {
                    joystick: JoystickInput::Left,
                    axis: Axis::XPositive,
                },
            ),
            binding(
                button(ButtonInput::A),
                BindingTarget::Trigger {
                    trigger: TriggerInput::Left,
                },
            ),
            binding(
                button(ButtonInput::A),
                BindingTarget::Keyboard { keys: vec![Key::SPACE] },
            ),
            binding(
                joystick(Some(Axis::XPositive)),
                BindingTarget::Button {
                    button: GamepadButton::A,
                },
            ),
            binding(
                joystick(None),
                BindingTarget::Joystick {
                    joystick: JoystickInput::Left,
                },
            ),
            binding(
                joystick(Some(Axis::YPositive)),
                BindingTarget::Trigger {
                    trigger: TriggerInput::Right,
                },
            ),
            binding(
                joystick(None),
                BindingTarget::Directions {
                    left: Key::A,
                    up: Key::W,
                    right: Key::D,
                    down: Key::S,
                },
            ),
            binding(
                BindingSource::Trigger {
                    trigger: TriggerInput::Left,
                    deadzone: 0.5,
                    response: ResponseCurve::Linear,
                },
                BindingTarget::Button {
                    button: GamepadButton::B,
                },
            ),
            binding(
                BindingSource::Trigger {
                    trigger: TriggerInput::Left,
                    deadzone: 0.5,
                    response: ResponseCurve::Linear,
                },
                BindingTarget::JoystickAxis {
                    joystick: JoystickInput::Right,
                    axis: Axis::YNegative,
                },
            ),
            binding(
                BindingSource::Trigger {
                    trigger: TriggerInput::Left,
                    deadzone: 0.5,
                    response: ResponseCurve::Linear,
                },
                BindingTarget::Trigger {
                    trigger: TriggerInput::Right,
                },
            ),
            binding(
                BindingSource::Trigger {
                    trigger: TriggerInput::Left,
                    deadzone: 0.5,
                    response: ResponseCurve::Linear,
                },
                BindingTarget::Keyboard { keys: vec![Key::SPACE] },
            ),
        ];
        validate(&bindings).expect("all twelve combinations should validate");
    }

    #[test]
    fn requires_an_axis_for_single_axis_targets() {
        let bindings = [binding(
            joystick(None),
            BindingTarget::Button {
                button: GamepadButton::A,
            },
        )];
        assert!(validate(&bindings).unwrap_err().contains("axis is required"));
    }

    #[test]
    fn rejects_axis_for_whole_stick_targets() {
        let bindings = [binding(
            joystick(Some(Axis::XPositive)),
            BindingTarget::Joystick {
                joystick: JoystickInput::Left,
            },
        )];
        assert!(validate(&bindings).unwrap_err().contains("must be omitted"));
    }

    #[test]
    fn rejects_joystick_to_keyboard_without_directions() {
        let bindings = [binding(
            joystick(None),
            BindingTarget::Keyboard { keys: vec![Key::SPACE] },
        )];
        assert!(validate(&bindings).unwrap_err().contains("directions target"));
    }

    #[test]
    fn rejects_duplicate_keys_within_one_target() {
        let bindings = [binding(
            button(ButtonInput::A),
            BindingTarget::Keyboard {
                keys: vec![Key::SPACE, Key::SPACE],
            },
        )];
        assert!(validate(&bindings).unwrap_err().contains("more than once"));
    }

    #[test]
    fn rejects_duplicate_direction_keys() {
        let bindings = [binding(
            joystick(None),
            BindingTarget::Directions {
                left: Key::A,
                up: Key::W,
                right: Key::D,
                down: Key::A,
            },
        )];
        assert!(validate(&bindings).unwrap_err().contains("distinct"));
    }

    #[test]
    fn rejects_bad_source_settings() {
        let mut source = joystick(Some(Axis::XPositive));
        if let BindingSource::Joystick {
            rotation_deg,
            deadzone,
            snap76_intensity,
            ..
        } = &mut source
        {
            *rotation_deg = 361.0;
            *deadzone = 1.5;
            *snap76_intensity = 101;
        }
        let bindings = [binding(
            source,
            BindingTarget::Button {
                button: GamepadButton::A,
            },
        )];
        assert!(validate(&bindings).is_err());
    }
}

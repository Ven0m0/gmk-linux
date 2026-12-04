//! Compiled binding engine.
//!
//! The engine is allocation-free after construction: every binding is resolved
//! to indices and precomputed trigonometry once, and each report produces a
//! fixed-size desired output that the uinput layer diffs against its previous
//! state.

use crate::keys::Key;
use crate::mapping::stick::{ResponseCurve, StickMapper, StickOutput, StickSettings, apply_response, axis_to_i16};
use crate::protocol::{Buttons, Report};

use super::{
    Axis, BindingConfig, BindingSource, BindingTarget, GamepadButton, JoystickInput, MAX_KEYBOARD_KEYS, TriggerInput,
    validate,
};

/// One decoded input sample in the engine's coordinate system.
///
/// `left_y` and `right_y` are Linux Y-down. The right stick and triggers use
/// the byte positions the Windows driver treats as rightX/rightY/leftTrigger/
/// rightTrigger, even though the HID descriptor names those fields Z/Rx/Ry/Rz.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputState {
    pub buttons: Buttons,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl InputState {
    /// Interprets a decoded report the same way the Windows driver does.
    pub const fn from_report(report: &Report) -> Self {
        Self {
            buttons: report.buttons,
            left_x: report.x,
            left_y: report.y,
            right_x: report.z,
            right_y: report.rx,
            left_trigger: report.ry,
            right_trigger: report.rz,
        }
    }

    const fn stick(self, joystick: JoystickInput) -> (i16, i16) {
        match joystick {
            JoystickInput::Left => (self.left_x, self.left_y),
            JoystickInput::Right => (self.right_x, self.right_y),
        }
    }

    const fn trigger(self, trigger: TriggerInput) -> u8 {
        match trigger {
            TriggerInput::Left => self.left_trigger,
            TriggerInput::Right => self.right_trigger,
        }
    }
}

/// Desired virtual gamepad state. Axes are Linux Y-down; triggers are 0..=255.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GamepadState {
    pub buttons: u16,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl GamepadState {
    pub const fn button(self, button: GamepadButton) -> bool {
        self.buttons & button.bit() != 0
    }
}

/// Desired keyboard state as reference counts per configured key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardState {
    counts: [u16; MAX_KEYBOARD_KEYS],
    len: usize,
}

impl Default for KeyboardState {
    fn default() -> Self {
        Self {
            counts: [0; MAX_KEYBOARD_KEYS],
            len: 0,
        }
    }
}

impl KeyboardState {
    pub fn new(len: usize) -> Self {
        assert!(len <= MAX_KEYBOARD_KEYS, "keyboard state exceeds MAX_KEYBOARD_KEYS");
        Self {
            counts: [0; MAX_KEYBOARD_KEYS],
            len,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_pressed(&self, index: usize) -> bool {
        self.counts.get(index).is_some_and(|count| *count > 0)
    }

    pub fn count(&self, index: usize) -> u16 {
        self.counts.get(index).copied().unwrap_or(0)
    }
}

/// Desired output for one report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DesiredOutput {
    pub gamepad: GamepadState,
    pub keyboard: KeyboardState,
}

/// Controls a profile can actually produce, used to advertise only those
/// capabilities on the virtual device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamepadCapabilities {
    pub buttons: Vec<GamepadButton>,
    pub left_x: bool,
    pub left_y: bool,
    pub right_x: bool,
    pub right_y: bool,
    pub left_trigger: bool,
    pub right_trigger: bool,
}

impl GamepadCapabilities {
    fn add_button(&mut self, button: GamepadButton) {
        if !self.buttons.contains(&button) {
            self.buttons.push(button);
        }
    }

    fn add_axis(&mut self, joystick: JoystickInput, axis: Axis) {
        match (joystick, axis) {
            (JoystickInput::Left, Axis::XPositive | Axis::XNegative) => self.left_x = true,
            (JoystickInput::Left, Axis::YPositive | Axis::YNegative) => self.left_y = true,
            (JoystickInput::Right, Axis::XPositive | Axis::XNegative) => self.right_x = true,
            (JoystickInput::Right, Axis::YPositive | Axis::YNegative) => self.right_y = true,
        }
    }

    fn add_joystick(&mut self, joystick: JoystickInput) {
        self.add_axis(joystick, Axis::XPositive);
        self.add_axis(joystick, Axis::YPositive);
    }

    fn add_trigger(&mut self, trigger: TriggerInput) {
        match trigger {
            TriggerInput::Left => self.left_trigger = true,
            TriggerInput::Right => self.right_trigger = true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum CompiledSource {
    Button {
        usage: u8,
    },
    JoystickStick {
        joystick: JoystickInput,
        mapper: StickMapper,
    },
    JoystickAxis {
        joystick: JoystickInput,
        mapper: StickMapper,
        axis: Axis,
    },
    Trigger {
        trigger: TriggerInput,
        deadzone: f32,
        response: ResponseCurve,
    },
}

#[derive(Debug, Clone)]
enum CompiledTarget {
    Button(GamepadButton),
    Joystick(JoystickInput),
    JoystickAxis(JoystickInput, Axis),
    Trigger(TriggerInput),
    Keyboard(Vec<usize>),
    Directions {
        left: usize,
        up: usize,
        right: usize,
        down: usize,
    },
}

#[derive(Debug, Clone)]
struct CompiledBinding {
    source: CompiledSource,
    target: CompiledTarget,
}

/// A validated, compiled set of bindings.
#[derive(Debug, Clone)]
pub struct BindingSet {
    bindings: Vec<CompiledBinding>,
    keys: Vec<Key>,
    capabilities: GamepadCapabilities,
    gamepad_targets: bool,
    keyboard_targets: bool,
}

impl BindingSet {
    /// Validates and compiles a binding list.
    pub fn compile(bindings: &[BindingConfig]) -> Result<Self, String> {
        validate(bindings)?;
        let keys = collect_keys(bindings);

        let mut compiled = Vec::with_capacity(bindings.len());
        let mut capabilities = GamepadCapabilities::default();
        let mut gamepad_targets = false;
        let mut keyboard_targets = false;

        for binding in bindings {
            let target = compile_target(&binding.target, &keys);
            update_capabilities(&mut capabilities, &target, &mut gamepad_targets, &mut keyboard_targets);
            let source = compile_source(&binding.source, &binding.target);
            compiled.push(CompiledBinding { source, target });
        }

        Ok(Self {
            bindings: compiled,
            keys,
            capabilities,
            gamepad_targets,
            keyboard_targets,
        })
    }

    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    pub fn capabilities(&self) -> &GamepadCapabilities {
        &self.capabilities
    }

    pub const fn has_gamepad_targets(&self) -> bool {
        self.gamepad_targets
    }

    pub const fn has_keyboard_targets(&self) -> bool {
        self.keyboard_targets
    }

    /// Applies every binding to one input sample.
    pub fn apply(&self, input: &InputState) -> DesiredOutput {
        let mut gamepad = GamepadState::default();
        let mut keyboard = KeyboardState::new(self.keys.len());

        for binding in &self.bindings {
            match (&binding.source, &binding.target) {
                (CompiledSource::Button { usage }, CompiledTarget::Button(button)) => {
                    if input.buttons.is_pressed(*usage) {
                        gamepad.buttons |= button.bit();
                    }
                }
                (CompiledSource::Button { usage }, CompiledTarget::JoystickAxis(joystick, axis)) => {
                    if input.buttons.is_pressed(*usage) {
                        add_axis(&mut gamepad, *joystick, *axis, i16::MAX);
                    }
                }
                (CompiledSource::Button { usage }, CompiledTarget::Trigger(trigger)) => {
                    if input.buttons.is_pressed(*usage) {
                        add_trigger(&mut gamepad, *trigger, u8::MAX);
                    }
                }
                (CompiledSource::Button { usage }, CompiledTarget::Keyboard(indices)) => {
                    if input.buttons.is_pressed(*usage) {
                        add_keys(&mut keyboard, indices);
                    }
                }
                (CompiledSource::JoystickStick { joystick, mapper }, CompiledTarget::Joystick(output)) => {
                    let (x, y) = input.stick(*joystick);
                    add_stick(&mut gamepad, *output, mapper.map(x, y));
                }
                (
                    CompiledSource::JoystickStick { joystick, mapper },
                    CompiledTarget::Directions { left, up, right, down },
                ) => {
                    let (x, y) = input.stick(*joystick);
                    let mapped = mapper.map_rotated(x, y);
                    let deadzone = mapper.settings().deadzone as f32;
                    if -mapped.x > deadzone {
                        add_key(&mut keyboard, *left);
                    }
                    if -mapped.y > deadzone {
                        add_key(&mut keyboard, *up);
                    }
                    if mapped.x > deadzone {
                        add_key(&mut keyboard, *right);
                    }
                    if mapped.y > deadzone {
                        add_key(&mut keyboard, *down);
                    }
                }
                (CompiledSource::JoystickAxis { joystick, mapper, axis }, CompiledTarget::Button(button)) => {
                    let (x, y) = input.stick(*joystick);
                    let mapped = mapper.map_rotated(x, y);
                    if axis.value(mapped.x, mapped.y) > mapper.settings().deadzone as f32 {
                        gamepad.buttons |= button.bit();
                    }
                }
                (
                    CompiledSource::JoystickAxis { joystick, mapper, axis },
                    CompiledTarget::JoystickAxis(output, output_axis),
                ) => {
                    let (x, y) = input.stick(*joystick);
                    let mapped = mapper.map_rotated(x, y);
                    let value = axis.value(mapped.x, mapped.y);
                    if value > mapper.settings().deadzone as f32 {
                        add_axis(
                            &mut gamepad,
                            *output,
                            *output_axis,
                            axis_to_i16(mapper.apply_response(value)),
                        );
                    }
                }
                (CompiledSource::JoystickAxis { joystick, mapper, axis }, CompiledTarget::Trigger(trigger)) => {
                    let (x, y) = input.stick(*joystick);
                    let mapped = mapper.map_rotated(x, y);
                    let value = axis.value(mapped.x, mapped.y);
                    if value > mapper.settings().deadzone as f32 {
                        add_trigger(&mut gamepad, *trigger, normalized_to_u8(mapper.apply_response(value)));
                    }
                }
                (
                    CompiledSource::Trigger {
                        trigger: input_trigger,
                        deadzone,
                        response: _,
                    },
                    CompiledTarget::Button(button),
                ) => {
                    if normalized_trigger(input.trigger(*input_trigger)) > *deadzone {
                        gamepad.buttons |= button.bit();
                    }
                }
                (
                    CompiledSource::Trigger {
                        trigger: input_trigger,
                        deadzone,
                        response,
                    },
                    CompiledTarget::JoystickAxis(joystick, axis),
                ) => {
                    let value = normalized_trigger(input.trigger(*input_trigger));
                    if value > *deadzone {
                        add_axis(
                            &mut gamepad,
                            *joystick,
                            *axis,
                            axis_to_i16(apply_response(value, *response)),
                        );
                    }
                }
                (
                    CompiledSource::Trigger {
                        trigger: input_trigger,
                        response,
                        ..
                    },
                    CompiledTarget::Trigger(trigger),
                ) => {
                    let value = normalized_trigger(input.trigger(*input_trigger));
                    add_trigger(
                        &mut gamepad,
                        *trigger,
                        normalized_to_u8(apply_response(value, *response)),
                    );
                }
                (
                    CompiledSource::Trigger {
                        trigger: input_trigger,
                        deadzone,
                        ..
                    },
                    CompiledTarget::Keyboard(indices),
                ) => {
                    if normalized_trigger(input.trigger(*input_trigger)) > *deadzone {
                        add_keys(&mut keyboard, indices);
                    }
                }
                // Validation rejects every remaining combination.
                _ => {}
            }
        }

        DesiredOutput { gamepad, keyboard }
    }
}

fn collect_keys(bindings: &[BindingConfig]) -> Vec<Key> {
    let mut keys = Vec::new();
    for binding in bindings {
        match &binding.target {
            BindingTarget::Keyboard { keys: target_keys } => {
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
    keys
}

fn push_unique(keys: &mut Vec<Key>, key: Key) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

fn compile_source(source: &BindingSource, target: &BindingTarget) -> CompiledSource {
    match source {
        BindingSource::Button { button } => CompiledSource::Button { usage: button.usage() },
        BindingSource::Joystick {
            joystick,
            axis,
            rotation_deg,
            deadzone,
            response,
            snap76,
            snap76_intensity,
            invert_x,
            invert_y,
        } => {
            let mapper = StickMapper::new(StickSettings {
                rotation_deg: *rotation_deg,
                deadzone: *deadzone,
                response: *response,
                snap76: *snap76,
                snap76_intensity: *snap76_intensity,
                invert_x: *invert_x,
                invert_y: *invert_y,
            });

            match target {
                BindingTarget::Joystick { .. } | BindingTarget::Directions { .. } => CompiledSource::JoystickStick {
                    joystick: *joystick,
                    mapper,
                },
                _ => CompiledSource::JoystickAxis {
                    joystick: *joystick,
                    mapper,
                    axis: axis.expect("validation requires an axis for this target"),
                },
            }
        }
        BindingSource::Trigger {
            trigger,
            deadzone,
            response,
        } => CompiledSource::Trigger {
            trigger: *trigger,
            deadzone: *deadzone as f32,
            response: *response,
        },
    }
}

fn compile_target(target: &BindingTarget, keys: &[Key]) -> CompiledTarget {
    match target {
        BindingTarget::Button { button } => CompiledTarget::Button(*button),
        BindingTarget::Joystick { joystick } => CompiledTarget::Joystick(*joystick),
        BindingTarget::JoystickAxis { joystick, axis } => CompiledTarget::JoystickAxis(*joystick, *axis),
        BindingTarget::Trigger { trigger } => CompiledTarget::Trigger(*trigger),
        BindingTarget::Keyboard { keys: target_keys } => {
            CompiledTarget::Keyboard(target_keys.iter().map(|key| key_index(keys, *key)).collect())
        }
        BindingTarget::Directions { left, up, right, down } => CompiledTarget::Directions {
            left: key_index(keys, *left),
            up: key_index(keys, *up),
            right: key_index(keys, *right),
            down: key_index(keys, *down),
        },
    }
}

fn key_index(keys: &[Key], key: Key) -> usize {
    keys.iter()
        .position(|candidate| *candidate == key)
        .expect("key collected")
}

fn update_capabilities(
    capabilities: &mut GamepadCapabilities,
    target: &CompiledTarget,
    gamepad_targets: &mut bool,
    keyboard_targets: &mut bool,
) {
    match target {
        CompiledTarget::Button(button) => {
            capabilities.add_button(*button);
            *gamepad_targets = true;
        }
        CompiledTarget::Joystick(joystick) => {
            capabilities.add_joystick(*joystick);
            *gamepad_targets = true;
        }
        CompiledTarget::JoystickAxis(joystick, axis) => {
            capabilities.add_axis(*joystick, *axis);
            *gamepad_targets = true;
        }
        CompiledTarget::Trigger(trigger) => {
            capabilities.add_trigger(*trigger);
            *gamepad_targets = true;
        }
        CompiledTarget::Keyboard(_) | CompiledTarget::Directions { .. } => {
            *keyboard_targets = true;
        }
    }
}

fn add_stick(state: &mut GamepadState, joystick: JoystickInput, mapped: StickOutput) {
    let (x, y) = mapped.to_i16();
    match joystick {
        JoystickInput::Left => {
            state.left_x = add_i16(state.left_x, x);
            state.left_y = add_i16(state.left_y, y);
        }
        JoystickInput::Right => {
            state.right_x = add_i16(state.right_x, x);
            state.right_y = add_i16(state.right_y, y);
        }
    }
}

fn add_axis(state: &mut GamepadState, joystick: JoystickInput, axis: Axis, value: i16) {
    let (x, y) = axis.delta(value);
    match joystick {
        JoystickInput::Left => {
            state.left_x = add_i16(state.left_x, x);
            state.left_y = add_i16(state.left_y, y);
        }
        JoystickInput::Right => {
            state.right_x = add_i16(state.right_x, x);
            state.right_y = add_i16(state.right_y, y);
        }
    }
}

fn add_i16(left: i16, right: i16) -> i16 {
    (i32::from(left) + i32::from(right)).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

fn add_trigger(state: &mut GamepadState, trigger: TriggerInput, value: u8) {
    match trigger {
        TriggerInput::Left => state.left_trigger = state.left_trigger.saturating_add(value),
        TriggerInput::Right => state.right_trigger = state.right_trigger.saturating_add(value),
    }
}

fn add_keys(keyboard: &mut KeyboardState, indices: &[usize]) {
    for &index in indices {
        add_key(keyboard, index);
    }
}

fn add_key(keyboard: &mut KeyboardState, index: usize) {
    keyboard.counts[index] = keyboard.counts[index].saturating_add(1);
}

fn normalized_trigger(value: u8) -> f32 {
    f32::from(value) / 255.0
}

fn normalized_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::ButtonInput;
    use crate::mapping::stick::ResponseCurve;
    use crate::protocol::Buttons;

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

    fn trigger() -> BindingSource {
        BindingSource::Trigger {
            trigger: TriggerInput::Left,
            deadzone: 0.5,
            response: ResponseCurve::Linear,
        }
    }

    fn set(bindings: Vec<BindingConfig>) -> BindingSet {
        BindingSet::compile(&bindings).expect("bindings should compile")
    }

    fn input(buttons: u16, x: i16, y: i16) -> InputState {
        InputState {
            buttons: Buttons::from_raw(buttons),
            left_x: x,
            left_y: y,
            ..InputState::default()
        }
    }

    #[test]
    fn button_to_button_ors_multiple_bindings() {
        let bindings = set(vec![
            BindingConfig {
                source: button(ButtonInput::A),
                target: BindingTarget::Button {
                    button: GamepadButton::A,
                },
            },
            BindingConfig {
                source: button(ButtonInput::B),
                target: BindingTarget::Button {
                    button: GamepadButton::A,
                },
            },
        ]);

        let pressed = bindings.apply(&input(1 << 12, 0, 0));
        assert!(pressed.gamepad.button(GamepadButton::A));

        let pressed = bindings.apply(&input(1 << 13, 0, 0));
        assert!(pressed.gamepad.button(GamepadButton::A));
    }

    #[test]
    fn button_to_trigger_and_axis_use_full_scale() {
        let bindings = set(vec![
            BindingConfig {
                source: button(ButtonInput::A),
                target: BindingTarget::Trigger {
                    trigger: TriggerInput::Left,
                },
            },
            BindingConfig {
                source: button(ButtonInput::A),
                target: BindingTarget::JoystickAxis {
                    joystick: JoystickInput::Left,
                    axis: Axis::XPositive,
                },
            },
        ]);

        let output = bindings.apply(&input(1 << 12, 0, 0));
        assert_eq!(output.gamepad.left_trigger, 255);
        assert_eq!(output.gamepad.left_x, i16::MAX);
        assert_eq!(output.gamepad.left_y, 0);
    }

    #[test]
    fn joystick_to_joystick_uses_radial_deadzone_and_response() {
        let bindings = set(vec![BindingConfig {
            source: joystick(None),
            target: BindingTarget::Joystick {
                joystick: JoystickInput::Left,
            },
        }]);

        let centered = bindings.apply(&input(0, 0, 0));
        assert_eq!(centered.gamepad.left_x, 0);
        assert_eq!(centered.gamepad.left_y, 0);

        let right = bindings.apply(&input(0, i16::MAX, 0));
        assert_eq!(right.gamepad.left_x, i16::MAX);
    }

    #[test]
    fn joystick_axis_to_button_uses_per_axis_deadzone() {
        let bindings = set(vec![BindingConfig {
            source: joystick(Some(Axis::XPositive)),
            target: BindingTarget::Button {
                button: GamepadButton::A,
            },
        }]);

        assert!(!bindings.apply(&input(0, 1000, 0)).gamepad.button(GamepadButton::A));
        assert!(bindings.apply(&input(0, 10000, 0)).gamepad.button(GamepadButton::A));
    }

    #[test]
    fn joystick_to_directions_can_hold_diagonals() {
        let bindings = set(vec![BindingConfig {
            source: joystick(None),
            target: BindingTarget::Directions {
                left: Key::A,
                up: Key::W,
                right: Key::D,
                down: Key::S,
            },
        }]);

        let diagonal = bindings.apply(&input(0, 20000, 20000));
        assert!(diagonal.keyboard.is_pressed(2));
        assert!(diagonal.keyboard.is_pressed(3));
        assert!(!diagonal.keyboard.is_pressed(0));
        assert!(!diagonal.keyboard.is_pressed(1));
    }

    #[test]
    fn trigger_to_button_uses_threshold() {
        let bindings = set(vec![BindingConfig {
            source: trigger(),
            target: BindingTarget::Button {
                button: GamepadButton::A,
            },
        }]);

        let mut state = InputState {
            left_trigger: 127,
            ..InputState::default()
        };
        assert!(!bindings.apply(&state).gamepad.button(GamepadButton::A));
        state.left_trigger = 128;
        assert!(bindings.apply(&state).gamepad.button(GamepadButton::A));
    }

    #[test]
    fn trigger_to_trigger_normalizes_and_applies_response() {
        let bindings = set(vec![BindingConfig {
            source: trigger(),
            target: BindingTarget::Trigger {
                trigger: TriggerInput::Right,
            },
        }]);

        let state = InputState {
            left_trigger: 255,
            ..InputState::default()
        };
        assert_eq!(bindings.apply(&state).gamepad.right_trigger, 255);
    }

    #[test]
    fn duplicate_key_targets_are_reference_counted() {
        let bindings = set(vec![
            BindingConfig {
                source: button(ButtonInput::A),
                target: BindingTarget::Keyboard { keys: vec![Key::SPACE] },
            },
            BindingConfig {
                source: button(ButtonInput::B),
                target: BindingTarget::Keyboard { keys: vec![Key::SPACE] },
            },
        ]);

        let both = bindings.apply(&input((1 << 12) | (1 << 13), 0, 0));
        assert_eq!(both.keyboard.count(0), 2);
        assert!(both.keyboard.is_pressed(0));
    }

    #[test]
    fn capabilities_include_only_referenced_controls() {
        let bindings = set(vec![BindingConfig {
            source: button(ButtonInput::A),
            target: BindingTarget::Button {
                button: GamepadButton::B,
            },
        }]);
        let capabilities = bindings.capabilities();
        assert_eq!(capabilities.buttons, vec![GamepadButton::B]);
        assert!(!capabilities.left_x);
        assert!(!capabilities.left_trigger);
        assert!(bindings.has_gamepad_targets());
        assert!(!bindings.has_keyboard_targets());
    }
}

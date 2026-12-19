//! Windows backend: a ViGEmBus virtual Xbox 360 pad or `SendInput` keys.
//!
//! The host-independent encoders in [`gamepad`](super::gamepad) and
//! [`keyboard`](super::keyboard) decide what changed; this module only
//! translates their Linux-coded events. `SendInput` cannot inject into windows
//! of an elevated process unless this program runs elevated too (UIPI).

use std::mem::size_of;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, SendInput,
};

use crate::mapping::keyboard::KeyboardKeys;
use crate::mapping::stick::StickOutput;
use crate::output::{
    ABS_X, ABS_Y, BTN_SOUTH, BTN_THUMBL, EV_ABS, EV_KEY, MAX_FRAME_EVENTS, RawEvent, RawFrame, gamepad::GamepadOutput,
    keyboard::KeyboardOutput,
};

/// Active virtual device selected by the configuration.
pub enum VirtualOutput {
    Gamepad(VirtualGamepad),
    Keyboard(VirtualKeyboard),
}

impl VirtualOutput {
    /// Plugs in a virtual Xbox 360 pad. `name` is unused: ViGEm has no device
    /// name. L3 is reported only when the physical model has it.
    pub fn gamepad(_name: &str, has_l3: bool) -> Result<Self> {
        let client = Client::connect()
            .context("failed to connect to ViGEmBus; install the driver from github.com/nefarius/ViGEmBus")?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target.plugin().context("failed to plug in the virtual Xbox 360 pad")?;
        target
            .wait_ready()
            .context("the virtual Xbox 360 pad never became ready")?;

        Ok(Self::Gamepad(VirtualGamepad {
            target,
            pad: XGamepad::default(),
            output: GamepadOutput::new(has_l3),
            ready: false,
        }))
    }

    /// Creates a `SendInput` keyboard. `name` is unused: injected keys have no
    /// device. Fails when a configured key has no scancode.
    pub fn keyboard(_name: &str, has_l3: bool, keys: KeyboardKeys) -> Result<Self> {
        for key in keys.slots() {
            if scancode(key.code()).is_none() {
                bail!("key {} has no Windows scancode", key.name());
            }
        }

        Ok(Self::Keyboard(VirtualKeyboard {
            output: KeyboardOutput::new(keys, has_l3),
        }))
    }

    /// Emits the changed events for one mapped sample; nothing is sent when
    /// nothing changed.
    pub fn update(&mut self, mapped: StickOutput, a: bool, l3: bool) -> Result<()> {
        match self {
            Self::Gamepad(gamepad) => {
                let frame = gamepad.output.update(mapped, a, l3);
                if frame.is_empty() {
                    return Ok(());
                }
                gamepad.send(&frame).context("failed to update the virtual gamepad")
            }
            Self::Keyboard(keyboard) => {
                let frame = keyboard.output.update(mapped, a, l3);
                keyboard.send(&frame).context("failed to send keyboard input")
            }
        }
    }

    /// Centers the stick and releases every held control. The pad always
    /// receives a final report, even when it was already neutral.
    pub fn neutralize(&mut self) -> Result<()> {
        match self {
            Self::Gamepad(gamepad) => {
                let frame = gamepad.output.neutralize();
                gamepad.send(&frame).context("failed to neutralize the virtual gamepad")
            }
            Self::Keyboard(keyboard) => {
                let frame = keyboard.output.neutralize();
                keyboard.send(&frame).context("failed to release the keyboard keys")
            }
        }
    }
}

/// Dropping the target unplugs the pad.
pub struct VirtualGamepad {
    target: Xbox360Wired<Client>,
    pad: XGamepad,
    output: GamepadOutput,
    /// Set after the first accepted report; retries stop from then on.
    ready: bool,
}

impl VirtualGamepad {
    fn send(&mut self, frame: &RawFrame) -> Result<()> {
        for event in frame.iter() {
            apply_event(&mut self.pad, event);
        }
        if self.ready {
            // Steady state is clean, so a failure here means the bus is gone.
            return Ok(self.target.update(&self.pad)?);
        }
        // A freshly plugged pad rejects its first reports (win error 259) for a
        // few milliseconds even after `wait_ready`; steady state is clean.
        let mut attempts = 0;
        loop {
            match self.target.update(&self.pad) {
                Ok(()) => {
                    self.ready = true;
                    return Ok(());
                }
                Err(error) if attempts == 40 => return Err(error.into()),
                Err(_) => {
                    attempts += 1;
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

pub struct VirtualKeyboard {
    output: KeyboardOutput,
}

impl VirtualKeyboard {
    fn send(&mut self, frame: &RawFrame) -> Result<()> {
        if frame.is_empty() {
            return Ok(());
        }

        let mut inputs = [key_input(0, false, true); MAX_FRAME_EVENTS];
        let mut count = 0;
        for event in frame.iter() {
            if let Some(input) = event_input(event) {
                inputs[count] = input;
                count += 1;
            }
        }
        if count == 0 {
            return Ok(());
        }

        // SAFETY: `inputs[..count]` is initialized and `cbSize` is the size of `INPUT`.
        let sent = unsafe { SendInput(count as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
        if sent as usize != count {
            bail!(
                "SendInput injected {sent} of {count} events ({}); is the focused window elevated?",
                std::io::Error::last_os_error()
            );
        }
        Ok(())
    }
}

/// Applies one Linux-coded gamepad event to the XInput state.
fn apply_event(pad: &mut XGamepad, event: RawEvent) {
    match (event.event_type, event.code) {
        (EV_ABS, ABS_X) => pad.thumb_lx = axis(event.value),
        // Linux reports up as negative; XInput reports up as positive.
        (EV_ABS, ABS_Y) => pad.thumb_ly = axis(event.value).saturating_neg(),
        (EV_KEY, BTN_SOUTH) => set_buttons(pad, XButtons::A, event.value != 0),
        (EV_KEY, BTN_THUMBL) => set_buttons(pad, XButtons::LTHUMB, event.value != 0),
        _ => {}
    }
}

/// Clamps to the symmetric XInput range; -32768 would be an off-center extreme.
fn axis(value: i32) -> i16 {
    value.clamp(-i32::from(i16::MAX), i32::from(i16::MAX)) as i16
}

fn set_buttons(pad: &mut XGamepad, mask: u16, pressed: bool) {
    if pressed {
        pad.buttons.raw |= mask;
    } else {
        pad.buttons.raw &= !mask;
    }
}

/// Maps a Linux key code to a set-1 scancode and its E0-extended flag.
fn scancode(code: u16) -> Option<(u16, bool)> {
    let extended = match code {
        1..=88 => return Some((code, false)),
        96 => 0x1C,
        97 => 0x1D,
        98 => 0x35,
        100 => 0x38,
        102 => 0x47,
        103 => 0x48,
        104 => 0x49,
        105 => 0x4B,
        106 => 0x4D,
        107 => 0x4F,
        108 => 0x50,
        109 => 0x51,
        110 => 0x52,
        111 => 0x53,
        125 => 0x5B,
        126 => 0x5C,
        127 => 0x5D,
        _ => return None,
    };
    Some((extended, true))
}

fn event_input(event: RawEvent) -> Option<INPUT> {
    if event.event_type != EV_KEY {
        return None;
    }
    let (scan, extended) = scancode(event.code)?;
    Some(key_input(scan, extended, event.value == 0))
}

fn key_input(scan: u16, extended: bool, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }

    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{KEYS, Key};

    #[test]
    fn every_known_key_has_a_scancode() {
        for key in KEYS {
            assert!(scancode(key.code()).is_some(), "{} has no scancode", key.name());
        }
    }

    #[test]
    fn scancode_spot_checks() {
        assert_eq!(scancode(Key::A.code()), Some((0x1E, false)));
        assert_eq!(scancode(103), Some((0x48, true)));
        assert_eq!(scancode(0), None);
        assert_eq!(scancode(200), None);
    }

    #[test]
    fn key_events_become_scancode_inputs() {
        // SAFETY: `key_input` always initializes the `ki` variant.
        let down = unsafe { event_input(RawEvent::key(103, 1)).unwrap().Anonymous.ki };
        assert_eq!(down.wVk, 0);
        assert_eq!(down.wScan, 0x48);
        assert_eq!(down.dwFlags, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY);

        let up = unsafe { event_input(RawEvent::key(Key::A.code(), 0)).unwrap().Anonymous.ki };
        assert_eq!(up.dwFlags, KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP);
        assert!(event_input(RawEvent::absolute(ABS_X, 5)).is_none());
    }

    #[test]
    fn gamepad_axes_and_buttons() {
        let mut pad = XGamepad::default();

        apply_event(&mut pad, RawEvent::absolute(ABS_Y, -32768));
        assert_eq!(pad.thumb_ly, 32767);
        apply_event(&mut pad, RawEvent::absolute(ABS_X, -32768));
        assert_eq!(pad.thumb_lx, -i16::MAX);

        apply_event(&mut pad, RawEvent::key(BTN_SOUTH, 1));
        assert_eq!(pad.buttons.raw, XButtons::A);
        apply_event(&mut pad, RawEvent::key(BTN_THUMBL, 1));
        assert_eq!(pad.buttons.raw, XButtons::A | XButtons::LTHUMB);
        apply_event(&mut pad, RawEvent::key(BTN_SOUTH, 0));
        assert_eq!(pad.buttons.raw, XButtons::LTHUMB);
        apply_event(&mut pad, RawEvent::key(BTN_THUMBL, 0));
        assert_eq!(pad.buttons.raw, 0);
    }
}

//! Virtual output model and the Linux and Windows backends.
//!
//! The encoder types in [`gamepad`] and [`keyboard`] are host-independent and
//! emit bounded, allocation-free batches of raw input events. `uinput`
//! translates those batches into a Linux virtual device and adds the final
//! `SYN_REPORT` exactly once per frame; `windows` translates them into a
//! ViGEmBus Xbox 360 pad or `SendInput` key events.

pub mod gamepad;
pub mod keyboard;

#[cfg(target_os = "linux")]
pub mod uinput;

#[cfg(windows)]
pub mod windows;

pub use gamepad::GamepadOutput;
pub use keyboard::KeyboardOutput;

/// Linux `EV_KEY` event type.
pub const EV_KEY: u16 = 0x01;

/// Linux `EV_ABS` event type.
pub const EV_ABS: u16 = 0x03;

/// Linux `ABS_X` code (left is negative, right is positive).
pub const ABS_X: u16 = 0x00;

/// Linux `ABS_Y` code (up is negative, down is positive).
pub const ABS_Y: u16 = 0x01;

/// Linux `BTN_SOUTH` code. `BTN_GAMEPAD` is an alias for the same code.
pub const BTN_SOUTH: u16 = 0x130;

/// Linux `BTN_THUMBL` code, used only by models that report L3.
pub const BTN_THUMBL: u16 = 0x13d;

/// Maximum events in one batch: six keyboard slots is the largest case.
pub const MAX_FRAME_EVENTS: usize = 6;

/// One `(type, code, value)` input event without a timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEvent {
    pub event_type: u16,
    pub code: u16,
    pub value: i32,
}

impl RawEvent {
    pub const fn new(event_type: u16, code: u16, value: i32) -> Self {
        Self {
            event_type,
            code,
            value,
        }
    }

    pub const fn key(code: u16, value: i32) -> Self {
        Self::new(EV_KEY, code, value)
    }

    pub const fn absolute(code: u16, value: i32) -> Self {
        Self::new(EV_ABS, code, value)
    }
}

/// A bounded batch of changed events. `SYN_REPORT` is deliberately not stored
/// here; the uinput backend appends it once when the batch is emitted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawFrame {
    events: [Option<RawEvent>; MAX_FRAME_EVENTS],
    len: usize,
}

impl RawFrame {
    pub(crate) fn push(&mut self, event: RawEvent) {
        if self.len < MAX_FRAME_EVENTS {
            self.events[self.len] = Some(event);
            self.len += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = RawEvent> + '_ {
        self.events[..self.len].iter().filter_map(|event| *event)
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

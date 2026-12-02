//! Host-independent virtual gamepad state.
//!
//! Only changed controls produce events, so holding the stick still does not
//! generate a stream of duplicate reports. L3 is ignored entirely on models
//! that do not expose it.

use crate::mapping::stick::StickOutput;
use crate::output::{ABS_X, ABS_Y, BTN_SOUTH, BTN_THUMBL, RawEvent, RawFrame};

/// Encodes mapped stick and button state into changed raw events.
#[derive(Debug, Clone, Copy)]
pub struct GamepadOutput {
    last_x: i32,
    last_y: i32,
    last_a: bool,
    last_l3: bool,
    advertise_l3: bool,
}

impl GamepadOutput {
    /// Creates an encoder. `advertise_l3` must be true only for models that
    /// report the L3 button.
    pub const fn new(advertise_l3: bool) -> Self {
        Self {
            last_x: 0,
            last_y: 0,
            last_a: false,
            last_l3: false,
            advertise_l3,
        }
    }

    /// Maps one sample to changed events. The returned frame is empty when
    /// nothing changed.
    pub fn update(&mut self, mapped: StickOutput, a: bool, l3: bool) -> RawFrame {
        let (x, y) = mapped.to_i16();
        let x = i32::from(x);
        let y = i32::from(y);
        let l3 = l3 && self.advertise_l3;
        let mut frame = RawFrame::default();

        if x != self.last_x {
            frame.push(RawEvent::absolute(ABS_X, x));
            self.last_x = x;
        }
        if y != self.last_y {
            frame.push(RawEvent::absolute(ABS_Y, y));
            self.last_y = y;
        }
        if a != self.last_a {
            frame.push(RawEvent::key(BTN_SOUTH, i32::from(a)));
            self.last_a = a;
        }
        if l3 != self.last_l3 {
            frame.push(RawEvent::key(BTN_THUMBL, i32::from(l3)));
            self.last_l3 = l3;
        }

        frame
    }

    /// Centers the stick and releases every button, returning the events that
    /// changed.
    pub fn neutralize(&mut self) -> RawFrame {
        self.update(StickOutput::ZERO, false, false)
    }
}

//! Host-independent virtual keyboard state.
//!
//! The keyboard emits transitions only. Releasing every key on shutdown,
//! disconnect, or error is handled by [`KeyboardOutput::neutralize`].

use crate::mapping::keyboard::{KeyboardKeys, KeyboardState};
use crate::mapping::stick::StickOutput;
use crate::output::{RawEvent, RawFrame};

/// Encodes mapped directions and buttons into key transitions.
#[derive(Debug, Clone, Copy)]
pub struct KeyboardOutput {
    state: KeyboardState,
    advertise_l3: bool,
}

impl KeyboardOutput {
    /// Creates an encoder for the configured key slots. `advertise_l3` must be
    /// true only for models that report the L3 button.
    pub fn new(keys: KeyboardKeys, advertise_l3: bool) -> Self {
        Self {
            state: KeyboardState::new(keys),
            advertise_l3,
        }
    }

    /// Maps one sample to changed key events. The returned frame is empty when
    /// no key transition occurred.
    pub fn update(&mut self, mapped: StickOutput, a: bool, l3: bool) -> RawFrame {
        let events = self.state.update(mapped.x, mapped.y, a, l3 && self.advertise_l3);
        let mut frame = RawFrame::default();

        for event in events.iter() {
            frame.push(RawEvent::key(event.key.code(), i32::from(event.pressed)));
        }

        frame
    }

    /// Releases every held key, returning the transitions that changed.
    pub fn neutralize(&mut self) -> RawFrame {
        let events = self.state.release_all();
        let mut frame = RawFrame::default();

        for event in events.iter() {
            frame.push(RawEvent::key(event.key.code(), 0));
        }

        frame
    }
}

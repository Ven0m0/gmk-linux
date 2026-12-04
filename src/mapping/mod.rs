//! Mapping from decoded reports to normalized axes, directions, and keys.
//!
//! The modules here are host-independent and unit-tested without hardware or
//! Linux-specific dependencies.

pub mod keyboard;
pub mod stick;

pub use keyboard::{Direction, KEY_SLOTS, KeyEvent, KeyEvents, KeyboardKeys, KeyboardState, MAX_KEY_EVENTS};
pub use stick::{ResponseCurve, StickMapper, StickOutput, StickSettings, apply_response, axis_to_i16, normalize_axis};

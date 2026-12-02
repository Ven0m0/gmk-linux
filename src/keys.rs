//! Validated Linux input key names for keyboard output.
//!
//! The configuration names keys as `KEY_*`, matching the constants in Linux's
//! `input-event-codes.h`. This module owns the allow-list so configuration
//! validation and the uinput output layer share one definition of a valid key.
//! Key codes are the `EV_KEY` codes from that header, not Windows virtual-key
//! or scan codes.

use std::error::Error;
use std::fmt;

use serde::{Deserialize, Deserializer};

/// A Linux input key name and its `EV_KEY` code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    name: &'static str,
    code: u16,
}

impl Key {
    const fn new(name: &'static str, code: u16) -> Self {
        Self { name, code }
    }

    /// The canonical `KEY_*` name.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The Linux `EV_KEY` code.
    pub const fn code(self) -> u16 {
        self.code
    }

    /// Looks up a key by name. Names are matched case-insensitively and stored
    /// in canonical uppercase form.
    pub fn parse(name: &str) -> Result<Self, UnknownKey> {
        KEYS.iter()
            .copied()
            .find(|key| key.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| UnknownKey { name: name.to_owned() })
    }

    /// Looks up a key by name without allocating an error.
    pub fn from_name(name: &str) -> Option<Self> {
        KEYS.iter().copied().find(|key| key.name.eq_ignore_ascii_case(name))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let name = String::deserialize(deserializer)?;
        Key::parse(&name).map_err(serde::de::Error::custom)
    }
}

/// A key name that is not in the supported allow-list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownKey {
    pub name: String,
}

impl fmt::Display for UnknownKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown key name '{}'; use a Linux KEY_* name such as KEY_A or KEY_SPACE",
            self.name
        )
    }
}

impl Error for UnknownKey {}

/// Default keys for the documented WASD keyboard profile.
impl Key {
    pub const A: Self = Self::new("KEY_A", 30);
    pub const W: Self = Self::new("KEY_W", 17);
    pub const D: Self = Self::new("KEY_D", 32);
    pub const S: Self = Self::new("KEY_S", 31);
    pub const SPACE: Self = Self::new("KEY_SPACE", 57);
    pub const LEFTSHIFT: Self = Self::new("KEY_LEFTSHIFT", 42);
}

/// Supported `KEY_*` names and their `EV_KEY` codes.
///
/// This is a curated allow-list of the keys a gamepad-to-keyboard profile is
/// likely to need. Adding a key here is the only way to make it configurable.
pub const KEYS: &[Key] = &[
    Key::new("KEY_ESC", 1),
    Key::new("KEY_1", 2),
    Key::new("KEY_2", 3),
    Key::new("KEY_3", 4),
    Key::new("KEY_4", 5),
    Key::new("KEY_5", 6),
    Key::new("KEY_6", 7),
    Key::new("KEY_7", 8),
    Key::new("KEY_8", 9),
    Key::new("KEY_9", 10),
    Key::new("KEY_0", 11),
    Key::new("KEY_MINUS", 12),
    Key::new("KEY_EQUAL", 13),
    Key::new("KEY_BACKSPACE", 14),
    Key::new("KEY_TAB", 15),
    Key::new("KEY_Q", 16),
    Key::new("KEY_W", 17),
    Key::new("KEY_E", 18),
    Key::new("KEY_R", 19),
    Key::new("KEY_T", 20),
    Key::new("KEY_Y", 21),
    Key::new("KEY_U", 22),
    Key::new("KEY_I", 23),
    Key::new("KEY_O", 24),
    Key::new("KEY_P", 25),
    Key::new("KEY_LEFTBRACE", 26),
    Key::new("KEY_RIGHTBRACE", 27),
    Key::new("KEY_ENTER", 28),
    Key::new("KEY_LEFTCTRL", 29),
    Key::new("KEY_A", 30),
    Key::new("KEY_S", 31),
    Key::new("KEY_D", 32),
    Key::new("KEY_F", 33),
    Key::new("KEY_G", 34),
    Key::new("KEY_H", 35),
    Key::new("KEY_J", 36),
    Key::new("KEY_K", 37),
    Key::new("KEY_L", 38),
    Key::new("KEY_SEMICOLON", 39),
    Key::new("KEY_APOSTROPHE", 40),
    Key::new("KEY_GRAVE", 41),
    Key::new("KEY_LEFTSHIFT", 42),
    Key::new("KEY_BACKSLASH", 43),
    Key::new("KEY_Z", 44),
    Key::new("KEY_X", 45),
    Key::new("KEY_C", 46),
    Key::new("KEY_V", 47),
    Key::new("KEY_B", 48),
    Key::new("KEY_N", 49),
    Key::new("KEY_M", 50),
    Key::new("KEY_COMMA", 51),
    Key::new("KEY_DOT", 52),
    Key::new("KEY_SLASH", 53),
    Key::new("KEY_RIGHTSHIFT", 54),
    Key::new("KEY_KPASTERISK", 55),
    Key::new("KEY_LEFTALT", 56),
    Key::new("KEY_SPACE", 57),
    Key::new("KEY_CAPSLOCK", 58),
    Key::new("KEY_F1", 59),
    Key::new("KEY_F2", 60),
    Key::new("KEY_F3", 61),
    Key::new("KEY_F4", 62),
    Key::new("KEY_F5", 63),
    Key::new("KEY_F6", 64),
    Key::new("KEY_F7", 65),
    Key::new("KEY_F8", 66),
    Key::new("KEY_F9", 67),
    Key::new("KEY_F10", 68),
    Key::new("KEY_NUMLOCK", 69),
    Key::new("KEY_SCROLLLOCK", 70),
    Key::new("KEY_KP7", 71),
    Key::new("KEY_KP8", 72),
    Key::new("KEY_KP9", 73),
    Key::new("KEY_KPMINUS", 74),
    Key::new("KEY_KP4", 75),
    Key::new("KEY_KP5", 76),
    Key::new("KEY_KP6", 77),
    Key::new("KEY_KPPLUS", 78),
    Key::new("KEY_KP1", 79),
    Key::new("KEY_KP2", 80),
    Key::new("KEY_KP3", 81),
    Key::new("KEY_KP0", 82),
    Key::new("KEY_KPDOT", 83),
    Key::new("KEY_F11", 87),
    Key::new("KEY_F12", 88),
    Key::new("KEY_KPENTER", 96),
    Key::new("KEY_RIGHTCTRL", 97),
    Key::new("KEY_KPSLASH", 98),
    Key::new("KEY_RIGHTALT", 100),
    Key::new("KEY_HOME", 102),
    Key::new("KEY_UP", 103),
    Key::new("KEY_PAGEUP", 104),
    Key::new("KEY_LEFT", 105),
    Key::new("KEY_RIGHT", 106),
    Key::new("KEY_END", 107),
    Key::new("KEY_DOWN", 108),
    Key::new("KEY_PAGEDOWN", 109),
    Key::new("KEY_INSERT", 110),
    Key::new("KEY_DELETE", 111),
    Key::new("KEY_LEFTMETA", 125),
    Key::new("KEY_RIGHTMETA", 126),
    Key::new("KEY_COMPOSE", 127),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_names_case_insensitively() {
        assert_eq!(Key::parse("KEY_A").expect("KEY_A").code(), 30);
        assert_eq!(Key::parse("key_space").expect("KEY_SPACE").code(), 57);
        assert_eq!(Key::parse("Key_W").expect("KEY_W"), Key::W);
    }

    #[test]
    fn rejects_unknown_names() {
        let error = Key::parse("KEY_NOT_REAL").expect_err("unknown key");
        assert_eq!(error.name, "KEY_NOT_REAL");
        assert!(error.to_string().contains("KEY_NOT_REAL"));
    }

    #[test]
    fn default_profile_matches_the_table() {
        for key in [Key::A, Key::W, Key::D, Key::S, Key::SPACE, Key::LEFTSHIFT] {
            assert_eq!(Key::from_name(key.name()), Some(key));
        }
    }

    #[test]
    fn codes_are_unique() {
        for (index, key) in KEYS.iter().enumerate() {
            for other in &KEYS[index + 1..] {
                assert_ne!(key.code(), other.code(), "duplicate code for {key}");
                assert_ne!(key.name(), other.name(), "duplicate name for {key}");
            }
        }
    }
}

//! Keyboard mapping state: stick directions and buttons to key transitions.
//!
//! The state machine emits only release-to-press and press-to-release
//! transitions. It never repeats a held key and it releases everything on
//! request so disconnect and shutdown paths can neutralize output.

use crate::keys::Key;

/// Number of output slots: left, up, right, down, A, L3.
pub const KEY_SLOTS: usize = 6;

/// Maximum events one update can produce.
pub const MAX_KEY_EVENTS: usize = KEY_SLOTS;

/// Four digital directions derived from the analog stick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Direction {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
}

impl Direction {
    pub const NONE: Self = Self {
        left: false,
        right: false,
        up: false,
        down: false,
    };

    /// Quantizes a mapped stick vector to one of eight directions.
    ///
    /// The vector is split into 45-degree sectors: `+X` is right, `+Y` is
    /// down, and diagonal sectors hold both adjacent directions. A neutral or
    /// non-finite vector produces no direction. The caller should pass the
    /// deadzone-applied vector from the stick mapper.
    pub fn from_vector(x: f32, y: f32) -> Self {
        if !x.is_finite() || !y.is_finite() || (x == 0.0 && y == 0.0) {
            return Self::NONE;
        }

        // atan2 gives -pi..=pi with 0 at +X. Rounding to the nearest 45-degree
        // sector and wrapping maps the full circle onto eight directions.
        let sector = (y.atan2(x) / std::f32::consts::FRAC_PI_4).round() as i32;
        match sector.rem_euclid(8) {
            0 => Self {
                right: true,
                ..Self::NONE
            },
            1 => Self {
                right: true,
                down: true,
                ..Self::NONE
            },
            2 => Self {
                down: true,
                ..Self::NONE
            },
            3 => Self {
                left: true,
                down: true,
                ..Self::NONE
            },
            4 => Self {
                left: true,
                ..Self::NONE
            },
            5 => Self {
                left: true,
                up: true,
                ..Self::NONE
            },
            6 => Self { up: true, ..Self::NONE },
            7 => Self {
                right: true,
                up: true,
                ..Self::NONE
            },
            _ => Self::NONE,
        }
    }
}

/// Configured keys for the keyboard profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardKeys {
    pub left: Key,
    pub up: Key,
    pub right: Key,
    pub down: Key,
    pub button_a: Key,
    pub button_l3: Key,
}

impl Default for KeyboardKeys {
    fn default() -> Self {
        Self {
            left: Key::A,
            up: Key::W,
            right: Key::D,
            down: Key::S,
            button_a: Key::SPACE,
            button_l3: Key::LEFTSHIFT,
        }
    }
}

impl KeyboardKeys {
    /// Output slots in the order used by [`KeyboardState`].
    pub const fn slots(&self) -> [Key; KEY_SLOTS] {
        [self.left, self.up, self.right, self.down, self.button_a, self.button_l3]
    }

    /// Returns the first pair of duplicate keys, if any. A profile must use
    /// distinct keys so one output cannot release another.
    pub fn duplicate_pair(&self) -> Option<(Key, Key)> {
        let slots = self.slots();
        for (index, key) in slots.iter().enumerate() {
            for other in &slots[index + 1..] {
                if key == other {
                    return Some((*key, *other));
                }
            }
        }
        None
    }
}

/// One key transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub pressed: bool,
}

/// A bounded batch of key transitions. At most one event per output slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyEvents {
    events: [Option<KeyEvent>; MAX_KEY_EVENTS],
    len: usize,
}

impl KeyEvents {
    fn push(&mut self, event: KeyEvent) {
        if self.len < MAX_KEY_EVENTS {
            self.events[self.len] = Some(event);
            self.len += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = KeyEvent> + '_ {
        self.events[..self.len].iter().filter_map(|event| *event)
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Tracks the keys currently held by the keyboard output.
#[derive(Debug, Clone, Copy)]
pub struct KeyboardState {
    keys: KeyboardKeys,
    held: [bool; KEY_SLOTS],
}

impl KeyboardState {
    pub fn new(keys: KeyboardKeys) -> Self {
        debug_assert!(keys.duplicate_pair().is_none(), "keyboard keys must be distinct");
        Self {
            keys,
            held: [false; KEY_SLOTS],
        }
    }

    pub const fn keys(&self) -> KeyboardKeys {
        self.keys
    }

    /// Updates from a mapped stick vector and the confirmed button states,
    /// returning only the transitions that changed.
    pub fn update(&mut self, x: f32, y: f32, a: bool, l3: bool) -> KeyEvents {
        let direction = Direction::from_vector(x, y);
        let desired = [direction.left, direction.up, direction.right, direction.down, a, l3];
        let slots = self.keys.slots();
        let mut events = KeyEvents::default();

        for (index, pressed) in desired.into_iter().enumerate() {
            if pressed != self.held[index] {
                events.push(KeyEvent {
                    key: slots[index],
                    pressed,
                });
                self.held[index] = pressed;
            }
        }

        events
    }

    /// Releases every held key, returning the transitions to emit.
    pub fn release_all(&mut self) -> KeyEvents {
        let slots = self.keys.slots();
        let mut events = KeyEvents::default();

        for index in 0..KEY_SLOTS {
            if self.held[index] {
                events.push(KeyEvent {
                    key: slots[index],
                    pressed: false,
                });
                self.held[index] = false;
            }
        }

        events
    }

    pub fn is_holding(&self, key: Key) -> bool {
        self.keys
            .slots()
            .iter()
            .zip(self.held.iter())
            .any(|(slot, held)| *slot == key && *held)
    }

    pub fn held_count(&self) -> usize {
        self.held.iter().filter(|held| **held).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_state() -> KeyboardState {
        KeyboardState::new(KeyboardKeys::default())
    }

    fn keys(events: &KeyEvents) -> Vec<(Key, bool)> {
        events.iter().map(|event| (event.key, event.pressed)).collect()
    }

    #[test]
    fn direction_sectors_cover_the_eight_ways() {
        assert_eq!(
            Direction::from_vector(1.0, 0.0),
            Direction {
                right: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(0.0, 1.0),
            Direction {
                down: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(-1.0, 0.0),
            Direction {
                left: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(0.0, -1.0),
            Direction {
                up: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(1.0, 1.0),
            Direction {
                right: true,
                down: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(-1.0, -1.0),
            Direction {
                left: true,
                up: true,
                ..Direction::NONE
            }
        );
    }

    #[test]
    fn direction_boundaries_snap_to_the_nearest_sector() {
        // 21.8 degrees is inside the right sector; 24.2 is the down-right one.
        assert_eq!(
            Direction::from_vector(1.0, 0.4),
            Direction {
                right: true,
                ..Direction::NONE
            }
        );
        assert_eq!(
            Direction::from_vector(1.0, 0.45),
            Direction {
                right: true,
                down: true,
                ..Direction::NONE
            }
        );
    }

    #[test]
    fn neutral_and_non_finite_vectors_produce_no_direction() {
        assert_eq!(Direction::from_vector(0.0, 0.0), Direction::NONE);
        assert_eq!(Direction::from_vector(f32::NAN, 0.0), Direction::NONE);
        assert_eq!(Direction::from_vector(0.0, f32::INFINITY), Direction::NONE);
    }

    #[test]
    fn default_profile_is_wasd() {
        let keys = KeyboardKeys::default();
        assert_eq!(keys.left, Key::A);
        assert_eq!(keys.up, Key::W);
        assert_eq!(keys.right, Key::D);
        assert_eq!(keys.down, Key::S);
        assert_eq!(keys.button_a, Key::SPACE);
        assert_eq!(keys.button_l3, Key::LEFTSHIFT);
        assert_eq!(keys.duplicate_pair(), None);
    }

    #[test]
    fn presses_only_on_transition_and_holds_without_repeats() {
        let mut state = default_state();

        let events = state.update(1.0, 0.0, false, false);
        assert_eq!(keys(&events), vec![(Key::D, true)]);

        let events = state.update(1.0, 0.0, false, false);
        assert!(events.is_empty());
        assert!(state.is_holding(Key::D));

        let events = state.update(0.0, 0.0, false, false);
        assert_eq!(keys(&events), vec![(Key::D, false)]);
        assert_eq!(state.held_count(), 0);
    }

    #[test]
    fn diagonals_hold_both_keys() {
        let mut state = default_state();
        let events = state.update(1.0, 1.0, false, false);
        assert_eq!(keys(&events), vec![(Key::D, true), (Key::S, true)]);
        assert!(state.is_holding(Key::D));
        assert!(state.is_holding(Key::S));
    }

    #[test]
    fn direction_change_releases_the_old_axis() {
        let mut state = default_state();
        state.update(1.0, 0.0, false, false);
        let events = state.update(0.0, -1.0, false, false);
        assert_eq!(keys(&events), vec![(Key::W, true), (Key::D, false)]);
    }

    #[test]
    fn buttons_are_independent_of_direction() {
        let mut state = default_state();
        let events = state.update(0.0, 0.0, true, false);
        assert_eq!(keys(&events), vec![(Key::SPACE, true)]);

        let events = state.update(0.0, 0.0, true, true);
        assert_eq!(keys(&events), vec![(Key::LEFTSHIFT, true)]);

        let events = state.update(0.0, 0.0, false, true);
        assert_eq!(keys(&events), vec![(Key::SPACE, false)]);
        assert!(state.is_holding(Key::LEFTSHIFT));
    }

    #[test]
    fn recenter_releases_directions_but_keeps_buttons() {
        let mut state = default_state();
        state.update(1.0, -1.0, true, false);
        let events = state.update(0.0, 0.0, true, false);
        assert_eq!(keys(&events), vec![(Key::W, false), (Key::D, false)]);
        assert!(state.is_holding(Key::SPACE));
    }

    #[test]
    fn release_all_clears_every_slot() {
        let mut state = default_state();
        state.update(1.0, 1.0, true, true);
        assert_eq!(state.held_count(), 4);

        let events = state.release_all();
        assert_eq!(
            keys(&events),
            vec![
                (Key::D, false),
                (Key::S, false),
                (Key::SPACE, false),
                (Key::LEFTSHIFT, false),
            ]
        );
        assert_eq!(state.held_count(), 0);
        assert!(state.release_all().is_empty());
    }

    #[test]
    fn duplicate_keys_are_detected() {
        let keys = KeyboardKeys {
            down: Key::W,
            ..KeyboardKeys::default()
        };
        assert_eq!(keys.duplicate_pair(), Some((Key::W, Key::W)));
    }
}

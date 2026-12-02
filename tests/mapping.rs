//! Synthetic report-to-event integration tests.
//!
//! These exercise the verified decoder, stick mapper, and keyboard state
//! machine together without hardware or uinput. They assert coherent batches,
//! no duplicate events, and no stuck keys after release-all.

use gmk_linux::config::Config;
use gmk_linux::keys::Key;
use gmk_linux::mapping::keyboard::{KeyEvent, KeyboardState};
use gmk_linux::mapping::stick::StickMapper;
use gmk_linux::protocol;

fn report(buttons: u16, x: i16, y: i16) -> [u8; protocol::REPORT_LEN] {
    let mut bytes = [0u8; protocol::REPORT_LEN];
    bytes[0] = protocol::REPORT_ID;
    let button_bytes = buttons.to_le_bytes();
    bytes[1] = button_bytes[0];
    bytes[2] = button_bytes[1];
    bytes[3..5].copy_from_slice(&x.to_le_bytes());
    bytes[5..7].copy_from_slice(&y.to_le_bytes());
    bytes
}

fn a_button() -> u16 {
    1 << (protocol::BUTTON_A - 1)
}

fn decode(buttons: u16, x: i16, y: i16) -> protocol::Report {
    protocol::decode_report(&report(buttons, x, y)).expect("synthetic report should decode")
}

fn events(events: &gmk_linux::mapping::keyboard::KeyEvents) -> Vec<KeyEvent> {
    events.iter().collect()
}

#[test]
fn report_to_keyboard_batches_are_coherent_and_repeat_free() {
    let config = Config::from_toml("version = 1\n").expect("default config");
    let mapper = StickMapper::new(config.stick.settings());
    let mut keyboard = KeyboardState::new(config.keyboard.keys());

    let right = decode(0, 32767, 0);
    let mapped = mapper.map(right.x, right.y);
    assert_eq!(
        events(&keyboard.update(mapped.x, mapped.y, right.buttons.a(), false)),
        vec![KeyEvent {
            key: Key::D,
            pressed: true
        }]
    );

    // The same report must not repeat the held key.
    let mapped = mapper.map(right.x, right.y);
    assert!(keyboard.update(mapped.x, mapped.y, right.buttons.a(), false).is_empty());

    // A diagonal adds only the missing axis.
    let diagonal = decode(0, 32767, 32767);
    let mapped = mapper.map(diagonal.x, diagonal.y);
    assert_eq!(
        events(&keyboard.update(mapped.x, mapped.y, diagonal.buttons.a(), false)),
        vec![KeyEvent {
            key: Key::S,
            pressed: true
        }]
    );

    // A adds Space without disturbing the held directions.
    let a = decode(a_button(), 32767, 32767);
    let mapped = mapper.map(a.x, a.y);
    assert_eq!(
        events(&keyboard.update(mapped.x, mapped.y, a.buttons.a(), false)),
        vec![KeyEvent {
            key: Key::SPACE,
            pressed: true
        }]
    );

    // Recentering releases both directions and keeps the held button.
    let neutral = decode(a_button(), 0, 0);
    let mapped = mapper.map(neutral.x, neutral.y);
    assert_eq!(
        events(&keyboard.update(mapped.x, mapped.y, neutral.buttons.a(), false)),
        vec![
            KeyEvent {
                key: Key::D,
                pressed: false
            },
            KeyEvent {
                key: Key::S,
                pressed: false
            },
        ]
    );
    assert!(keyboard.is_holding(Key::SPACE));

    // Release-all models shutdown or disconnect.
    assert_eq!(
        events(&keyboard.release_all()),
        vec![KeyEvent {
            key: Key::SPACE,
            pressed: false
        }]
    );
    assert_eq!(keyboard.held_count(), 0);
}

#[test]
fn report_axes_convert_to_linux_axis_range_and_orientation() {
    let config = Config::from_toml("version = 1\n").expect("default config");
    let mapper = StickMapper::new(config.stick.settings());

    let left = decode(0, i16::MIN, 0);
    assert_eq!(mapper.map(left.x, left.y).to_i16(), (i16::MIN, 0));

    let right = decode(0, i16::MAX, 0);
    assert_eq!(mapper.map(right.x, right.y).to_i16(), (i16::MAX, 0));

    let up = decode(0, 0, i16::MIN);
    assert_eq!(mapper.map(up.x, up.y).to_i16(), (0, i16::MIN));

    let down = decode(0, 0, i16::MAX);
    assert_eq!(mapper.map(down.x, down.y).to_i16(), (0, i16::MAX));
}

#[test]
fn configured_deadzone_and_curve_apply_to_decoded_reports() {
    let config =
        Config::from_toml("version = 1\n[stick]\ndeadzone = 0.5\nresponse = \"cubic\"\n").expect("configured stick");
    let mapper = StickMapper::new(config.stick.settings());

    let inside = decode(0, -16384, 0);
    assert!(mapper.map(inside.x, inside.y).is_neutral());

    let outside = decode(0, i16::MAX, 0);
    let mapped = mapper.map(outside.x, outside.y);
    assert!((mapped.x - 1.0).abs() < 1e-6);
    assert_eq!(mapped.to_i16(), (i16::MAX, 0));
}

#[test]
fn disconnect_mid_direction_leaves_no_stuck_keys() {
    let config = Config::from_toml("version = 1\n").expect("default config");
    let mut keyboard = KeyboardState::new(config.keyboard.keys());

    keyboard.update(1.0, -1.0, true, false);
    assert_eq!(keyboard.held_count(), 3);

    let released = keyboard.release_all();
    assert_eq!(released.len(), 3);
    assert!(released.iter().all(|event| !event.pressed));
    assert_eq!(keyboard.held_count(), 0);
    assert!(keyboard.release_all().is_empty());
}

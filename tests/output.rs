//! Synthetic report -> mapping -> virtual output event generation.
//!
//! These tests exercise the host-independent encoders. uinput emission itself
//! requires Linux and a writable `/dev/uinput`.

use gmk_linux::config::Config;
use gmk_linux::keys::Key;
use gmk_linux::mapping::stick::{StickMapper, StickOutput};
use gmk_linux::output::{ABS_X, ABS_Y, BTN_SOUTH, BTN_THUMBL, GamepadOutput, KeyboardOutput, RawEvent, RawFrame};
use gmk_linux::protocol::{REPORT_ID, REPORT_LEN, Report, decode_report};

fn report(buttons: u16, x: i16, y: i16) -> Report {
    let mut bytes = [0u8; REPORT_LEN];
    bytes[0] = REPORT_ID;
    bytes[1..3].copy_from_slice(&buttons.to_le_bytes());
    bytes[3..5].copy_from_slice(&x.to_le_bytes());
    bytes[5..7].copy_from_slice(&y.to_le_bytes());
    decode_report(&bytes).expect("synthetic report must decode")
}

fn events(frame: &RawFrame) -> Vec<RawEvent> {
    frame.iter().collect()
}

fn mapper() -> StickMapper {
    StickMapper::new(Config::default().stick.settings())
}

#[test]
fn gamepad_emits_only_changed_controls() {
    let mapper = mapper();
    let mut output = GamepadOutput::new(false);
    let pressed = report(1 << 12, i16::MAX, 0);

    let frame = output.update(
        mapper.map(pressed.x, pressed.y),
        pressed.buttons.a(),
        pressed.buttons.l3(),
    );
    assert_eq!(
        events(&frame),
        vec![
            RawEvent::absolute(ABS_X, i32::from(i16::MAX)),
            RawEvent::key(BTN_SOUTH, 1),
        ]
    );

    // The same sample must not produce a duplicate report.
    assert!(
        output
            .update(
                mapper.map(pressed.x, pressed.y),
                pressed.buttons.a(),
                pressed.buttons.l3(),
            )
            .is_empty()
    );
}

#[test]
fn gamepad_uses_linux_axis_orientation() {
    let mut output = GamepadOutput::new(false);

    let frame = output.update(StickOutput { x: -1.0, y: -1.0 }, false, false);
    assert_eq!(
        events(&frame),
        vec![
            RawEvent::absolute(ABS_X, i32::from(i16::MIN)),
            RawEvent::absolute(ABS_Y, i32::from(i16::MIN)),
        ]
    );
}

#[test]
fn gamepad_neutralize_centers_and_releases() {
    let mut output = GamepadOutput::new(false);

    output.update(StickOutput { x: 1.0, y: 0.0 }, true, false);

    let frame = output.neutralize();
    assert_eq!(
        events(&frame),
        vec![RawEvent::absolute(ABS_X, 0), RawEvent::key(BTN_SOUTH, 0),]
    );

    // A second neutralization has nothing left to release.
    assert!(output.neutralize().is_empty());
}

#[test]
fn gamepad_hides_l3_when_the_model_lacks_it() {
    let mut hidden = GamepadOutput::new(false);
    assert!(hidden.update(StickOutput::ZERO, false, true).is_empty());
    assert!(hidden.neutralize().is_empty());

    let mut present = GamepadOutput::new(true);
    assert_eq!(
        events(&present.update(StickOutput::ZERO, false, true)),
        vec![RawEvent::key(BTN_THUMBL, 1)]
    );
}

#[test]
fn keyboard_emits_one_transition_per_slot() {
    let keys = Config::default().keyboard.keys();
    let mut output = KeyboardOutput::new(keys, false);
    let diagonal = StickOutput { x: 1.0, y: 1.0 };

    let frame = output.update(diagonal, true, true);
    assert_eq!(
        events(&frame),
        vec![
            RawEvent::key(Key::D.code(), 1),
            RawEvent::key(Key::S.code(), 1),
            RawEvent::key(Key::SPACE.code(), 1),
        ]
    );

    // Holding the same keys must not repeat them.
    assert!(output.update(diagonal, true, true).is_empty());
}

#[test]
fn keyboard_neutralize_releases_every_held_key() {
    let keys = Config::default().keyboard.keys();
    let mut output = KeyboardOutput::new(keys, false);
    let diagonal = StickOutput { x: 1.0, y: 1.0 };

    output.update(diagonal, true, false);

    let frame = output.neutralize();
    assert_eq!(
        events(&frame),
        vec![
            RawEvent::key(Key::D.code(), 0),
            RawEvent::key(Key::S.code(), 0),
            RawEvent::key(Key::SPACE.code(), 0),
        ]
    );

    assert!(output.neutralize().is_empty());
}

#[test]
fn keyboard_hides_l3_when_the_model_lacks_it() {
    let keys = Config::default().keyboard.keys();
    let mut hidden = KeyboardOutput::new(keys, false);
    assert!(hidden.update(StickOutput::ZERO, false, true).is_empty());

    let mut present = KeyboardOutput::new(keys, true);
    assert_eq!(
        events(&present.update(StickOutput::ZERO, false, true)),
        vec![RawEvent::key(Key::LEFTSHIFT.code(), 1)]
    );
}

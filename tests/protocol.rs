//! Integration fixtures for the verified 13-byte report layout.

use gmk_linux::protocol::{self, Buttons, DecodeError, Report};

const NEUTRAL: [u8; protocol::REPORT_LEN] = [0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

const LIVE: [u8; protocol::REPORT_LEN] = [0x01, 0x00, 0x00, 0x15, 0x56, 0xb0, 0xa1, 0, 0, 0, 0, 0, 0];

#[test]
fn neutral_fixture_decodes_to_neutral_report() {
    let report = protocol::decode_report(&NEUTRAL).expect("neutral fixture should decode");
    assert_eq!(report, Report::neutral());
}

#[test]
fn live_fixture_uses_little_endian_axes() {
    let report = protocol::decode_report(&LIVE).expect("live fixture should decode");
    assert_eq!(report.x, 22037);
    assert_eq!(report.y, -24144);
    assert_eq!(report.z, 0);
    assert_eq!(report.rx, 0);
    assert_eq!(report.ry, 0);
    assert_eq!(report.rz, 0);
}

#[test]
fn a_button_is_report_byte_two_bit_four() {
    let mut bytes = NEUTRAL;
    bytes[2] = 1 << 4;
    let report = protocol::decode_report(&bytes).expect("A fixture should decode");
    assert!(report.buttons.a());
    assert!(report.buttons.is_pressed(protocol::BUTTON_A));
    assert_eq!(report.buttons.raw(), 1 << 12);
}

#[test]
fn l3_button_is_report_byte_one_bit_six() {
    let mut bytes = NEUTRAL;
    bytes[1] = 1 << 6;
    let report = protocol::decode_report(&bytes).expect("L3 fixture should decode");
    assert!(report.buttons.l3());
    assert!(report.buttons.is_pressed(protocol::BUTTON_L3));
    assert_eq!(report.buttons.raw(), 1 << 6);
}

#[test]
fn buttons_do_not_alias_the_axes() {
    let mut bytes = NEUTRAL;
    bytes[1] = 0xff;
    bytes[2] = 0xff;
    bytes[3..7].copy_from_slice(&[0xff, 0xff, 0x00, 0x80]);
    let report = protocol::decode_report(&bytes).expect("fixture should decode");
    assert_eq!(report.buttons.raw(), 0xffff);
    assert_eq!(report.x, -1);
    assert_eq!(report.y, i16::MIN);
}

#[test]
fn malformed_fixtures_are_rejected() {
    for length in [0usize, 1, 12, 14, 64] {
        assert_eq!(
            protocol::decode_report(&vec![0u8; length]),
            Err(DecodeError::WrongLength {
                expected: protocol::REPORT_LEN,
                actual: length,
            })
        );
    }

    let mut wrong_id = NEUTRAL;
    wrong_id[0] = 0x02;
    assert_eq!(
        protocol::decode_report(&wrong_id),
        Err(DecodeError::WrongReportId {
            expected: protocol::REPORT_ID,
            actual: 0x02,
        })
    );
}

#[test]
fn decoder_accepts_a_13_byte_slice_of_a_larger_buffer() {
    let mut buffer = [0u8; 64];
    buffer[..protocol::REPORT_LEN].copy_from_slice(&LIVE);
    let report = protocol::decode_report(&buffer[..protocol::REPORT_LEN]).expect("exact-length slice should decode");
    assert_eq!(report.x, 22037);
}

#[test]
fn decoder_rejects_a_padded_buffer() {
    let mut buffer = [0u8; 64];
    buffer[..protocol::REPORT_LEN].copy_from_slice(&LIVE);
    assert!(protocol::decode_report(&buffer).is_err());
}

#[test]
fn button_bits_are_numbered_from_one() {
    assert!(Buttons::from_raw(1).is_pressed(1));
    assert!(Buttons::from_raw(1 << 15).is_pressed(16));
    assert!(!Buttons::from_raw(1).is_pressed(0));
    assert!(!Buttons::from_raw(1).is_pressed(17));
}

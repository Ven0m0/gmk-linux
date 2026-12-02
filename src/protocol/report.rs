//! Strict decoder for the GMK HID input report.
//!
//! The layout below was verified on a 0483:5750 unit with Windows HID
//! (`HidP_GetUsageValue`) and with libusb interrupt reads. It is not taken from
//! the legacy protocol description: that description disagrees from payload
//! byte 6 onward.

use std::error::Error;
use std::fmt;

/// HID report ID carried in byte 0 of every input report.
pub const REPORT_ID: u8 = 0x01;

/// Full report length, including the report ID.
pub const REPORT_LEN: usize = 13;

/// Payload length, excluding the report ID.
pub const PAYLOAD_LEN: usize = 12;

/// Number of declared HID buttons.
pub const BUTTON_COUNT: u8 = 16;

/// HID usage of the button labelled A (button 13).
pub const BUTTON_A: u8 = 13;

/// HID usage of the stick click (button 7), present only on L3 models.
pub const BUTTON_L3: u8 = 7;

/// Button bits, numbered from 1 (least significant bit of the first byte).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buttons(u16);

impl Buttons {
    /// Builds a button set from the two little-endian button bytes.
    pub const fn from_raw(raw: u16) -> Self {
        Self(raw)
    }

    /// Returns the raw two-byte button field.
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns whether a one-based HID button usage is pressed.
    pub const fn is_pressed(self, button: u8) -> bool {
        button >= 1 && button <= BUTTON_COUNT && (self.0 & (1u16 << (button - 1))) != 0
    }

    /// Returns whether the A button is pressed.
    pub const fn a(self) -> bool {
        self.is_pressed(BUTTON_A)
    }

    /// Returns whether the stick click (L3) is pressed.
    pub const fn l3(self) -> bool {
        self.is_pressed(BUTTON_L3)
    }
}

/// One decoded input report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub buttons: Buttons,
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub rx: i16,
    pub ry: u8,
    pub rz: u8,
}

impl Report {
    /// The all-zero report emitted while the controller is at rest.
    pub const fn neutral() -> Self {
        Self {
            buttons: Buttons::from_raw(0),
            x: 0,
            y: 0,
            z: 0,
            rx: 0,
            ry: 0,
            rz: 0,
        }
    }
}

/// Reasons a report cannot be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The transport delivered a report with the wrong number of bytes.
    WrongLength { expected: usize, actual: usize },
    /// The first byte was not the expected HID report ID.
    WrongReportId { expected: u8, actual: u8 },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, actual } => {
                write!(f, "expected a {expected}-byte report, got {actual} bytes")
            }
            Self::WrongReportId { expected, actual } => {
                write!(f, "expected report ID {expected:#04x}, got {actual:#04x}")
            }
        }
    }
}

impl Error for DecodeError {}

/// Decodes a complete report, validating the length and the report ID.
pub fn decode_report(bytes: &[u8]) -> Result<Report, DecodeError> {
    if bytes.len() != REPORT_LEN {
        return Err(DecodeError::WrongLength {
            expected: REPORT_LEN,
            actual: bytes.len(),
        });
    }

    if bytes[0] != REPORT_ID {
        return Err(DecodeError::WrongReportId {
            expected: REPORT_ID,
            actual: bytes[0],
        });
    }

    let mut payload = [0u8; PAYLOAD_LEN];
    payload.copy_from_slice(&bytes[1..]);
    Ok(decode_payload(&payload))
}

/// Decodes the 12-byte payload after the report ID.
///
/// This is public so fixture tests can describe reports without repeating the
/// report ID, and so a future transport that strips the ID can reuse the same
/// field decoding.
pub fn decode_payload(payload: &[u8; PAYLOAD_LEN]) -> Report {
    Report {
        buttons: Buttons::from_raw(u16::from_le_bytes([payload[0], payload[1]])),
        x: i16::from_le_bytes([payload[2], payload[3]]),
        y: i16::from_le_bytes([payload[4], payload[5]]),
        z: i16::from_le_bytes([payload[6], payload[7]]),
        rx: i16::from_le_bytes([payload[8], payload[9]]),
        ry: payload[10],
        rz: payload[11],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_neutral_report() {
        let bytes = [0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let report = decode_report(&bytes).expect("neutral report should decode");
        assert_eq!(report, Report::neutral());
    }

    #[test]
    fn decodes_verified_live_report() {
        // Captured while the stick was right and slightly up.
        let bytes = [0x01, 0x00, 0x00, 0x15, 0x56, 0xb0, 0xa1, 0, 0, 0, 0, 0, 0];
        let report = decode_report(&bytes).expect("report should decode");
        assert_eq!(report.x, 22037);
        assert_eq!(report.y, -24144);
        assert_eq!(report.z, 0);
        assert_eq!(report.rx, 0);
        assert_eq!(report.ry, 0);
        assert_eq!(report.rz, 0);
        assert!(!report.buttons.a());
        assert!(!report.buttons.l3());
    }

    #[test]
    fn rejects_wrong_lengths() {
        for length in [0usize, 1, 12, 14, 64] {
            let bytes = vec![0u8; length];
            assert_eq!(
                decode_report(&bytes),
                Err(DecodeError::WrongLength {
                    expected: REPORT_LEN,
                    actual: length,
                })
            );
        }
    }

    #[test]
    fn rejects_wrong_report_id() {
        for id in [0x00u8, 0x02, 0xff] {
            let mut bytes = [0u8; REPORT_LEN];
            bytes[0] = id;
            assert_eq!(
                decode_report(&bytes),
                Err(DecodeError::WrongReportId {
                    expected: REPORT_ID,
                    actual: id,
                })
            );
        }
    }

    #[test]
    fn buttons_are_numbered_from_one() {
        assert!(Buttons::from_raw(1 << 0).is_pressed(1));
        assert!(Buttons::from_raw(1 << 6).is_pressed(7));
        assert!(Buttons::from_raw(1 << 12).is_pressed(13));
        assert!(Buttons::from_raw(1 << 15).is_pressed(16));
        assert!(!Buttons::from_raw(0).is_pressed(1));
    }

    #[test]
    fn a_and_l3_use_verified_usages() {
        assert!(Buttons::from_raw(1 << 12).a());
        assert!(!Buttons::from_raw(1 << 11).a());
        assert!(Buttons::from_raw(1 << 6).l3());
        assert!(!Buttons::from_raw(1 << 7).l3());
    }

    #[test]
    fn out_of_range_buttons_are_never_pressed() {
        let all = Buttons::from_raw(u16::MAX);
        assert!(!all.is_pressed(0));
        assert!(!all.is_pressed(17));
        assert!(!all.is_pressed(u8::MAX));
    }

    #[test]
    fn decodes_axis_boundaries() {
        let payload = [0, 0, 0x00, 0x80, 0xff, 0x7f, 0xff, 0xff, 0x00, 0x00, 0x00, 0xff];
        let report = decode_payload(&payload);
        assert_eq!(report.x, i16::MIN);
        assert_eq!(report.y, i16::MAX);
        assert_eq!(report.z, -1);
        assert_eq!(report.rx, 0);
        assert_eq!(report.ry, 0);
        assert_eq!(report.rz, 0xff);
    }

    #[test]
    fn decodes_buttons_and_all_remaining_fields() {
        let payload = [
            0b0000_0001,
            0b0001_0000, // button 1 and button 13 (A)
            0x34,
            0x12,
            0x78,
            0x56,
            0xbc,
            0x9a,
            0xf0,
            0xde,
            0x42,
            0x99,
        ];
        let report = decode_payload(&payload);
        assert_eq!(report.buttons.raw(), 0x1001);
        assert!(report.buttons.is_pressed(1));
        assert!(report.buttons.a());
        assert_eq!(report.x, 0x1234);
        assert_eq!(report.y, 0x5678);
        assert_eq!(report.z, -0x6544);
        assert_eq!(report.rx, -0x2110);
        assert_eq!(report.ry, 0x42);
        assert_eq!(report.rz, 0x99);
    }
}

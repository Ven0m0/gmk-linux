//! GMK report decoding.
//!
//! The wire format is a fixed 13-byte HID input report with report ID `0x01`.
//! The layout was verified against a 0483:5750 unit; see `docs/PROTOCOL.md`.

mod report;

pub use report::{
    BUTTON_A, BUTTON_COUNT, BUTTON_L3, Buttons, DecodeError, PAYLOAD_LEN, REPORT_ID, REPORT_LEN, Report,
    decode_payload, decode_report,
};

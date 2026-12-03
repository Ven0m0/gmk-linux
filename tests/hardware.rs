//! Hardware probes against an attached controller.
//!
//! Run with:
//! `cargo test --test hardware -- --ignored --nocapture`
//!
//! These tests require a supported device and, on Linux, the udev rule from
//! `udev/70-gmk-linux.rules`.

use std::time::Duration;

use gmk_linux::protocol;
use gmk_linux::usb::{self, EndpointDirection, EndpointTransferType, ReadOutcome};

#[test]
#[ignore = "requires the GMK controller attached and accessible"]
fn lists_supported_devices() {
    let devices = usb::list_devices().expect("enumeration should succeed");
    assert!(!devices.is_empty(), "no supported GMK device found");

    for device in &devices {
        assert_eq!(device.id.vendor_id, usb::VENDOR_ID);
        println!(
            "{} {} product={:?} manufacturer={:?} serial={:?} access={:?}",
            device.id,
            device.location(),
            device.product,
            device.manufacturer,
            device.serial,
            device.open_error
        );
    }
}

#[test]
#[ignore = "requires the GMK controller attached and accessible"]
fn probes_interface_and_endpoint() {
    let probe = usb::probe_device(None).expect("probe should succeed");
    assert_eq!(probe.report.interface.number, usb::INTERFACE_NUMBER);
    assert_eq!(probe.report.interface.setting, 0);
    assert_eq!(probe.report.endpoint.address, usb::ENDPOINT_ADDRESS);
    assert_eq!(probe.report.endpoint.direction, EndpointDirection::In);
    assert_eq!(probe.report.endpoint.transfer_type, EndpointTransferType::Interrupt);
    println!("{:#?}", probe.report);
}

#[test]
#[ignore = "requires the GMK controller attached and accessible"]
fn reads_and_decodes_a_report() {
    let probe = usb::probe_device(None).expect("probe should succeed");
    let device = probe.device;
    let mut buffer = [0u8; usb::MAX_REPORT_BUFFER];

    for _ in 0..20 {
        match device.read_into(&mut buffer, Duration::from_millis(500)) {
            ReadOutcome::Report(length) => {
                assert_eq!(length, protocol::REPORT_LEN);
                let report = protocol::decode_report(&buffer[..length]).expect("hardware report should decode");
                println!("{report:?}");
                return;
            }
            ReadOutcome::Timeout => continue,
            other => panic!("unexpected read outcome: {other:?}"),
        }
    }

    panic!("no report received after 10 seconds");
}

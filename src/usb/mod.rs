//! USB discovery, descriptor inspection, and transport.
//!
//! Only the exact GMK vendor/product pairs are enumerated. The transport
//! claims interface 0 and reads endpoint `0x81`; descriptor values are
//! reported as observed and are not used to override the verified report
//! length.

pub mod device;
pub mod transport;

pub use device::{
    ConfigSummary, DeviceDescriptorSummary, DeviceInfo, EndpointDirection, EndpointSummary, EndpointTransferType,
    HidDescriptorSummary, InterfaceSummary, Probe, ProbeReport, list_devices, parse_hid_descriptor, probe_device,
};
pub use transport::{OpenDevice, ReadOutcome, ReadReport};

use std::error::Error;
use std::fmt;
use std::time::Duration;

/// USB vendor ID shared by the supported GMK devices.
pub const VENDOR_ID: u16 = 0x0483;
/// The only interface the device exposes.
pub const INTERFACE_NUMBER: u8 = 0;
/// Interrupt IN endpoint used for input reports.
pub const ENDPOINT_ADDRESS: u8 = 0x81;
/// The report is 13 bytes, but endpoint descriptors on this firmware disagree.
/// Use a comfortably larger buffer for interrupt reads.
pub const MAX_REPORT_BUFFER: usize = 64;
/// Blocking read timeout. A timeout means "no input yet", not disconnect.
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_millis(500);

/// A device model known to use the verified report format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SupportedDevice {
    pub product_id: u16,
    pub model: &'static str,
    pub has_l3: bool,
}

/// Supported product IDs. PID 0x5740 is deliberately absent.
pub const SUPPORTED_DEVICES: &[SupportedDevice] = &[
    SupportedDevice {
        product_id: 0x5750,
        model: "GMK Joystick",
        has_l3: false,
    },
    SupportedDevice {
        product_id: 0x5751,
        model: "GMK Joystick (L3)",
        has_l3: true,
    },
];

/// Look up a supported product by ID.
pub fn supported_device(product_id: u16) -> Option<&'static SupportedDevice> {
    SUPPORTED_DEVICES.iter().find(|device| device.product_id == product_id)
}

/// A vendor/product pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeviceId {
    pub vendor_id: u16,
    pub product_id: u16,
}

impl DeviceId {
    pub const fn new(vendor_id: u16, product_id: u16) -> Self {
        Self { vendor_id, product_id }
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:{:04x}", self.vendor_id, self.product_id)
    }
}

/// Optional `VID:PID` filter parsed from the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceSelector {
    vendor_id: u16,
    product_id: u16,
}

impl DeviceSelector {
    /// Builds a selector from explicit IDs.
    pub const fn new(vendor_id: u16, product_id: u16) -> Self {
        Self { vendor_id, product_id }
    }

    /// Parse `VID:PID` with optional `0x` prefixes and surrounding whitespace.
    pub fn parse(value: &str) -> Result<Self, SelectorError> {
        let value = value.trim();
        if value.is_empty() {
            return Err(SelectorError::Empty);
        }

        let (vendor, product) = value.split_once(':').ok_or(SelectorError::MissingSeparator)?;
        if product.contains(':') {
            return Err(SelectorError::TooManyParts);
        }

        let vendor_id = parse_hex_u16(vendor).map_err(|_| SelectorError::InvalidVendorId(vendor.trim().to_owned()))?;
        let product_id =
            parse_hex_u16(product).map_err(|_| SelectorError::InvalidProductId(product.trim().to_owned()))?;

        Ok(Self { vendor_id, product_id })
    }

    pub const fn vendor_id(self) -> u16 {
        self.vendor_id
    }

    pub const fn product_id(self) -> u16 {
        self.product_id
    }
}

impl fmt::Display for DeviceSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:{:04x}", self.vendor_id, self.product_id)
    }
}

fn parse_hex_u16(value: &str) -> Result<u16, std::num::ParseIntError> {
    let value = value.trim();
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    u16::from_str_radix(value, 16)
}

/// Errors from parsing a [`DeviceSelector`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectorError {
    Empty,
    MissingSeparator,
    TooManyParts,
    InvalidVendorId(String),
    InvalidProductId(String),
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("device selector is empty; use VID:PID, for example 0483:5750"),
            Self::MissingSeparator => f.write_str("device selector must use VID:PID form, for example 0483:5750"),
            Self::TooManyParts => f.write_str("device selector has too many ':' separators"),
            Self::InvalidVendorId(value) => {
                write!(f, "invalid vendor ID '{value}'; expected hexadecimal")
            }
            Self::InvalidProductId(value) => {
                write!(f, "invalid product ID '{value}'; expected hexadecimal")
            }
        }
    }
}

impl Error for SelectorError {}

/// Errors from selecting one device out of the attached set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    NoSupportedDevice,
    UnsupportedDevice(DeviceSelector),
    NoMatchingDevice(DeviceSelector),
    AmbiguousDevice { count: usize },
}

impl fmt::Display for SelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSupportedDevice => f.write_str("no supported GMK device found; expected 0483:5750 or 0483:5751"),
            Self::UnsupportedDevice(selector) => {
                write!(f, "{selector} is not a supported GMK device")
            }
            Self::NoMatchingDevice(selector) => {
                write!(f, "no attached device matches {selector}")
            }
            Self::AmbiguousDevice { count } => write!(
                f,
                "{count} supported devices are attached; use --device VID:PID to choose a model, \
                 or disconnect the extra devices"
            ),
        }
    }
}

impl Error for SelectionError {}

/// Choose the index of the device to open.
///
/// `None` selects the only supported device and fails when several are
/// attached. A selector must name a supported pair and an attached device.
pub fn select_device(devices: &[DeviceId], selector: Option<DeviceSelector>) -> Result<usize, SelectionError> {
    if devices.is_empty() {
        return Err(SelectionError::NoSupportedDevice);
    }

    match selector {
        None => {
            if devices.len() == 1 {
                Ok(0)
            } else {
                Err(SelectionError::AmbiguousDevice { count: devices.len() })
            }
        }
        Some(selector) => {
            if supported_device(selector.product_id).is_none() || selector.vendor_id != VENDOR_ID {
                return Err(SelectionError::UnsupportedDevice(selector));
            }

            let matches: Vec<usize> = devices
                .iter()
                .enumerate()
                .filter(|(_, device)| {
                    device.vendor_id == selector.vendor_id && device.product_id == selector.product_id
                })
                .map(|(index, _)| index)
                .collect();

            match matches.as_slice() {
                [] => Err(SelectionError::NoMatchingDevice(selector)),
                [index] => Ok(*index),
                _ => Err(SelectionError::AmbiguousDevice { count: matches.len() }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selector(value: &str) -> DeviceSelector {
        DeviceSelector::parse(value).expect("selector should parse")
    }

    #[test]
    fn parses_plain_and_prefixed_selectors() {
        let plain = selector("0483:5750");
        assert_eq!((plain.vendor_id(), plain.product_id()), (0x0483, 0x5750));
        let prefixed = selector("0x0483:0x5751");
        assert_eq!((prefixed.vendor_id(), prefixed.product_id()), (0x0483, 0x5751));
        let spaced = selector(" 483 : 5750 ");
        assert_eq!((spaced.vendor_id(), spaced.product_id()), (0x0483, 0x5750));
        assert_eq!(plain.to_string(), "0483:5750");
    }

    #[test]
    fn rejects_malformed_selectors() {
        assert_eq!(DeviceSelector::parse(""), Err(SelectorError::Empty));
        assert_eq!(DeviceSelector::parse("0483"), Err(SelectorError::MissingSeparator));
        assert_eq!(DeviceSelector::parse("0483:5750:1"), Err(SelectorError::TooManyParts));
        assert!(matches!(
            DeviceSelector::parse("zzzz:5750"),
            Err(SelectorError::InvalidVendorId(_))
        ));
        assert!(matches!(
            DeviceSelector::parse("0483:zzzz"),
            Err(SelectorError::InvalidProductId(_))
        ));
    }

    #[test]
    fn selects_the_only_device_without_a_filter() {
        let devices = [DeviceId::new(VENDOR_ID, 0x5750)];
        assert_eq!(select_device(&devices, None), Ok(0));
    }

    #[test]
    fn refuses_an_ambiguous_set_without_a_filter() {
        let devices = [DeviceId::new(VENDOR_ID, 0x5750), DeviceId::new(VENDOR_ID, 0x5751)];
        assert_eq!(
            select_device(&devices, None),
            Err(SelectionError::AmbiguousDevice { count: 2 })
        );
    }

    #[test]
    fn selects_an_explicit_supported_device() {
        let devices = [DeviceId::new(VENDOR_ID, 0x5750), DeviceId::new(VENDOR_ID, 0x5751)];
        assert_eq!(select_device(&devices, Some(selector("0483:5751"))), Ok(1));
    }

    #[test]
    fn refuses_duplicate_identical_devices_with_a_filter() {
        let devices = [DeviceId::new(VENDOR_ID, 0x5750), DeviceId::new(VENDOR_ID, 0x5750)];
        assert_eq!(
            select_device(&devices, Some(selector("0483:5750"))),
            Err(SelectionError::AmbiguousDevice { count: 2 })
        );
    }

    #[test]
    fn rejects_unsupported_and_absent_devices() {
        let devices = [DeviceId::new(VENDOR_ID, 0x5750)];
        assert_eq!(
            select_device(&devices, Some(selector("0483:5740"))),
            Err(SelectionError::UnsupportedDevice(selector("0483:5740")))
        );
        assert_eq!(
            select_device(&devices, Some(selector("0483:5751"))),
            Err(SelectionError::NoMatchingDevice(selector("0483:5751")))
        );
        assert_eq!(select_device(&[], None), Err(SelectionError::NoSupportedDevice));
    }

    #[test]
    fn supported_models_carry_the_l3_capability() {
        assert!(!supported_device(0x5750).expect("5750 supported").has_l3);
        assert!(supported_device(0x5751).expect("5751 supported").has_l3);
        assert!(supported_device(0x5740).is_none());
    }
}

//! USB discovery and descriptor inspection.
//!
//! Only the exact GMK vendor/product pairs are enumerated. The probe verifies
//! that interface 0 exposes endpoint `0x81` as an interrupt IN endpoint before
//! claiming it. Descriptor values are reported as observed; the verified
//! 13-byte report length comes from the protocol layer, not from the HID
//! descriptor, which is inconsistent on this firmware.

use anyhow::{Context, Result, anyhow, bail};
use rusb::Context as RusbContext;
use rusb::{Device, DeviceHandle, Direction, TransferType, UsbContext};

use crate::protocol;

use super::transport::OpenDevice;
use super::{
    DEFAULT_READ_TIMEOUT, DeviceId, DeviceSelector, ENDPOINT_ADDRESS, INTERFACE_NUMBER, VENDOR_ID, select_device,
    supported_device,
};

/// Public information about one attached supported device.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub model: &'static str,
    pub has_l3: bool,
    pub bus: u8,
    pub address: u8,
    pub port_numbers: Vec<u8>,
    pub speed: String,
    pub usb_version: String,
    pub device_version: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    /// Populated by `list` when the device cannot be opened, usually because
    /// the udev rule is missing or another process owns the interface.
    pub open_error: Option<String>,
}

impl DeviceInfo {
    /// Human-readable bus/address and, when available, port path.
    pub fn location(&self) -> String {
        if self.port_numbers.is_empty() {
            format!("bus {} address {}", self.bus, self.address)
        } else {
            let ports = self
                .port_numbers
                .iter()
                .map(|port| port.to_string())
                .collect::<Vec<_>>()
                .join(".");
            format!("bus {} address {} (port {})", self.bus, self.address, ports)
        }
    }
}

/// USB device descriptor fields worth printing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDescriptorSummary {
    pub usb_version: String,
    pub device_version: String,
    pub class_code: u8,
    pub sub_class_code: u8,
    pub protocol_code: u8,
    pub vendor_id: u16,
    pub product_id: u16,
    pub max_packet_size: u8,
    pub num_configurations: u8,
}

impl From<&rusb::DeviceDescriptor> for DeviceDescriptorSummary {
    fn from(descriptor: &rusb::DeviceDescriptor) -> Self {
        Self {
            usb_version: format_version(descriptor.usb_version()),
            device_version: format_version(descriptor.device_version()),
            class_code: descriptor.class_code(),
            sub_class_code: descriptor.sub_class_code(),
            protocol_code: descriptor.protocol_code(),
            vendor_id: descriptor.vendor_id(),
            product_id: descriptor.product_id(),
            max_packet_size: descriptor.max_packet_size(),
            num_configurations: descriptor.num_configurations(),
        }
    }
}

/// One alternate setting of one interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceSummary {
    pub number: u8,
    pub setting: u8,
    pub class_code: u8,
    pub sub_class_code: u8,
    pub protocol_code: u8,
    pub endpoints: Vec<EndpointSummary>,
    pub hid: Option<HidDescriptorSummary>,
}

impl<'a> From<&rusb::InterfaceDescriptor<'a>> for InterfaceSummary {
    fn from(descriptor: &rusb::InterfaceDescriptor<'a>) -> Self {
        Self {
            number: descriptor.interface_number(),
            setting: descriptor.setting_number(),
            class_code: descriptor.class_code(),
            sub_class_code: descriptor.sub_class_code(),
            protocol_code: descriptor.protocol_code(),
            endpoints: descriptor
                .endpoint_descriptors()
                .map(|endpoint| EndpointSummary::from(&endpoint))
                .collect(),
            hid: parse_hid_descriptor(descriptor.extra()),
        }
    }
}

/// One endpoint descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointSummary {
    pub address: u8,
    pub number: u8,
    pub direction: EndpointDirection,
    pub transfer_type: EndpointTransferType,
    pub max_packet_size: u16,
    pub interval: u8,
}

impl EndpointSummary {
    pub const fn is_interrupt_in(&self) -> bool {
        matches!(self.direction, EndpointDirection::In) && matches!(self.transfer_type, EndpointTransferType::Interrupt)
    }
}

impl<'a> From<&rusb::EndpointDescriptor<'a>> for EndpointSummary {
    fn from(descriptor: &rusb::EndpointDescriptor<'a>) -> Self {
        Self {
            address: descriptor.address(),
            number: descriptor.number(),
            direction: descriptor.direction().into(),
            transfer_type: descriptor.transfer_type().into(),
            max_packet_size: descriptor.max_packet_size(),
            interval: descriptor.interval(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointDirection {
    In,
    Out,
}

impl EndpointDirection {
    pub const fn label(self) -> &'static str {
        match self {
            Self::In => "IN",
            Self::Out => "OUT",
        }
    }
}

impl From<Direction> for EndpointDirection {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::In => Self::In,
            Direction::Out => Self::Out,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointTransferType {
    Control,
    Isochronous,
    Bulk,
    Interrupt,
}

impl EndpointTransferType {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Isochronous => "isochronous",
            Self::Bulk => "bulk",
            Self::Interrupt => "interrupt",
        }
    }
}

impl From<TransferType> for EndpointTransferType {
    fn from(transfer_type: TransferType) -> Self {
        match transfer_type {
            TransferType::Control => Self::Control,
            TransferType::Isochronous => Self::Isochronous,
            TransferType::Bulk => Self::Bulk,
            TransferType::Interrupt => Self::Interrupt,
        }
    }
}

/// HID class descriptor found in the interface's extra bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidDescriptorSummary {
    pub bcd_hid: String,
    pub country_code: u8,
    pub descriptor_type: u8,
    pub descriptor_length: u16,
    pub raw: Vec<u8>,
}

/// Parses the first HID descriptor from interface class-specific bytes.
///
/// The declared length is reported verbatim. On the tested firmware it is
/// inconsistent with the actual reports, so callers must not use it as the
/// report length.
pub fn parse_hid_descriptor(extra: &[u8]) -> Option<HidDescriptorSummary> {
    let mut offset = 0;
    while offset + 9 <= extra.len() {
        let length = usize::from(extra[offset]);
        if length < 2 || offset + length > extra.len() {
            break;
        }

        if extra[offset + 1] == 0x21 && length >= 9 {
            let bcd_hid = u16::from_le_bytes([extra[offset + 2], extra[offset + 3]]);
            let descriptor_length = u16::from_le_bytes([extra[offset + 7], extra[offset + 8]]);
            return Some(HidDescriptorSummary {
                bcd_hid: format_bcd(bcd_hid),
                country_code: extra[offset + 4],
                descriptor_type: extra[offset + 6],
                descriptor_length,
                raw: extra[offset..offset + length].to_vec(),
            });
        }

        offset += length;
    }
    None
}

/// One configuration descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSummary {
    pub number: u8,
    pub total_length: u16,
    pub num_interfaces: u8,
    pub self_powered: bool,
    pub remote_wakeup: bool,
    pub max_power_ma: u16,
    pub interfaces: Vec<InterfaceSummary>,
}

impl From<&rusb::ConfigDescriptor> for ConfigSummary {
    fn from(config: &rusb::ConfigDescriptor) -> Self {
        let mut interfaces = Vec::new();
        for interface in config.interfaces() {
            for descriptor in interface.descriptors() {
                interfaces.push(InterfaceSummary::from(&descriptor));
            }
        }

        Self {
            number: config.number(),
            total_length: config.total_length(),
            num_interfaces: config.num_interfaces(),
            self_powered: config.self_powered(),
            remote_wakeup: config.remote_wakeup(),
            max_power_ma: config.max_power(),
            interfaces,
        }
    }
}

/// Descriptor and probe diagnostics for one device.
#[derive(Debug, Clone)]
pub struct ProbeReport {
    pub info: DeviceInfo,
    pub device_descriptor: DeviceDescriptorSummary,
    pub config: ConfigSummary,
    pub interface: InterfaceSummary,
    pub endpoint: EndpointSummary,
    pub kernel_driver_active: Option<bool>,
    pub detached_kernel_driver: bool,
    pub hid_report_descriptor: Option<Vec<u8>>,
    pub raw_config_descriptor: Option<Vec<u8>>,
    pub diagnostics: Vec<String>,
}

/// An opened device together with its probe report.
pub struct Probe {
    pub report: ProbeReport,
    pub device: OpenDevice,
}

struct EnumeratedDevice {
    device: Device<RusbContext>,
    descriptor: rusb::DeviceDescriptor,
    id: DeviceId,
    bus: u8,
    address: u8,
    port_numbers: Vec<u8>,
    speed: String,
    usb_version: String,
    device_version: String,
    model: &'static str,
    has_l3: bool,
}

impl EnumeratedDevice {
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            id: self.id,
            model: self.model,
            has_l3: self.has_l3,
            bus: self.bus,
            address: self.address,
            port_numbers: self.port_numbers.clone(),
            speed: self.speed.clone(),
            usb_version: self.usb_version.clone(),
            device_version: self.device_version.clone(),
            manufacturer: None,
            product: None,
            serial: None,
            open_error: None,
        }
    }
}

fn enumerate_supported() -> Result<Vec<EnumeratedDevice>> {
    let context = RusbContext::new().context("failed to initialize libusb")?;
    let devices = context.devices().context("failed to enumerate USB devices")?;
    let mut found = Vec::new();

    for device in devices.iter() {
        let descriptor = match device.device_descriptor() {
            Ok(descriptor) => descriptor,
            // A device can disappear between enumeration and descriptor read.
            Err(_) => continue,
        };

        if descriptor.vendor_id() != VENDOR_ID {
            continue;
        }
        let Some(supported) = supported_device(descriptor.product_id()) else {
            continue;
        };

        let bus = device.bus_number();
        let address = device.address();
        let port_numbers = device.port_numbers().unwrap_or_default();
        let speed = speed_label(device.speed()).to_string();

        found.push(EnumeratedDevice {
            device,
            id: DeviceId::new(descriptor.vendor_id(), descriptor.product_id()),
            bus,
            address,
            port_numbers,
            speed,
            usb_version: format_version(descriptor.usb_version()),
            device_version: format_version(descriptor.device_version()),
            model: supported.model,
            has_l3: supported.has_l3,
            descriptor,
        });
    }

    Ok(found)
}

/// Lists attached supported devices. Devices that cannot be opened are still
/// listed, with the access error recorded in [`DeviceInfo::open_error`].
pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    let enumerated = enumerate_supported()?;
    let mut infos = Vec::with_capacity(enumerated.len());

    for entry in enumerated {
        let mut info = entry.info();
        match entry.device.open() {
            Ok(handle) => {
                let (manufacturer, product, serial) = read_strings(&handle, &entry.descriptor);
                info.manufacturer = manufacturer;
                info.product = product;
                info.serial = serial;
            }
            Err(error) => {
                info.open_error = Some(open_error_message(error));
            }
        }
        infos.push(info);
    }

    Ok(infos)
}

/// Opens one supported device, verifies interface 0 and endpoint 0x81, claims
/// the interface, and collects descriptor diagnostics.
pub fn probe_device(selector: Option<DeviceSelector>) -> Result<Probe> {
    let enumerated = enumerate_supported()?;
    let ids: Vec<DeviceId> = enumerated.iter().map(|entry| entry.id).collect();
    let index = select_device(&ids, selector).map_err(anyhow::Error::new)?;
    let entry = enumerated
        .into_iter()
        .nth(index)
        .context("selected device disappeared during enumeration")?;

    let handle = entry
        .device
        .open()
        .map_err(|error| anyhow!("failed to open {}: {}", entry.id, open_error_message(error)))?;

    let (manufacturer, product, serial) = read_strings(&handle, &entry.descriptor);
    let mut info = entry.info();
    info.manufacturer = manufacturer;
    info.product = product;
    info.serial = serial;

    let config = match entry.device.active_config_descriptor() {
        Ok(config) => config,
        Err(_) => entry
            .device
            .config_descriptor(1)
            .context("failed to read configuration descriptor")?,
    };

    let interface_desc = config
        .interfaces()
        .find_map(|interface| {
            interface.descriptors().find(|descriptor| {
                descriptor.interface_number() == INTERFACE_NUMBER && descriptor.setting_number() == 0
            })
        })
        .with_context(|| format!("interface {INTERFACE_NUMBER} setting 0 not found"))?;

    let endpoint_desc = interface_desc
        .endpoint_descriptors()
        .find(|endpoint| endpoint.address() == ENDPOINT_ADDRESS)
        .with_context(|| format!("endpoint {ENDPOINT_ADDRESS:#04x} not found on interface {INTERFACE_NUMBER}"))?;

    if endpoint_desc.direction() != Direction::In {
        bail!("endpoint {ENDPOINT_ADDRESS:#04x} is not an IN endpoint");
    }
    if endpoint_desc.transfer_type() != TransferType::Interrupt {
        bail!("endpoint {ENDPOINT_ADDRESS:#04x} is not an interrupt endpoint");
    }

    let interface = InterfaceSummary::from(&interface_desc);
    let endpoint = EndpointSummary::from(&endpoint_desc);

    let device = OpenDevice::open(handle, INTERFACE_NUMBER, ENDPOINT_ADDRESS, endpoint.max_packet_size)?;
    let kernel_driver_active = device.kernel_driver_active();
    let detached_kernel_driver = device.detached_kernel_driver();

    let mut diagnostics = Vec::new();
    match &interface.hid {
        Some(hid) => {
            if hid.descriptor_length != protocol::REPORT_LEN as u16 {
                diagnostics.push(format!(
                    "HID descriptor declares {} bytes for the report descriptor, but actual reports are {} bytes; treat the descriptor as unreliable",
                    hid.descriptor_length,
                    protocol::REPORT_LEN
                ));
            }
        }
        None => diagnostics.push("no HID descriptor found in the interface class-specific bytes".to_string()),
    }

    let hid_report_descriptor = {
        let request_length = interface
            .hid
            .as_ref()
            .map_or(256, |hid| usize::from(hid.descriptor_length).clamp(1, 512));
        match device.read_hid_report_descriptor(request_length, DEFAULT_READ_TIMEOUT) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                diagnostics.push(format!("failed to read the HID report descriptor: {error}"));
                None
            }
        }
    };

    let raw_config_descriptor = match device.read_raw_config_descriptor(DEFAULT_READ_TIMEOUT) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            diagnostics.push(format!("failed to read the raw configuration descriptor: {error}"));
            None
        }
    };

    Ok(Probe {
        report: ProbeReport {
            info,
            device_descriptor: DeviceDescriptorSummary::from(&entry.descriptor),
            config: ConfigSummary::from(&config),
            interface,
            endpoint,
            kernel_driver_active,
            detached_kernel_driver,
            hid_report_descriptor,
            raw_config_descriptor,
            diagnostics,
        },
        device,
    })
}

fn read_strings(
    handle: &DeviceHandle<RusbContext>,
    descriptor: &rusb::DeviceDescriptor,
) -> (Option<String>, Option<String>, Option<String>) {
    let manufacturer = handle
        .read_manufacturer_string_ascii(descriptor)
        .ok()
        .filter(|value| !value.is_empty());
    let product = handle
        .read_product_string_ascii(descriptor)
        .ok()
        .filter(|value| !value.is_empty());
    let serial = handle
        .read_serial_number_string_ascii(descriptor)
        .ok()
        .filter(|value| !value.is_empty());
    (manufacturer, product, serial)
}

fn open_error_message(error: rusb::Error) -> String {
    match error {
        rusb::Error::Access => {
            "permission denied; install udev/99-gmk-linux.rules and reconnect the device".to_string()
        }
        rusb::Error::Busy => "device is busy; another process may have claimed the interface".to_string(),
        rusb::Error::NoDevice => "device disappeared".to_string(),
        rusb::Error::NotFound => "device not found".to_string(),
        rusb::Error::NotSupported => "operation not supported by the platform USB backend".to_string(),
        rusb::Error::Timeout => "operation timed out".to_string(),
        other => other.to_string(),
    }
}

fn speed_label(speed: rusb::Speed) -> &'static str {
    match speed {
        rusb::Speed::Low => "low",
        rusb::Speed::Full => "full",
        rusb::Speed::High => "high",
        rusb::Speed::Super => "super",
        rusb::Speed::SuperPlus => "super+",
        _ => "unknown",
    }
}

fn format_version(version: rusb::Version) -> String {
    format!("{}.{:x}{:x}", version.major(), version.minor(), version.sub_minor())
}

fn format_bcd(value: u16) -> String {
    format!("{}.{:02x}", value >> 8, value & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_parsed_hid_descriptor() {
        let extra = [0x09, 0x21, 0x11, 0x01, 0x00, 0x01, 0x22, 0x41, 0x00];
        let hid = parse_hid_descriptor(&extra).expect("HID descriptor should parse");
        assert_eq!(hid.bcd_hid, "1.11");
        assert_eq!(hid.country_code, 0);
        assert_eq!(hid.descriptor_type, 0x22);
        assert_eq!(hid.descriptor_length, 0x0041);
        assert_eq!(hid.raw, extra);
    }

    #[test]
    fn parses_the_raw_hid_descriptor_and_preserves_its_bad_length() {
        let extra = [0x09, 0x21, 0x10, 0x01, 0x00, 0x01, 0x22, 0x00, 0x14];
        let hid = parse_hid_descriptor(&extra).expect("HID descriptor should parse");
        assert_eq!(hid.bcd_hid, "1.10");
        assert_eq!(hid.descriptor_length, 0x1400);
    }

    #[test]
    fn ignores_absent_or_truncated_hid_descriptors() {
        assert_eq!(parse_hid_descriptor(&[]), None);
        assert_eq!(parse_hid_descriptor(&[0x09, 0x21]), None);
        assert_eq!(parse_hid_descriptor(&[0x09, 0x22, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn formats_bcd_versions() {
        assert_eq!(format_bcd(0x0100), "1.00");
        assert_eq!(format_bcd(0x0110), "1.10");
        assert_eq!(format_bcd(0x0111), "1.11");
        assert_eq!(format_bcd(0x0200), "2.00");
    }

    #[test]
    fn interrupt_in_predicate_is_strict() {
        let endpoint = EndpointSummary {
            address: ENDPOINT_ADDRESS,
            number: 1,
            direction: EndpointDirection::In,
            transfer_type: EndpointTransferType::Interrupt,
            max_packet_size: 13,
            interval: 1,
        };
        assert!(endpoint.is_interrupt_in());

        let wrong_direction = EndpointSummary {
            direction: EndpointDirection::Out,
            ..endpoint
        };
        assert!(!wrong_direction.is_interrupt_in());

        let wrong_transfer = EndpointSummary {
            transfer_type: EndpointTransferType::Bulk,
            ..endpoint
        };
        assert!(!wrong_transfer.is_interrupt_in());
    }
}

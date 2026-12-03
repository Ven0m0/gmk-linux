//! USB interface claim, interrupt reads, and cleanup.
//!
//! The kernel HID driver usually owns interface 0. The transport detaches it
//! only when the claim fails with `Busy` and a driver is actually attached,
//! then reattaches it when the handle is dropped. Reads use a finite timeout;
//! a timeout means idle, not disconnect.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rusb::Context as RusbContext;
use rusb::DeviceHandle;

use crate::protocol;

/// An opened device with interface 0 claimed.
pub struct OpenDevice {
    handle: DeviceHandle<RusbContext>,
    interface: u8,
    endpoint: u8,
    max_packet_size: u16,
    claimed: bool,
    detached_kernel_driver: bool,
    kernel_driver_active: Option<bool>,
}

impl OpenDevice {
    pub(crate) fn open(
        handle: DeviceHandle<RusbContext>,
        interface: u8,
        endpoint: u8,
        max_packet_size: u16,
    ) -> Result<Self> {
        let kernel_driver_active = handle.kernel_driver_active(interface).ok();
        let detached_kernel_driver = claim_interface(&handle, interface)?;
        Ok(Self {
            handle,
            interface,
            endpoint,
            max_packet_size,
            claimed: true,
            detached_kernel_driver,
            kernel_driver_active,
        })
    }

    pub const fn interface(&self) -> u8 {
        self.interface
    }

    pub const fn endpoint(&self) -> u8 {
        self.endpoint
    }

    pub const fn kernel_driver_active(&self) -> Option<bool> {
        self.kernel_driver_active
    }

    pub const fn detached_kernel_driver(&self) -> bool {
        self.detached_kernel_driver
    }

    /// Performs one blocking interrupt read. The returned length is the number
    /// of bytes actually received, which may be less than the buffer length.
    pub fn read_into(&self, buffer: &mut [u8], timeout: Duration) -> ReadOutcome {
        let length = transfer_length(buffer.len(), self.max_packet_size);
        match self
            .handle
            .read_interrupt(self.endpoint, &mut buffer[..length], timeout)
        {
            Ok(length) => ReadOutcome::Report(length),
            Err(rusb::Error::Timeout) => ReadOutcome::Timeout,
            Err(rusb::Error::Interrupted) => ReadOutcome::Interrupted,
            Err(rusb::Error::NoDevice) => ReadOutcome::Disconnected,
            Err(error) => ReadOutcome::Error(error.to_string()),
        }
    }

    /// Reads and strictly decodes one report.
    pub fn read_report(&self, buffer: &mut [u8], timeout: Duration) -> ReadReport {
        match self.read_into(buffer, timeout) {
            ReadOutcome::Report(length) => match protocol::decode_report(&buffer[..length]) {
                Ok(report) => ReadReport::Report(report),
                Err(error) => ReadReport::Malformed(error),
            },
            ReadOutcome::Timeout => ReadReport::Timeout,
            ReadOutcome::Interrupted => ReadReport::Interrupted,
            ReadOutcome::Disconnected => ReadReport::Disconnected,
            ReadOutcome::Error(message) => ReadReport::Error(message),
        }
    }

    pub(crate) fn read_hid_report_descriptor(&self, length: usize, timeout: Duration) -> Result<Vec<u8>, rusb::Error> {
        let mut buffer = vec![0u8; length.clamp(1, 4096)];
        let read = self.handle.read_control(0x81, 0x06, 0x2200, 0, &mut buffer, timeout)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    pub(crate) fn read_raw_config_descriptor(&self, timeout: Duration) -> Result<Vec<u8>, rusb::Error> {
        let mut buffer = vec![0u8; 256];
        let read = self.handle.read_control(0x80, 0x06, 0x0200, 0, &mut buffer, timeout)?;
        buffer.truncate(read);
        Ok(buffer)
    }
}

impl Drop for OpenDevice {
    fn drop(&mut self) {
        if self.claimed {
            let _ = self.handle.release_interface(self.interface);
            self.claimed = false;
        }
        if self.detached_kernel_driver {
            let _ = self.handle.attach_kernel_driver(self.interface);
            self.detached_kernel_driver = false;
        }
    }
}

fn claim_interface(handle: &DeviceHandle<RusbContext>, interface: u8) -> Result<bool> {
    match handle.claim_interface(interface) {
        Ok(()) => Ok(false),
        Err(rusb::Error::Busy) => {
            let active = handle.kernel_driver_active(interface).unwrap_or(false);
            if !active {
                bail!(
                    "interface {interface} is busy and no kernel driver is attached; close other applications using the device"
                );
            }

            handle
                .detach_kernel_driver(interface)
                .with_context(|| format!("failed to detach the kernel driver from interface {interface}"))?;

            if let Err(error) = handle.claim_interface(interface) {
                let _ = handle.attach_kernel_driver(interface);
                return Err(anyhow!(
                    "failed to claim interface {interface} after detaching the kernel driver: {error}"
                ));
            }
            Ok(true)
        }
        Err(rusb::Error::Access) => bail!(
            "permission denied claiming interface {interface}; install udev/99-gmk-linux.rules and reconnect the device"
        ),
        Err(error) => Err(anyhow!("failed to claim interface {interface}: {error}")),
    }
}

/// An interrupt transfer may not request more than the endpoint's maximum
/// packet size. Some hosts reject an oversized transfer with an I/O error.
fn transfer_length(buffer_len: usize, max_packet_size: u16) -> usize {
    buffer_len.min(usize::from(max_packet_size.max(1)))
}

/// Result of a raw interrupt read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Report(usize),
    Timeout,
    Interrupted,
    Disconnected,
    Error(String),
}

/// Result of a read followed by strict decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadReport {
    Report(protocol::Report),
    Timeout,
    Interrupted,
    Disconnected,
    Malformed(protocol::DecodeError),
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::transfer_length;

    #[test]
    fn transfer_length_is_clamped_to_max_packet_size() {
        assert_eq!(transfer_length(64, 13), 13);
        assert_eq!(transfer_length(8, 13), 8);
        assert_eq!(transfer_length(64, 0), 1);
    }
}

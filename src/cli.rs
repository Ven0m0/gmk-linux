use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(target_os = "linux", windows))]
use anyhow::Context;
use anyhow::{Result, bail};
use clap::{Parser, Subcommand};

use crate::config::{Config, OutputMode};
use crate::protocol;
use crate::usb::{self, DeviceSelector};

#[cfg(any(target_os = "linux", windows))]
use crate::mapping::stick::{StickMapper, StickOutput};
#[cfg(target_os = "linux")]
use crate::output::uinput::VirtualOutput;
#[cfg(windows)]
use crate::output::windows::VirtualOutput;
#[cfg(any(target_os = "linux", windows))]
use std::thread;
#[cfg(any(target_os = "linux", windows))]
use std::time::Duration;

static STOP: AtomicBool = AtomicBool::new(false);
static INSTALL_STOP_HANDLER: Once = Once::new();
static STOP_HANDLER_FAILED: AtomicBool = AtomicBool::new(false);

/// Installs the Ctrl-C handler at most once per process.
fn install_stop_handler() -> Result<()> {
    INSTALL_STOP_HANDLER.call_once(|| {
        if ctrlc::set_handler(|| {
            STOP.store(true, Ordering::Relaxed);
        })
        .is_err()
        {
            STOP_HANDLER_FAILED.store(true, Ordering::Relaxed);
        }
    });

    if STOP_HANDLER_FAILED.load(Ordering::Relaxed) {
        bail!("failed to install the Ctrl-C handler");
    }
    Ok(())
}

#[derive(Debug, Parser)]
#[command(
    name = "gmk-linux",
    version,
    about = "Userspace Linux driver for GMK game controllers"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List supported GMK devices.
    List,
    /// Inspect descriptors and probe raw input reports.
    Probe {
        /// Select a device as VID:PID (for example 0483:5750).
        #[arg(long, value_name = "VID:PID")]
        device: Option<String>,
        /// Continuously print raw report bytes. Stop with Ctrl-C.
        #[arg(long)]
        dump: bool,
    },
    /// Run the driver: map the stick to a virtual gamepad or keyboard.
    Run {
        /// Path to the configuration file.
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::List => list(),
        Command::Probe { device, dump } => probe(device.as_deref(), dump),
        Command::Run { config } => run_driver(config.as_deref()),
    }
}

fn list() -> Result<()> {
    let devices = usb::list_devices()?;
    if devices.is_empty() {
        println!("No supported GMK devices found (expected 0483:5750 or 0483:5751).");
        return Ok(());
    }

    for (index, device) in devices.iter().enumerate() {
        if index > 0 {
            println!();
        }
        println!("{}  {}", device.id, device.model);
        println!("  product:      {}", optional(&device.product));
        println!("  manufacturer: {}", optional(&device.manufacturer));
        println!("  location:     {}", device.location());
        println!("  speed:        {}", device.speed);
        println!("  USB version:  {}", device.usb_version);
        println!("  device:       {}", device.device_version);
        println!(
            "  L3:           {}",
            if device.has_l3 { "present" } else { "not present" }
        );
        if let Some(serial) = &device.serial {
            println!("  serial:       {serial}");
        }
        if let Some(error) = &device.open_error {
            println!("  access:       {error}");
        }
    }
    Ok(())
}

fn probe(device: Option<&str>, dump: bool) -> Result<()> {
    let selector = device.map(DeviceSelector::parse).transpose()?;
    let usb::Probe { report, mut device } = usb::probe_device(selector)?;

    println!("Device: {}  {}", report.info.id, report.info.model);
    println!("  product:      {}", optional(&report.info.product));
    println!("  manufacturer: {}", optional(&report.info.manufacturer));
    println!("  location:     {}", report.info.location());
    println!("  speed:        {}", report.info.speed);
    println!("  USB version:  {}", report.info.usb_version);
    println!("  device:       {}", report.info.device_version);
    println!(
        "  L3:           {}",
        if report.info.has_l3 { "present" } else { "not present" }
    );
    if let Some(serial) = &report.info.serial {
        println!("  serial:       {serial}");
    }

    println!();
    println!("USB device descriptor:");
    println!(
        "  class:        {:#04x}/{:#04x}/{:#04x}",
        report.device_descriptor.class_code,
        report.device_descriptor.sub_class_code,
        report.device_descriptor.protocol_code
    );
    println!("  max packet:   {}", report.device_descriptor.max_packet_size);
    println!("  configs:      {}", report.device_descriptor.num_configurations);

    println!();
    println!("Active configuration:");
    println!("  number:       {}", report.config.number);
    println!("  total length: {} bytes", report.config.total_length);
    println!("  interfaces:   {}", report.config.num_interfaces);
    println!(
        "  power:        {} mA{}",
        report.config.max_power_ma,
        if report.config.self_powered {
            " (self-powered)"
        } else {
            ""
        }
    );
    println!(
        "  remote wake:  {}",
        if report.config.remote_wakeup { "yes" } else { "no" }
    );

    println!();
    println!("Selected interface:");
    println!("  number:       {}", report.interface.number);
    println!("  setting:      {}", report.interface.setting);
    println!(
        "  class:        {:#04x}/{:#04x}/{:#04x}",
        report.interface.class_code, report.interface.sub_class_code, report.interface.protocol_code
    );
    println!("  endpoints:    {}", report.interface.endpoints.len());

    println!();
    println!("Selected endpoint:");
    println!("  address:      {:#04x}", report.endpoint.address);
    println!("  direction:    {}", report.endpoint.direction.label());
    println!("  transfer:     {}", report.endpoint.transfer_type.label());
    println!("  max packet:   {}", report.endpoint.max_packet_size);
    println!("  interval:     {}", report.endpoint.interval);

    println!();
    if let Some(hid) = &report.interface.hid {
        println!("HID descriptor:");
        println!("  bcdHID:       {}", hid.bcd_hid);
        println!("  country:      {}", hid.country_code);
        println!(
            "  report desc:  type {:#04x}, declared {} bytes",
            hid.descriptor_type, hid.descriptor_length
        );
        println!("  raw:          {}", hex(&hid.raw));
    } else {
        println!("HID descriptor: not present in interface class-specific bytes");
    }
    if let Some(bytes) = &report.hid_report_descriptor {
        println!("HID report descriptor ({} bytes): {}", bytes.len(), hex(bytes));
    }
    if let Some(bytes) = &report.raw_config_descriptor {
        println!("Raw configuration descriptor ({} bytes): {}", bytes.len(), hex(bytes));
    }

    println!();
    println!(
        "Kernel driver before claim: {}",
        match report.kernel_driver_active {
            Some(true) => "active",
            Some(false) => "not active",
            None => "unknown",
        }
    );
    if report.detached_kernel_driver {
        println!("  detached interface 0 to claim it; reattached on release");
    }

    for diagnostic in &report.diagnostics {
        println!("Note: {diagnostic}");
    }

    println!();
    println!("Verified report format:");
    println!(
        "  length:       {} bytes (report ID {:#04x} + {} payload bytes)",
        protocol::REPORT_LEN,
        protocol::REPORT_ID,
        protocol::PAYLOAD_LEN
    );
    println!(
        "  buttons:      16; A = usage {}, L3 = usage {} ({})",
        protocol::BUTTON_A,
        protocol::BUTTON_L3,
        if report.info.has_l3 {
            "present on this model"
        } else {
            "not present on this model"
        }
    );
    println!("  axes:         X/Y int16 LE at bytes 3..6; Z/Rx int16 LE; Ry/Rz u8");
    println!("  orientation:  left = -X, right = +X, up = -Y, down = +Y");

    if dump {
        dump_reports(&mut device)?;
    } else {
        println!();
        println!("Use --dump to print raw input reports; stop with Ctrl-C.");
    }

    Ok(())
}

fn dump_reports(device: &mut usb::OpenDevice) -> Result<()> {
    STOP.store(false, Ordering::Relaxed);
    install_stop_handler()?;

    let mut buffer = [0u8; usb::MAX_REPORT_BUFFER];
    let mut line = String::with_capacity(usb::MAX_REPORT_BUFFER * 3);

    while !STOP.load(Ordering::Relaxed) {
        match device.read_into(&mut buffer, usb::DEFAULT_READ_TIMEOUT) {
            usb::ReadOutcome::Report(length) => {
                hex_into(&mut line, &buffer[..length]);
                println!("{line}");
            }
            usb::ReadOutcome::Timeout | usb::ReadOutcome::Interrupted => {}
            usb::ReadOutcome::Disconnected => {
                println!("Device disconnected.");
                return Ok(());
            }
            usb::ReadOutcome::Error(message) => bail!("USB read failed: {message}"),
        }
    }

    println!("Stopped.");
    Ok(())
}

fn run_driver(config: Option<&Path>) -> Result<()> {
    let config = Config::load_or_default(config)?;

    #[cfg(any(target_os = "linux", windows))]
    {
        run_loop(config)
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    {
        bail!(
            "the run mode requires Linux (uinput) or Windows; configuration is valid (mode {}, name '{}'), \
             but virtual input devices cannot be created on this host",
            mode_label(config.output.mode),
            config.output_name()
        );
    }
}

fn mode_label(mode: OutputMode) -> &'static str {
    match mode {
        OutputMode::Gamepad => "gamepad",
        OutputMode::Keyboard => "keyboard",
        OutputMode::Both => "both",
    }
}

#[cfg(any(target_os = "linux", windows))]
fn run_loop(config: Config) -> Result<()> {
    install_stop_handler()?;

    let mapper = StickMapper::new(config.stick.settings());
    let mode = config.output.mode;
    let name = config.output_name().to_owned();
    let keyboard = config.keyboard.keys();
    let mut probe = connect(&config)?;

    loop {
        let has_l3 = probe.report.info.has_l3;
        let product_id = probe.report.info.id.product_id;
        let mut output = create_output(mode, &name, has_l3, keyboard)?;

        println!(
            "Running as {} '{}' for {} (L3 {}). Press Ctrl-C to stop.",
            mode_label(mode),
            name,
            probe.report.info.id,
            if has_l3 { "present" } else { "not present" }
        );

        let result = drive(&probe.device, &mapper, &mut output);
        let neutralized = output.neutralize();
        drop(output);
        drop(probe);

        let outcome = result?;
        neutralized?;

        match outcome {
            DriveOutcome::Stopped => {
                println!("Stopped.");
                return Ok(());
            }
            DriveOutcome::Disconnected => {
                println!("Device disconnected; waiting for it to return. Press Ctrl-C to stop.");
            }
            DriveOutcome::Failed(message) => eprintln!("USB read failed: {message}; reopening the device."),
        }

        match wait_for_reconnect(product_id) {
            Some(reconnected) => {
                println!("Reconnected.");
                probe = reconnected;
            }
            None => {
                println!("Stopped.");
                return Ok(());
            }
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
fn connect(config: &Config) -> Result<usb::Probe> {
    let attached: Vec<u16> = usb::list_devices()?.iter().map(|device| device.id.product_id).collect();
    let product_id = config.resolve_product_id(&attached)?;
    usb::probe_device(Some(DeviceSelector::new(usb::VENDOR_ID, product_id)))
}

#[cfg(any(target_os = "linux", windows))]
fn create_output(
    mode: OutputMode,
    name: &str,
    has_l3: bool,
    keyboard: crate::mapping::keyboard::KeyboardKeys,
) -> Result<VirtualOutput> {
    let output = match mode {
        OutputMode::Gamepad => VirtualOutput::gamepad(name, has_l3),
        OutputMode::Keyboard => VirtualOutput::keyboard(name, has_l3, keyboard),
        OutputMode::Both => {
            bail!("output mode \"both\" is not supported by the run loop yet; use \"gamepad\" or \"keyboard\"")
        }
    };

    output.context("failed to create the virtual input device")
}

#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum DriveOutcome {
    Stopped,
    Disconnected,
    /// A USB read error; the device is reopened like after an unplug.
    Failed(String),
}

/// Where `drive` reads reports from; a seam so tests can script reads.
#[cfg(any(target_os = "linux", windows))]
trait ReportSource {
    fn read_report(&self, buffer: &mut [u8], timeout: Duration) -> usb::ReadReport;
}

#[cfg(any(target_os = "linux", windows))]
impl ReportSource for usb::OpenDevice {
    fn read_report(&self, buffer: &mut [u8], timeout: Duration) -> usb::ReadReport {
        usb::OpenDevice::read_report(self, buffer, timeout)
    }
}

/// Where `drive` sends mapped input; a seam so tests can record updates.
#[cfg(any(target_os = "linux", windows))]
trait InputSink {
    fn update(&mut self, stick: StickOutput, a: bool, l3: bool) -> Result<()>;
}

#[cfg(any(target_os = "linux", windows))]
impl InputSink for VirtualOutput {
    fn update(&mut self, stick: StickOutput, a: bool, l3: bool) -> Result<()> {
        VirtualOutput::update(self, stick, a, l3)
    }
}

#[cfg(any(target_os = "linux", windows))]
fn drive(device: &impl ReportSource, mapper: &StickMapper, output: &mut impl InputSink) -> Result<DriveOutcome> {
    let mut buffer = [0u8; usb::MAX_REPORT_BUFFER];
    let mut last: Option<(i16, i16, bool, bool)> = None;

    while !STOP.load(Ordering::Relaxed) {
        match device.read_report(&mut buffer, usb::DEFAULT_READ_TIMEOUT) {
            usb::ReadReport::Report(report) => {
                // Identical samples would only rebuild an empty frame.
                let sample = (report.x, report.y, report.buttons.a(), report.buttons.l3());
                if last == Some(sample) {
                    continue;
                }
                last = Some(sample);
                let mapped = mapper.map(report.x, report.y);
                output
                    .update(mapped, report.buttons.a(), report.buttons.l3())
                    .context("failed to emit virtual input events")?;
            }
            usb::ReadReport::Timeout | usb::ReadReport::Interrupted => {}
            usb::ReadReport::Disconnected => return Ok(DriveOutcome::Disconnected),
            // One bad read must not stop the driver; the next report replaces it.
            usb::ReadReport::Malformed(_) => {}
            usb::ReadReport::Error(message) => return Ok(DriveOutcome::Failed(message)),
        }
    }

    Ok(DriveOutcome::Stopped)
}

/// Waits for the remembered product ID to reappear. Returns `None` when Ctrl-C
/// interrupted the wait.
#[cfg(any(target_os = "linux", windows))]
fn wait_for_reconnect(product_id: u16) -> Option<usb::Probe> {
    const RETRY_DELAY: Duration = Duration::from_millis(500);
    const STOP_CHECK: Duration = Duration::from_millis(50);

    while !STOP.load(Ordering::Relaxed) {
        let mut waited = Duration::ZERO;
        while waited < RETRY_DELAY && !STOP.load(Ordering::Relaxed) {
            thread::sleep(STOP_CHECK);
            waited += STOP_CHECK;
        }
        if STOP.load(Ordering::Relaxed) {
            return None;
        }

        if let Ok(probe) = usb::probe_device(Some(DeviceSelector::new(usb::VENDOR_ID, product_id))) {
            return Some(probe);
        }
    }

    None
}

fn optional(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("(unavailable)")
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len().saturating_mul(3));
    hex_into(&mut output, bytes);
    output
}

fn hex_into(output: &mut String, bytes: &[u8]) {
    output.clear();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            output.push(' ');
        }
        let _ = write!(output, "{byte:02x}");
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;
    use crate::config::Config;

    const LIVE: [u8; protocol::REPORT_LEN] = [0x01, 0x00, 0x00, 0x15, 0x56, 0xb0, 0xa1, 0, 0, 0, 0, 0, 0];

    /// Replays scripted reads, then reports `Disconnected` so `drive` ends
    /// without touching the global stop flag.
    struct FakeSource(RefCell<VecDeque<usb::ReadReport>>);

    impl FakeSource {
        fn new(reads: impl IntoIterator<Item = usb::ReadReport>) -> Self {
            Self(RefCell::new(reads.into_iter().collect()))
        }
    }

    impl ReportSource for FakeSource {
        fn read_report(&self, _buffer: &mut [u8], _timeout: Duration) -> usb::ReadReport {
            self.0.borrow_mut().pop_front().unwrap_or(usb::ReadReport::Disconnected)
        }
    }

    #[derive(Default)]
    struct FakeSink {
        updates: Vec<(StickOutput, bool, bool)>,
        fail: bool,
    }

    impl InputSink for FakeSink {
        fn update(&mut self, stick: StickOutput, a: bool, l3: bool) -> Result<()> {
            if self.fail {
                bail!("sink failed");
            }
            self.updates.push((stick, a, l3));
            Ok(())
        }
    }

    fn report() -> usb::ReadReport {
        usb::ReadReport::Report(protocol::decode_report(&LIVE).expect("live fixture should decode"))
    }

    fn moved_report() -> usb::ReadReport {
        let usb::ReadReport::Report(mut moved) = report() else {
            unreachable!("report() always returns a Report")
        };
        moved.x = moved.x.wrapping_add(1000);
        usb::ReadReport::Report(moved)
    }

    fn mapper() -> StickMapper {
        StickMapper::new(Config::default().stick.settings())
    }

    #[test]
    fn identical_reports_update_once() {
        let source = FakeSource::new([report(), report(), moved_report()]);
        let mut sink = FakeSink::default();

        drive(&source, &mapper(), &mut sink).expect("drive should not fail");

        assert_eq!(sink.updates.len(), 2);
    }

    #[test]
    fn skips_non_reports_and_stops_on_disconnect() {
        let malformed = usb::ReadReport::Malformed(protocol::decode_report(&[]).expect_err("empty is malformed"));
        let source = FakeSource::new([
            report(),
            malformed,
            usb::ReadReport::Timeout,
            usb::ReadReport::Interrupted,
            moved_report(),
            usb::ReadReport::Disconnected,
        ]);
        let mut sink = FakeSink::default();

        let outcome = drive(&source, &mapper(), &mut sink).expect("drive should not fail");

        assert_eq!(outcome, DriveOutcome::Disconnected);
        assert_eq!(sink.updates.len(), 2);
    }

    #[test]
    fn read_error_ends_with_failed_for_reconnect() {
        let source = FakeSource::new([report(), usb::ReadReport::Error("io".to_owned())]);
        let mut sink = FakeSink::default();

        let outcome = drive(&source, &mapper(), &mut sink).expect("a read error is not fatal");

        assert_eq!(outcome, DriveOutcome::Failed("io".to_owned()));
        assert_eq!(sink.updates.len(), 1);
    }

    #[test]
    fn output_error_is_fatal() {
        let source = FakeSource::new([report()]);
        let mut sink = FakeSink {
            fail: true,
            ..FakeSink::default()
        };

        assert!(drive(&source, &mapper(), &mut sink).is_err());
    }
}

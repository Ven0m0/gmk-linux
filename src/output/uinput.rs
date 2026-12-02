//! Linux uinput backend.
//!
//! Device creation is the only fallible setup step. Emission is allocation-free
//! and appends exactly one `SYN_REPORT` per non-empty frame through `evdev`.

use anyhow::{Context, Result, bail};
use evdev::uinput::VirtualDevice;
use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, InputEvent, InputId, KeyCode, UinputAbsSetup};

use crate::mapping::keyboard::KeyboardKeys;
use crate::mapping::stick::StickOutput;
use crate::output::{MAX_FRAME_EVENTS, RawFrame, gamepad::GamepadOutput, keyboard::KeyboardOutput};

/// `evdev` asserts that `name.len() + 1 < 80`, so 78 bytes is the safe maximum.
pub const MAX_UINPUT_NAME_BYTES: usize = 78;

const AXIS_MIN: i32 = i16::MIN as i32;
const AXIS_MAX: i32 = i16::MAX as i32;

/// Active virtual device selected by the configuration.
#[derive(Debug)]
pub enum VirtualOutput {
    Gamepad(VirtualGamepad),
    Keyboard(VirtualKeyboard),
}

impl VirtualOutput {
    /// Creates a virtual gamepad. L3 is advertised only when the physical
    /// model reports it.
    pub fn gamepad(name: &str, has_l3: bool) -> Result<Self> {
        validate_name(name)?;

        let mut keys = AttributeSet::<KeyCode>::new();
        keys.insert(KeyCode::BTN_SOUTH);
        if has_l3 {
            keys.insert(KeyCode::BTN_THUMBL);
        }

        let x = UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, AbsInfo::new(0, AXIS_MIN, AXIS_MAX, 0, 0, 0));
        let y = UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, AbsInfo::new(0, AXIS_MIN, AXIS_MAX, 0, 0, 0));

        let device = VirtualDevice::builder()
            .context(uinput_guidance())?
            .name(name)
            .input_id(InputId::new(
                BusType::BUS_USB,
                crate::usb::VENDOR_ID,
                product_id(has_l3),
                0x0001,
            ))
            .with_keys(&keys)
            .context("failed to advertise gamepad buttons on /dev/uinput")?
            .with_absolute_axis(&x)
            .context("failed to advertise ABS_X on /dev/uinput")?
            .with_absolute_axis(&y)
            .context("failed to advertise ABS_Y on /dev/uinput")?
            .build()
            .context("failed to create the virtual gamepad; is the uinput module loaded?")?;

        Ok(Self::Gamepad(VirtualGamepad {
            device,
            output: GamepadOutput::new(has_l3),
        }))
    }

    /// Creates a virtual keyboard. The L3 slot is advertised only when the
    /// physical model reports it, so no control is exposed that cannot fire.
    pub fn keyboard(name: &str, has_l3: bool, keys: KeyboardKeys) -> Result<Self> {
        validate_name(name)?;

        let mut advertised = AttributeSet::<KeyCode>::new();
        for key in keys.slots() {
            advertised.insert(KeyCode(key.code()));
        }
        if !has_l3 {
            advertised.remove(KeyCode(keys.button_l3.code()));
        }

        let device = VirtualDevice::builder()
            .context(uinput_guidance())?
            .name(name)
            .input_id(InputId::new(
                BusType::BUS_USB,
                crate::usb::VENDOR_ID,
                product_id(has_l3),
                0x0001,
            ))
            .with_keys(&advertised)
            .context("failed to advertise keyboard keys on /dev/uinput")?
            .build()
            .context("failed to create the virtual keyboard; is the uinput module loaded?")?;

        Ok(Self::Keyboard(VirtualKeyboard {
            device,
            output: KeyboardOutput::new(keys, has_l3),
        }))
    }

    /// Emits the changed events for one mapped sample. No events are written
    /// when nothing changed, which keeps an idle stick off the hot write path.
    pub fn update(&mut self, mapped: StickOutput, a: bool, l3: bool) -> Result<()> {
        match self {
            Self::Gamepad(gamepad) => {
                let frame = gamepad.output.update(mapped, a, l3);
                emit(&mut gamepad.device, &frame).context("failed to emit gamepad input events")
            }
            Self::Keyboard(keyboard) => {
                let frame = keyboard.output.update(mapped, a, l3);
                emit(&mut keyboard.device, &frame).context("failed to emit keyboard input events")
            }
        }
    }

    /// Centers axes and releases every held control. A final report is always
    /// written, even when the device was already neutral.
    pub fn neutralize(&mut self) -> Result<()> {
        match self {
            Self::Gamepad(gamepad) => {
                let frame = gamepad.output.neutralize();
                emit_final(&mut gamepad.device, &frame).context("failed to neutralize the virtual gamepad")
            }
            Self::Keyboard(keyboard) => {
                let frame = keyboard.output.neutralize();
                emit_final(&mut keyboard.device, &frame).context("failed to neutralize the virtual keyboard")
            }
        }
    }
}

#[derive(Debug)]
pub struct VirtualGamepad {
    device: VirtualDevice,
    output: GamepadOutput,
}

#[derive(Debug)]
pub struct VirtualKeyboard {
    device: VirtualDevice,
    output: KeyboardOutput,
}

/// Writes a changed-event frame, skipping the write entirely when empty.
fn emit(device: &mut VirtualDevice, frame: &RawFrame) -> Result<()> {
    if frame.is_empty() {
        return Ok(());
    }
    write_frame(device, frame)
}

/// Writes a frame and always terminates it with `SYN_REPORT`.
fn emit_final(device: &mut VirtualDevice, frame: &RawFrame) -> Result<()> {
    write_frame(device, frame)
}

fn write_frame(device: &mut VirtualDevice, frame: &RawFrame) -> Result<()> {
    let mut events = [InputEvent::new(0, 0, 0); MAX_FRAME_EVENTS];
    let mut count = 0;

    for event in frame.iter() {
        events[count] = InputEvent::new(event.event_type, event.code, event.value);
        count += 1;
    }

    device.emit(&events[..count])?;
    Ok(())
}

fn product_id(has_l3: bool) -> u16 {
    if has_l3 { 0x5751 } else { 0x5750 }
}

fn validate_name(name: &str) -> Result<()> {
    if name.len() > MAX_UINPUT_NAME_BYTES {
        bail!(
            "virtual device name must be at most {MAX_UINPUT_NAME_BYTES} bytes, got {}",
            name.len()
        );
    }
    Ok(())
}

fn uinput_guidance() -> &'static str {
    "failed to open /dev/uinput; load the uinput module (`sudo modprobe uinput`) and grant the \
     user access with a udev rule (see README)"
}

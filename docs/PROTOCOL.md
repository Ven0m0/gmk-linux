# USB protocol investigation

Status: the report layout and the Linux runtime path below are verified on a
physical **0483:5750** ("GMK Joystick") on a native Linux host, using `rusb`
for USB access and `uinput`/`evdev` for output. The 0483:5751 variant and its
L3 button are not yet verified on hardware. Do not treat the legacy notes as
authoritative.

## Hardware identity

| Field | Observation |
|---|---|
| Vendor ID | `0x0483` |
| Product ID | `0x5750` on the tested unit; `0x5751` is the L3 variant and is untested |
| Manufacturer string | `GMK` |
| Product string | `GMK Joystick` |
| Serial string | `6243E6373031` on the tested unit (optional on other units) |
| Device version | `0x0100` |
| USB version | `0x0200` (USB 2.0) |
| Speed | Full speed |
| Device class | `0x00` (class defined at the interface level) |
| Configuration | 1 |
| Interface | 0, alternate setting 0, class `0x03` (HID), subclass 0, protocol 0 |
| IN endpoint | `0x81`, interrupt, IN |
| HID usage | page `0x0001`, usage `0x0005` (Game Pad) |
| Input report length | 13 bytes including report ID |
| Output/feature reports | none |

### Descriptors on the tested unit

The current Linux `rusb` probe returns a consistent set of descriptors on the
tested unit. The HID report descriptor is 65 bytes, which matches the length
declared by the HID descriptor, and it describes the 13-byte report that the
device actually sends.

| Source | Value |
|---|---|
| HID descriptor | `09 21 11 01 00 01 22 41 00` (report descriptor length `0x0041` = 65) |
| HID report descriptor request | 65 bytes, listed below |
| Endpoint `0x81` | interrupt IN, `wMaxPacketSize = 13`, `bInterval = 1` |

The complete report descriptor returned by the device:

```text
05 01 09 05 a1 01 a1 00 85 01 05 09 19 01 29 10 15 00 25 01
95 10 75 01 81 02 05 01 09 30 09 31 09 32 09 33 16 00 80 26
ff 7f 75 10 95 04 81 02 09 34 09 35 15 00 26 ff 00 75 08 95
02 81 02 c0 c0
```

It declares report ID `0x01`, 16 one-bit buttons (usages 1 through 16), four
signed 16-bit axes (X, Y, Z, Rx), and two unsigned 8-bit axes (Ry, Rz). That
matches the confirmed 13-byte report layout.

An earlier investigation reported a 20-byte descriptor request and a raw
configuration descriptor with a 12-byte endpoint packet size and interval 10.
That observation is not reproducible with the current Linux probe and is
superseded by the values above. The decoder still validates every report
strictly rather than trusting descriptor lengths.

Raw configuration descriptor observed on the tested unit:

```text
09 02 22 00 01 01 40 80 32
09 04 00 00 01 03 00 00 01
09 21 11 01 00 01 22 41 00
07 05 81 03 0d 00 01
```

Breakdown: configuration total length 34, one interface, bus-powered, 100 mA;
interface 0 with one endpoint; HID class; HID descriptor with `bcdHID 0x0111`
and a 65-byte report descriptor; endpoint `0x81` interrupt IN,
`wMaxPacketSize 0x000d` (13), `bInterval 0x01`.

## Confirmed report layout

Every report is exactly 13 bytes. Byte 0 is the HID report ID, not payload.
The payload is bytes 1 through 12.

| Byte(s) | Field | Type | Notes |
|---|---|---|---|
| 0 | Report ID | `u8` | Always `0x01` in every capture |
| 1 | Buttons 1-8 | bit field | Bit 0 = HID button usage 1, bit 7 = usage 8 |
| 2 | Buttons 9-16 | bit field | Bit 0 = HID button usage 9, bit 7 = usage 16 |
| 3-4 | X | `i16` little-endian | Left negative, right positive |
| 5-6 | Y | `i16` little-endian | Up negative, down positive |
| 7-8 | Z | `i16` little-endian | Always zero on the tested unit |
| 9-10 | Rx | `i16` little-endian | Always zero on the tested unit |
| 11 | Ry | `u8` | Always zero on the tested unit |
| 12 | Rz | `u8` | Always zero on the tested unit |

### Button mapping

The HID button usages are 1 through 16. The tested unit only produced one
button bit: usage 13, which is the A button.

| Control | HID usage | Report location | Status |
|---|---|---|---|
| A | 13 | byte 2, bit 4 | Confirmed on 0483:5750 |
| L3 | 7 | byte 1, bit 6 | Not observed on 0483:5750; expected on 0483:5751, unverified |

The driver exposes A for both models. It exposes L3 only for 0483:5751, or
after a 0483:5750 unit is observed producing usage 7. Unknown button bits are
preserved in the decoded `Buttons` value for diagnostics but are not mapped.

### Axis orientation

The orientation was confirmed by moving the stick in labeled directions and
reading the resulting X/Y values:

| Physical direction | X | Y |
|---|---|---|
| Left | negative | - |
| Right | positive | - |
| Up | - | negative |
| Down | - | positive |

This matches the Linux `ABS_X`/`ABS_Y` convention (negative is left/up). The
driver must not invert Y to match the Xbox convention.

Neutral is X = 0, Y = 0. The observed full-scale range during a native Linux
capture was X -32702..32595 and Y -32750..32767, within the declared `i16`
range -32768..32767.

### Phantom axes on the raw kernel device

The descriptor declares Z and Rx as signed 16-bit axes and Ry and Rz as
unsigned 8-bit axes with logical range `0..255`. The firmware always sends 0
for all four. For Z and Rx, 0 is centered. For Ry and Rz, 0 is the *minimum*.
`EVIOCGABS` on the kernel's evdev node confirms this: Ry and Rz report value 0
with range 0..255.

SDL's generic Linux mapping, which Proton uses, assigns Rx/Ry to the right
stick. A game reading the raw kernel device therefore sees the right stick
held fully up. In Fortnite this showed up as constant upward camera movement
and repeated switching from mouse to controller prompts. The udev rule hides
the raw `event`/`js` nodes from games, and the virtual gamepad never
advertises these axes.

### Report rate

The device sends at roughly 835-970 Hz depending on the host and capture. A
native Linux capture recorded 2504 reports in 3 seconds (about 835 Hz); earlier
Windows captures observed 950-970 Hz. Avoid per-report logging, heap
allocation, and uinput writes on this path.

## Legacy layout comparison

The legacy notes are correct for the first six payload bytes (two button bytes
and X/Y). They are wrong for the rest:

| Legacy field | Legacy offset | Actual field | Actual offset |
|---|---|---|---|
| Right stick X | payload bytes 6-7 | Z | payload bytes 6-7 |
| Right stick Y | payload bytes 8-9 | Rx | payload bytes 8-9 |
| LT | payload byte 10 | Ry (`u8`) | payload byte 10 |
| RT | payload byte 11 | Rz (`u8`) | payload byte 11 |

The legacy button bit assignments (usage 1-16) are consistent with the HID
button usages, but only usage 13 (A) has been observed so far.

## Vendor driver cross-check

A static read of the shipped GMK Windows driver (v0.95.9, `GMKDriverNET.dll`,
nothing executed) agrees with this layout. It reads 13-byte interrupt reports
and ignores any read of another length, then drops byte 0. Payload bytes 0-1 are
buttons (byte 0 bit 6 is L3, byte 1 bit 4 is A, which are usages 7 and 13).
Bytes 2-5 are X/Y as `i16` little-endian. Bytes 6-9 (`i16`) and 10-11 (`u8`)
sit at the offsets listed above; the vendor labels them right stick and
triggers, while the HID descriptor labels them Z/Rx/Ry/Rz. The vendor negates
left-stick Y before handing it to XInput, as this project does.

Its joystick entries use interface 0, endpoint `0x81` and a 13-byte buffer for
both `0x5750` and `0x5751`. The unsupported `0x5740` controller uses interface
2, endpoint `0x83`. This is observed from the shipped binary; the layout is
still only hardware-verified for the sections above.

## Evidence and method

- Windows HID API: `HidP_GetCaps`, `HidP_GetValueCaps`,
  `HidP_GetButtonCaps`, and `HidP_GetUsageValue` established the report ID,
  report length, value-cap ranges, and field offsets. Synthetic marker reports
  confirmed the byte positions.
- Raw captures: a neutral report is
  `01 00 00 00 00 00 00 00 00 00 00 00 00`. A native Linux `probe --dump`
  captured 2504 consecutive neutral samples over 3 seconds. A labeled capture
  with the stick moved and A pressed confirmed live X/Y values and the A button.
- Native Linux runtime: `rusb` enumeration and interface 0 claim, endpoint
  `0x81` interrupt IN, 13-byte reads, the decoder, the mapper, and uinput
  output. The final capture observed 6131 `SYN_REPORT` batches, X
  -32702..32595, Y -32750..32767, and 11 A-button press/release pairs.
- The integration tests in `tests/hardware.rs` exercise the USB path when a
  device is attached.
- The 22-second capture that showed only zeros was taken while the device was
  not being moved. It is not evidence of a broken device.

## Open questions

- Confirm the 0483:5751 L3 button and whether its report layout differs.
- Determine whether Z, Rx, Ry, and Rz ever carry data on other units or modes.
  They were always zero on the tested 0483:5750.
- Confirm the remaining button usages 1-12 and 14-16 with physical presses.
- Confirm reconnect behavior after an unplug/replug on native Linux.
- Confirm that Steam/SDL identifies the virtual gamepad as a controller.

## Safety rules for the implementation

- Require exactly 13 bytes and report ID `0x01`; never silently strip byte 0.
- Validate the actual report length and ID rather than trusting descriptor
  lengths alone.
- Read with a finite timeout. A timeout is idle, not disconnect.
- Claim only interface 0 and only after verifying endpoint `0x81` is interrupt
  IN.
- Detach the kernel HID driver only when the claim requires it, and reattach it
  on release.
- Do not expose unverified controls as virtual inputs.

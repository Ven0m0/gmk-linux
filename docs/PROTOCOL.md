# USB protocol investigation

Status: the report layout below is verified on a physical **0483:5750**
("GMK Joystick") using the Windows HID API and a libusb interrupt-read probe.
The Linux runtime, the 0483:5751 variant, and its L3 button are not yet
verified on hardware. Do not treat the legacy notes as authoritative.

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

### Descriptor conflict on the tested firmware

The firmware exposes three inconsistent declared report-descriptor lengths.
None of them matches the 13-byte reports that the device actually sends.

| Source | Declared length | Content |
|---|---|---|
| libusb parsed interface extra | 65 bytes | HID descriptor `09 21 11 01 00 01 22 41 00` |
| Raw configuration descriptor | `0x1400` (5120) | HID descriptor `09 21 10 01 00 01 22 00 14` |
| HID report descriptor request | 20 bytes returned | `06 01 00 09 05 a1 01 09 01 15 00 25 ff 75 08 95 0c 81 00 c0` |

The returned report descriptor describes a 12-byte, 8-bit array with no report
ID, while the device actually sends 13-byte report-ID-1 reports containing 16
buttons and six axes. The descriptor is therefore not usable for decoding.
The driver reports it for diagnostics only.

The raw configuration descriptor also declares endpoint `0x81` with
`wMaxPacketSize = 12` and `bInterval = 10`, while libusb parses the same
endpoint as 13 bytes and interval 1. The actual reports are 13 bytes at roughly
950-970 Hz. The decoder requires 13-byte reports, and reads use a 64-byte
buffer. Do not size the read buffer from the endpoint descriptor.

Raw configuration descriptor observed:

```text
09 02 22 00 01 01 00 80 32
09 04 00 00 01 03 00 00 00
09 21 10 01 00 01 22 00 14
07 05 81 03 0c 00 0a
```

Breakdown: configuration total length 34, one interface, bus-powered, 100 mA;
interface 0 with one endpoint; HID class; HID descriptor with `bcdHID 0x0110`;
endpoint `0x81` interrupt IN, `wMaxPacketSize 0x000c`, `bInterval 0x0a`.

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

Neutral is X = 0, Y = 0. The observed full-scale range on the tested unit was
X -32669..32290 and Y -32620..32269, within the declared `i16` range
-32768..32767.

### Report rate

The device sends at approximately 950-970 Hz. Captures observed 1944 reports
in 2 seconds, 11514 in 12 seconds, and 17072 in 18 seconds. Avoid per-report
logging, heap allocation, and uinput writes on this path.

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

## Evidence and method

- Windows HID API: `HidP_GetCaps`, `HidP_GetValueCaps`,
  `HidP_GetButtonCaps`, and `HidP_GetUsageValue` established the report ID,
  report length, value-cap ranges, and field offsets. Synthetic marker reports
  confirmed the byte positions.
- Raw captures: a neutral report is
  `01 00 00 00 00 00 00 00 00 00 00 00 00`; 2810 consecutive neutral samples
  were observed over 3 seconds. A circle capture and an 18-second labeled
  capture confirmed live X/Y values and the A button.
- libusb probe on the same unit: enumeration, interface 0, endpoint `0x81`
  interrupt IN, 13-byte interrupt reads at roughly 979 Hz, and raw descriptor
  reads. The integration tests in `tests/hardware.rs` exercise this path.
- The 22-second capture that showed only zeros was taken while the device was
  not being moved. It is not evidence of a broken device.

## Open questions

- Confirm the 0483:5751 L3 button and whether its report layout differs.
- Confirm interface 0 and endpoint `0x81` descriptors with `lsusb -v` on Linux,
  including the endpoint max packet size and interval. The Windows libusb HID
  backend and the raw descriptor disagree.
- Determine whether Z, Rx, Ry, and Rz ever carry data on other units or modes.
  They were always zero on the tested 0483:5750.
- Confirm the remaining button usages 1-12 and 14-16 with physical presses.
- Confirm behavior after replug and on a Linux kernel with the HID driver bound.

## Safety rules for the implementation

- Require exactly 13 bytes and report ID `0x01`; never silently strip byte 0.
- Treat the HID descriptor and its declared lengths as unreliable.
- Read with a finite timeout. A timeout is idle, not disconnect.
- Claim only interface 0 and only after verifying endpoint `0x81` is interrupt
  IN.
- Detach the kernel HID driver only when the claim requires it, and reattach it
  on release.
- Do not expose unverified controls as virtual inputs.

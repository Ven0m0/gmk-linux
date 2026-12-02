# USB protocol investigation

Do not treat the legacy values below as confirmed until checked against physical hardware.

## Hardware identity

| Field | Observation |
|---|---|
| Vendor ID | `0x0483` (legacy source) |
| Product ID | `0x5750` or `0x5751` (legacy source) |
| Configuration | TBD from `lsusb -v` / descriptor inspection |
| Interface | `0` (legacy source; verify) |
| IN endpoint | `0x81` (legacy source; verify transfer type) |
| Packet length | `13` bytes read, first byte stripped by legacy source |

## Capture log

Record date, OS/kernel, exact VID:PID, interface and endpoint descriptors, packet lengths, and raw hexadecimal reports for neutral position, each stick direction, diagonals, and every physical button. Distinguish report ID from payload; do not strip byte zero until its purpose is confirmed.

## Confirmed report layout

TBD. Add field offsets, widths, signedness, endianness, bit assignments, and evidence from captured reports here.

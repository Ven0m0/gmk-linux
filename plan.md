# GMK Joystick Linux Driver — Implementation Plan

## Objective

Build a native Linux userspace implementation for Gaming Mod Kits (GMK) joystick devices on CachyOS/Arch Linux. The result must read the GMK USB reports and expose usable Linux input devices without the Windows GMK Driver, ViGEmBus, Wine, or a custom kernel module.

Target the GMK Joystick and GMK Joystick with L3 first. Provide two output modes:

- `gamepad`: create a virtual Linux gamepad that works with SDL, Steam, Proton, and games using evdev.
- `keyboard`: translate stick directions and buttons into configurable keyboard events using a virtual keyboard.

Deliver a small CLI application, sample configuration, udev rules, documentation, tests, and an optional user-level systemd service. Do not build a GUI in the first version.

## Project constraints

- Target Linux; CachyOS/Arch Linux is the primary distribution.
- Prefer Rust for the implementation.
- Keep runtime dependencies small. Do not add a GUI toolkit, Electron, Wine, or a kernel driver of our own. Windows gamepad output uses the external ViGEmBus driver and keyboard output uses SendInput (user decision 2026-12-15).
- Run as the logged-in user. Do not require the application itself to run as root.
- Use Linux `uinput` to create virtual input devices. Follow the kernel's gamepad event conventions.
- Use `rusb`/libusb for the known GMK USB interrupt interface unless hardware inspection establishes a better supported path.
- Keep USB acquisition, packet decoding, mapping, and virtual output in separate modules so protocol changes do not affect the mapping layer.
- Do not silently swallow device, permission, packet-length, or output errors. Report actionable errors.
- No busy-wait loops. Block on USB input, use bounded timeouts for shutdown, and use modest backoff while waiting for a device.
- Do not copy source code from the reference repository into this project. The reviewed source tree did not expose a license file. Reimplement the behavior independently and verify licensing before incorporating any code.

## Research and protocol references

Use these as reference material, not as unquestioned specifications:

- Official GMK driver/download repository: <https://github.com/gamingmodkits/GMK-Driver>. Its README describes the Windows installer and ViGEmBus requirement; it does not provide a Linux implementation.
- Existing GMK driver source: <https://github.com/TannerHollis/GMKDriverNet>. This source contains the observed USB IDs, endpoint selection, report parsing, and default mapping behavior. It is an implementation reference; verify the actual device descriptors and reports on hardware.
- Linux `uinput` documentation: <https://docs.kernel.org/input/uinput.html>.
- Linux input userspace API and gamepad conventions: <https://www.kernel.org/doc/html/latest/input/input_uapi.html> and <https://www.kernel.org/doc/html/latest/input/gamepad.html>.
- Rust `rusb` documentation: <https://docs.rs/rusb/latest/rusb/>.
- Rust `evdev` / `uinput` documentation: <https://docs.rs/evdev/latest/evdev/uinput/>.

## Known device identifiers and legacy transport observations

The existing source identifies these USB devices:

| Device | Vendor ID | Product ID | Initial support |
|---|---:|---:|---|
| GMK Joystick | `0x0483` | `0x5750` | Required |
| GMK Joystick with L3 | `0x0483` | `0x5751` | Required |
| GMK Controller | `0x0483` | `0x5740` | Out of scope for the first version |

The legacy implementation uses interface `0`, interrupt IN endpoint `0x81`, and a 13-byte read buffer for both joystick product IDs. It copies bytes 1 through 12 into a 12-byte payload before decoding. Treat these values as observed legacy behavior, not a substitute for inspecting the connected device.

Before implementing the transport, inspect the actual device descriptors with `lsusb -v` or through `rusb`. Confirm the active configuration, interface number, endpoint address, transfer type, and maximum packet size. Capture at least one real report while moving the stick and pressing each available button. Record the observations in `docs/PROTOCOL.md`. If the hardware differs from the legacy observations, adapt the transport to the actual descriptors and document why.

Do not assume the device always has a USB serial number. Identify a connected device using its bus/address and serial when available; absence of a serial must not prevent use.

## Report format to implement initially

The legacy source reads 13 bytes and strips the first byte. Its remaining 12-byte payload is decoded as follows. Confirm the layout and any report-ID behavior against a real packet capture before treating it as final.

| Payload offset | Width | Meaning | Decode |
|---:|---:|---|---|
| 0 | 1 byte | Button flags 0 | bit field |
| 1 | 1 byte | Button flags 1 | bit field |
| 2–3 | 2 bytes | Left stick X | signed 16-bit little-endian |
| 4–5 | 2 bytes | Left stick Y | signed 16-bit little-endian |
| 6–7 | 2 bytes | Right stick X | signed 16-bit little-endian |
| 8–9 | 2 bytes | Right stick Y | signed 16-bit little-endian |
| 10 | 1 byte | Left trigger | unsigned 8-bit |
| 11 | 1 byte | Right trigger | unsigned 8-bit |

Button bit assignments in the legacy source:

| Payload byte | Bit | Control |
|---:|---:|---|
| 0 | 0 | Up |
| 0 | 1 | Down |
| 0 | 2 | Left |
| 0 | 3 | Right |
| 0 | 4 | Start |
| 0 | 5 | Back |
| 0 | 6 | LeftThumb / L3 |
| 0 | 7 | RightThumb / R3 |
| 1 | 0 | Left bumper |
| 1 | 1 | Right bumper |
| 1 | 2 | Xbox / guide |
| 1 | 3 | Reserved |
| 1 | 4 | A |
| 1 | 5 | B |
| 1 | 6 | X |
| 1 | 7 | Y |

The joystick product IDs are expected to use the left stick and at least the A button; the L3 model additionally exposes the stick-click button. Do not infer the meaning of unused fields solely from the product name. Preserve unrecognized bits in diagnostic output, but do not expose them as mapped controls until confirmed.

The legacy implementation negates the left-stick Y value in its logical input accessor and sends Xbox-style Y values to ViGEm. Linux gamepad convention is `ABS_Y` negative for up and positive for down. Implement an explicit axis-orientation conversion in the mapping layer and validate it physically; do not copy the Xbox sign convention directly into Linux events.

## Functional scope

### Required for v1

1. Detect GMK Joystick (`0483:5750`) and GMK Joystick with L3 (`0483:5751`).
2. Read the device's interrupt IN reports reliably.
3. Parse the 12-byte payload with strict length checks and signed/unsigned conversions.
4. Create a virtual gamepad in `gamepad` mode.
5. Create a virtual keyboard in `keyboard` mode.
6. Map the analog stick with configurable rotation, deadzone, and response curve.
7. Map A and L3 buttons to gamepad buttons or configured keyboard keys.
8. Release held keys/buttons and neutralize axes on shutdown and disconnect.
9. Reconnect cleanly after unplug/replug.
10. Provide `list`, `probe`, and `run` CLI commands, sample configs, installation instructions, and tests.

### Default gamepad mapping

Use the legacy joystick defaults as the compatibility baseline:

- Stick input: left stick.
- Stick output: left virtual-gamepad stick.
- Rotation: `0` degrees.
- Radial deadzone: `0.10`.
- Response curve: linear.
- Snap-76 mode: disabled.
- A button: virtual gamepad south/A button.
- L3 button: virtual `BTN_THUMBL`, only when present on the device.

For Linux output, expose the left stick as `ABS_X` and `ABS_Y`, with signed range `-32768..32767`. Expose A as `BTN_SOUTH` (or its `BTN_A` alias) and L3 as `BTN_THUMBL`. Advertise `BTN_GAMEPAD` so gamepad-aware applications can identify the virtual device. Use `EV_SYN/SYN_REPORT` to commit each frame. Set appropriate absolute-axis metadata (range, fuzz, flat, and resolution where known); do not invent hardware resolution values.

If additional controls are verified on the joystick hardware, map them using Linux's standard gamepad conventions. Do not advertise controls that cannot actually produce events.

### Default keyboard mapping

Provide a separate keyboard profile with configurable directional keys. Use WASD as the documented default (`A`, `W`, `D`, `S` for left, up, right, down) and configurable keys for A and L3. This is a Linux-native mapping; do not reuse Windows virtual-key or scan-code numbers from the old source.

For keyboard output:

- Press a key only on the transition from released to pressed.
- Release it only on the transition from pressed to released.
- Support diagonal directions by holding both applicable keys.
- Never generate key-repeat events in the driver; normal keyboard repeat behavior is controlled by the desktop environment.
- On recenter, disconnect, error, or shutdown, release every key the application currently holds.

### Stick mapping behavior

Implement and unit-test:

- Signed 16-bit axis normalization to `[-1.0, 1.0]`, including `-32768`, `-1`, `0`, `1`, and `32767`.
- Configurable rotation in degrees.
- Radial deadzone with an explicit and documented policy. The legacy default zeros the stick while magnitude is at or below the deadzone and otherwise preserves the remaining magnitude; do not silently add deadzone rescaling unless it is an explicit config option.
- Linear response and the legacy cubic response (`1.8 * x^3`, clamped to the supported axis range) as selectable curves.
- Optional legacy Snap-76 behavior behind a config flag. Port the behavior only after writing tests for the angular boundaries and checking the original implementation's coordinate convention.
- Correct Linux Y-axis orientation.
- Clamping before converting to the output axis range.

Do not add smoothing, acceleration, filtering, or artificial polling delays by default. Keep the default path as close to the raw GMK report as possible after the configured deadzone and axis conversion.

## Architecture

Keep these concerns separate. Names may be adjusted to match the codebase, but do not collapse everything into one main module.

- `usb`: device discovery, descriptor inspection, interface claim/release, interrupt reads, disconnect handling.
- `protocol`: raw report validation and conversion into a typed `GmkReport` structure.
- `mapping`: normalized axes, rotation, deadzone, response curve, button mapping, keyboard-direction state transitions.
- `output/gamepad`: create and update the virtual gamepad through `uinput`.
- `output/keyboard`: create and update the virtual keyboard through `uinput`.
- `config`: load, validate, and document TOML configuration; provide defaults when no config exists.
- `cli`: `list`, `probe`, `run`, config path selection, and useful error messages.

Suggested dependencies, subject to checking their current APIs before use:

- `rusb` for safe libusb access and blocking interrupt transfers.
- `evdev` for virtual-device creation and event emission through uinput.
- `serde` plus `toml` for configuration.
- `clap` only if a real CLI parser is useful; avoid adding dependencies for trivial argument handling.
- Use the standard library for synchronization, timing, and state. Add a signal-handling crate only if needed for clean Ctrl-C handling.

Use the current documented APIs. Do not rely on outdated examples copied from older crate versions. The application must work without Tokio or an async runtime unless a measured requirement justifies one.

## CLI behavior

Implement a small interface with behavior equivalent to:

```text
gmk-linux list
gmk-linux probe [--device VID:PID]
gmk-linux run [--config PATH]
```

- `list`: list matching GMK devices, showing VID:PID, product/manufacturer strings when available, bus/address, and serial only when present. Do not require a serial number.
- `probe`: display descriptors, selected interface/endpoint, report length, report ID handling, and optional raw report bytes. Add an explicit flag for continuous raw-report dumping so normal probe output does not flood the terminal.
- `run`: load/validate config, find the selected GMK device, create the requested uinput device, process reports, and reconnect after disconnect.
- Provide `--help` and non-zero exit status for fatal errors.
- Do not log every input frame by default. Provide an opt-in diagnostic mode.

## Configuration

Use a documented TOML file under `~/.config/gmk-linux/config.toml` (create the parent directory and a sample config on first run if appropriate). Keep the first schema small and versioned. A representative shape:

```toml
version = 1

[device]
product_id = 22352 # 0x5750; optional when only one supported device is connected

[output]
mode = "gamepad" # "gamepad" or "keyboard"
name = "GMK Virtual Gamepad"

[stick]
rotation_deg = 0.0
deadzone = 0.10
response = "linear" # "linear" or "cubic"
snap76 = false
snap76_intensity = 20
invert_x = false
invert_y = false

[keyboard]
left = "KEY_A"
up = "KEY_W"
right = "KEY_D"
down = "KEY_S"
button_a = "KEY_SPACE"
button_l3 = "KEY_LEFTSHIFT"
```

The exact schema can change during implementation, but it must remain simple, validated, documented, and backward-compatible within version 1. Resolve the product ID from the connected device when omitted. Reject invalid modes, unknown key names, non-finite numeric values, deadzones outside `0.0..1.0`, and unreasonable rotation or snap settings with clear messages.

Do not implement the Windows driver's game-association/window-title feature. Do not import its JSON configuration blindly; its schema and key codes are Windows-specific. If compatibility import is later added, translate explicitly and document unsupported fields.

## USB and permission handling

- Enumerate by the exact VID/PID pairs above; do not select arbitrary USB devices.
- Inspect the active configuration and interface descriptors. Confirm endpoint `0x81` is an interrupt IN endpoint before using `read_interrupt`.
- Claim only the required interface. Release it on normal shutdown.
- If a kernel driver is attached, detect it. Detach only when required to claim the interface, and reattach it on release when supported. Never permanently unbind or disable a generic kernel driver.
- Treat access-denied errors separately from device-not-found and interface-busy errors.
- Ship a narrowly scoped udev rule for `0483:5750` and `0483:5751`, using the systemd-logind `uaccess` mechanism or a documented group-based alternative. Do not make all USB devices world-readable/writable.
- Document any required `uinput` module loading and access rule. The app must explain when `/dev/uinput` is unavailable or inaccessible.
- Do not run `sudo gmk-linux run` as the normal setup path.

## Reliability and performance

- Use blocking interrupt reads with a finite timeout so Ctrl-C and disconnect handling remain responsive. Avoid a tight polling loop.
- On USB timeout, continue waiting; do not treat an ordinary timeout as device disconnection.
- On `NoDevice` or equivalent disconnect errors, release the interface, clear output state, and enter a modest reconnect wait.
- Do not emit duplicate uinput events when state has not changed. Batch the changed axes/buttons for a report and terminate the batch with `SYN_REPORT`.
- Avoid per-report heap allocations where practical. Do not introduce threads unless device discovery or output handling requires them.
- On shutdown, send neutral axis/button/key state before destroying the virtual device.
- Keep diagnostics off the input hot path unless explicitly enabled.

## Tests

### Unit tests

- Valid report decoding and malformed report lengths.
- Exact button-bit decoding for every defined bit.
- Little-endian signed axis decoding at boundary values.
- Trigger decoding at `0`, `1`, and `255`.
- Axis inversion and Linux Y-axis convention.
- Rotation at `0`, `90`, `180`, and `360` degrees.
- Deadzone boundary behavior.
- Linear/cubic response and clamping.
- Snap-76 angular boundary behavior if implemented in v1.
- Keyboard key press/release transitions, diagonal input, and release-all behavior.
- Config defaults, validation failures, and unknown key names.

### Integration tests

- Use synthetic report fixtures to test the entire parser → mapper → output-event generation path without hardware.
- Verify the created virtual device advertises only the capabilities supported by the selected mode and device.
- Verify each report emits a coherent event batch and state transitions are not lost.
- Verify disconnect/shutdown leaves no stuck keys or buttons.

### Hardware acceptance tests

Run on CachyOS with the actual GMK joystick:

1. `gmk-linux list` detects the device as `0483:5750` or `0483:5751`.
2. `gmk-linux probe` confirms the expected interface, interrupt endpoint, packet length, and report behavior.
3. `evtest` shows the virtual gamepad and reports the stick moving smoothly in all four directions.
4. Linux axis directions are correct: up is negative `ABS_Y`; down is positive `ABS_Y`; left is negative `ABS_X`; right is positive `ABS_X`.
5. A produces `BTN_SOUTH`; L3 produces `BTN_THUMBL` on the L3 model.
6. Steam/SDL detects the virtual gamepad as a controller.
7. Keyboard mode produces the configured key transitions, including diagonals, without stuck keys.
8. Unplug/replug restores operation without restarting the application.
9. The program works as the logged-in user after udev setup and does not require root.
10. Idle CPU use is negligible and moving/holding the stick does not cause a busy loop or excessive log output.

If hardware is unavailable to the implementation agent, complete the parser, mapping, output, CLI, docs, and synthetic tests first. Clearly mark hardware-only checks as unverified and request real `lsusb -v`/raw-report evidence instead of claiming compatibility has been proven.

## Documentation and packaging

Deliver:

- `README.md`: supported hardware, install/build/run steps for CachyOS/Arch, output modes, troubleshooting, and known limitations.
- `docs/PROTOCOL.md`: confirmed USB descriptors, raw packet layout, report-ID behavior, button/axis conventions, and which details remain unverified.
- `config.example.toml`: complete documented sample.
- `udev/70-gmk-linux.rules`: narrowly scoped device permissions. Keep the
  number below 73 so `73-seat-late.rules` can apply the `uaccess` ACL.
- Optional `systemd/gmk-linux.service`: a user service example; do not install a system-wide root daemon.
- Arch packaging instructions or a simple `PKGBUILD` if practical. Keep packaging separate from the core implementation.

Document the minimal system setup, including installing/building Rust dependencies, loading `uinput` if it is a module, installing/reloading the udev rule, and verifying `/dev/uinput` access. Include troubleshooting for permission denied, interface busy, no device detected, unsupported PID, and missing uinput.

## Out of scope for v1

- GMK Controller (`0483:5740`) support.
- A graphical configuration editor.
- Game/window association and automatic profile switching.
- Rumble or force feedback.
- Firmware updates or device configuration writes.
- Kernel-space drivers.
- Wine/ViGEm compatibility layers.
- Full import compatibility with GMK's Windows JSON profiles.

Keep these as possible follow-up work. Do not delay the joystick MVP to implement them.

## Definition of done

The implementation is complete when the v1 functional requirements, unit/integration tests, documentation, udev setup, and CachyOS hardware acceptance tests pass. If hardware acceptance cannot be performed, report that explicitly and provide the exact remaining commands and evidence needed. Do not describe a compile-only result as a working driver.

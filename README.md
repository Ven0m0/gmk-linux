# gmk-linux

Native Linux userspace driver for Gaming Mod Kits joystick devices. The full
requirements, architecture, and acceptance criteria are in [`plan.md`](plan.md).
The verified wire format is in [`docs/PROTOCOL.md`](docs/PROTOCOL.md).

## Status

The host-independent layers and the Linux driver implementation are present:

- Exact VID/PID discovery for `0483:5750` and `0483:5751`
- USB descriptor inspection (device, configuration, interface, endpoint, HID)
- Interface 0 claim with kernel-driver detach/reattach only when required
- Strict 13-byte report decoding with report ID validation
- Versioned TOML configuration with defaults and validation
- Stick normalization, inversion, rotation, radial deadzone, and linear/cubic response
- Keyboard direction state with WASD defaults, transition-only events, and release-all
- uinput gamepad and keyboard output with changed-event-only batches
- `run` loop with finite read timeouts, reconnect, and neutralization on every exit
- `list`, `probe`, and raw report dumping
- Unit tests, synthetic report-to-event integration tests, and hardware-gated tests

The Linux runtime path has been exercised on a native Linux host with the
physical controller attached. The USB claim, libusb interrupt reads, decoder,
mapper, uinput output, and Ctrl-C shutdown all work without root after the
udev rule is installed. The 0483:5751 variant and L3 button are still
unverified.

### Hardware verification

| Check | Result |
|---|---|
| `0483:5750` report layout | Verified on a physical unit |
| `0483:5750` A button | Verified (HID usage 13) |
| `0483:5750` L3 button | Not present on the tested unit |
| `0483:5751` | Not tested |
| `list`, `probe`, interrupt read, decoder | Passed against the attached unit via libusb |
| Native Linux uinput gamepad | Passed: 6131 `SYN_REPORT` batches, X -32702..32595, Y -32750..32767 |
| Native Linux uinput keyboard | Passed: virtual keyboard created, clean Ctrl-C shutdown |
| A button end to end | Passed: 11 press/release pairs observed as `BTN_SOUTH` |
| Non-root access through udev `uaccess` | Passed |
| Replug/reconnect | Not yet exercised on native Linux |
| Windows 11 + `0483:5750`: `list`, `probe --dump` | Passed: idle 13-byte reports read through `HidUsb` without Zadig; stick movement not yet captured |
| Windows 11: ViGEm Xbox 360 pad (`cargo test --test windows_gamepad -- --ignored`) | Passed with synthetic input read back through XInput: X -32767, Y up = +32767, A, neutral reset, unplug on drop |
| Windows 11 + `0483:5750`: `probe --dump` with the physical stick | Passed: 13646 reports in 15 s, X/Y 16-bit words span 0..~63000, button byte 2 bit `0x10` set while A is held |
| Windows 11 + `0483:5750`: `run` gamepad | Passed through XInput with the physical stick: LX -32718..32462, LY -32709..32718, up = positive Y (held up read LY 32394), A = `XINPUT_GAMEPAD_A`, one pad slot, slot gone after Ctrl-C |
| Windows 11 + `0483:5750`: replug/reconnect (2026-12-19, full-LTO release build from the logon task) | Passed through XInput: LX/LY reach -32767..32767, pad slot gone on unplug and back 5.2 s later (including the time unplugged), A works after replug (9 presses), one driver process |
| Windows 11: `run` keyboard | Starts and sends key output; not verified with the physical stick |
| Windows 11: HidHide | Passed: with the raw stick hidden and `gmk-linux.exe` whitelisted, `probe --dump` still reads it (libusb) and a non-whitelisted process sees only the virtual Xbox 360 pad (`winmm` lists 045E:028E only). Not yet confirmed in a game |
| Raw device hidden from games (phantom right stick) | Passed on the installed system: raw `event`/`js` nodes root-only without `ID_INPUT_JOYSTICK`; service autostarts on plug-in. Not yet confirmed in a game |

The remaining unverified items are the 0483:5751/L3 model, other button usages,
and replug recovery on native Linux. The tested unit is a 0483:5750.

## Target

CachyOS / Arch Linux, Rust stable (1.100.1 or newer). Initial hardware support
targets the GMK Joystick (`0483:5750`) and the GMK Joystick with L3
(`0483:5751`).

## Windows

`list`, `probe` and `run` work on Windows 11. No Zadig/WinUSB driver swap is
needed; the stick stays on the Windows HID driver.

- Gamepad mode shows up as a virtual Xbox 360 pad and needs the
  [ViGEmBus](https://github.com/nefarius/ViGEmBus) driver installed.
- Keyboard mode uses `SendInput`. Windows blocks it from reaching elevated
  windows unless the driver runs elevated too.
- `.\install.ps1` does all of the setup below in one go (cargo install, HidHide,
  logon task); `-Uninstall` reverses it. Needs ViGEmBus and HidHide installed.
- Games then see both the raw stick and the virtual pad. Hide the raw stick with
  [HidHide](https://github.com/nefarius/HidHide): whitelist `gmk-linux.exe`,
  hide the `HID\VID_0483&PID_5750\...` instance, and turn the cloak on (see
  `HidHideCLI --dev-gaming`, `--app-reg`, `--dev-hide`, `--cloak-on`; needs an
  elevated shell). libusb still reads the stick from the whitelisted binary.
- To start at logon without a console window, register a per-user scheduled task
  with action `conhost.exe --headless "%USERPROFILE%\.cargo\bin\gmk-linux.exe" run`,
  trigger at logon, restart on failure every minute, no time limit.
- The configured `[output] name` is ignored; neither backend has a device name.
- Stick axes are limited to -32767..32767 on the virtual pad, so full deflection
  is symmetric.
- A freshly plugged pad briefly rejects its first reports; the driver retries
  for up to about 200 ms instead of aborting.
- `run` (all platforms) skips a malformed report and keeps going; USB errors
  and unplugging still stop it.

```powershell
cargo build --release
.\target\release\gmk-linux.exe run
```

## System dependencies

```bash
sudo pacman -S --needed base-devel rustup libusb
rustup default stable
```

Linux builds link the system libusb. Non-Linux development builds use a
vendored libusb so the USB probe and descriptor code can be type-checked and
exercised against an attached device. That development path is not a supported
runtime.

The application is intended to run as the logged-in user, not through `sudo`.

## Build and test

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --test hardware -- --ignored --nocapture
```

The hardware tests require a supported controller to be attached and
accessible. They are ignored by default.

## Arch package

`install.sh` automates the steps below. It packages the working tree, builds
it with `makepkg` in a temporary directory, installs it with `pacman -U`, loads
`uinput`, reloads the udev rules, and restarts the user service if it is
running. Run it as your normal user; it asks for `sudo` once.

```bash
./install.sh             # build this checkout
./install.sh --release   # build the tagged release from GitHub instead
./install.sh --help      # --nocheck, --keep, --no-enable
```

To do it by hand: `PKGBUILD` builds from a source tarball. Run `makepkg` in a separate directory:
inside the checkout, `makepkg` uses `src/` as its build directory, and `-C`
would delete the repository's own `src/` tree.

```bash
pkgver=$(sed -n 's/^pkgver=\([^ ]*\).*/\1/p' PKGBUILD | head -n1)
builddir=$(mktemp -d)
tar --exclude-vcs --exclude=target --exclude=pkg \
  --exclude='*.pkg.tar.zst' --exclude='gmk-linux-*.tar.gz' \
  --transform "s,^\.,gmk-linux-$pkgver," \
  -czf "$builddir/gmk-linux-$pkgver.tar.gz" .
cp PKGBUILD "$builddir/"
(cd "$builddir" && makepkg -sCf --noconfirm)
sudo pacman -U "$builddir"/gmk-linux-*.pkg.tar.zst
```

## Usage

```bash
cargo run -- list
cargo run -- probe --device 0483:5750
cargo run -- probe --device 0483:5750 --dump
```

`probe` prints the device and configuration descriptors, the selected
interface and endpoint, the HID descriptor and report descriptor, the verified
report layout, and any descriptor diagnostics. `--dump` prints raw report bytes
continuously; stop it with Ctrl-C.

`list` prints the product and manufacturer strings, bus/address, speed, USB and
device versions, L3 capability, and the serial number only when the device
provides one.

`run` loads and validates the configuration, selects the device, creates the
configured virtual device, and maps reports until Ctrl-C:

```bash
cargo run -- run
cargo run -- run --config config.example.toml
```

The driver claims interface 0 only after the endpoint probe, reads with a finite
timeout, releases every virtual control on disconnect, error, and shutdown, and
waits for the same product ID to return after an unplug. L3 is advertised and
mapped only on `0483:5751`. The `run` command requires Linux and a writable
`/dev/uinput`; other hosts validate the configuration and exit with an error.

## Configuration

The driver reads `~/.config/gmk-linux/config.toml` (respecting
`XDG_CONFIG_HOME`), or an explicit path with `--config`. Without a file it uses
the documented defaults. [`config.example.toml`](config.example.toml) is a
complete, validated sample. The schema is versioned: this build accepts version
1 and rejects unknown fields.

- `[device] product_id`: optional `0x5750` or `0x5751`. Omit it when exactly one
  supported device is attached; a configured ID must be attached at run time.
- `[output] mode`: `gamepad` or `keyboard`; `name` is optional and limited to 78
  bytes (the `evdev` builder requires room for a terminator).
- `[stick]`: `rotation_deg` in `-360..=360` (clockwise on screen),
  `deadzone` in `0.0..=1.0` (radial), `response` (`linear` or `cubic`),
  `invert_x`, and `invert_y`.
- `[keyboard]`: Linux `KEY_*` names. Defaults are `KEY_A`, `KEY_W`, `KEY_D`,
  `KEY_S`, `KEY_SPACE` for A, and `KEY_LEFTSHIFT` for L3. All six must be
  distinct.

Validation rejects unknown fields, unknown key names, non-finite numbers,
out-of-range deadzones and rotations, unsupported product IDs, duplicate keys,
and over-long output names. `snap76` is reserved: enabling it is rejected
because its angular semantics are not specified in `PLAN.md`, so the driver
does not guess.

Stick mapping normalizes each axis to `[-1.0, 1.0]` with asymmetric
denominators so both endpoints are exact, then applies optional inversion,
rotation, a radial deadzone (neutral at or below, magnitude preserved above),
and a linear or `1.8 * x^3` clamped cubic response. Keyboard output presses only
on release-to-press, releases only on press-to-release, never repeats a held
key, holds both keys for diagonals, and releases every held key on recenter,
disconnect, error, and shutdown.

## udev and uinput

Install the rule so the logged-in user can open the USB device without `sudo`:

```bash
sudo install -Dm644 udev/70-gmk-linux.rules /etc/udev/rules.d/70-gmk-linux.rules
sudo udevadm control --reload-rules
sudo udevadm trigger
```

Reconnect the controller after installing the rule. The rule uses
`systemd-logind` `uaccess`, so it grants access to the active seat user rather
than making the device world-writable. Keep the file numbered below `73`:
`73-seat-late.rules` is what applies the `uaccess` ACL, and a tag added by a
later rule file is too late.

The rule also **hides the raw kernel joystick** (`GMK GMK Joystick`) from games.
Its HID descriptor declares Ry and Rz as `0..255` axes that the firmware always
reports as `0`, the minimum. SDL and Proton map Ry to the right stick, so a
game that reads the raw device sees the right stick held fully up: the camera
drifts upward, and the game keeps switching to controller prompts. The rule
clears `ID_INPUT_JOYSTICK` on the raw `event`/`js` nodes and makes them
root-only, so games use the driver's virtual gamepad instead. That gamepad
exposes only X, Y, and A. As a result, the stick works in games only while
`gmk-linux run` is active.

### Autostart

The package installs a systemd user unit, and the udev rule asks systemd to
start it (`SYSTEMD_USER_WANTS`) whenever the stick is plugged in. When building
by hand, install the unit yourself:

```bash
install -Dm644 systemd/gmk-linux.service ~/.config/systemd/user/gmk-linux.service
systemctl --user daemon-reload
```

Then replug the stick and check `systemctl --user status gmk-linux`. The unit
stops the driver with `SIGINT`, so `systemctl --user stop gmk-linux` releases
every virtual control and reattaches the kernel driver, as Ctrl-C does.

Gamepad and keyboard output use `/dev/uinput`. Load the module and confirm the
node exists:

```bash
sudo modprobe uinput
ls -l /dev/uinput
```

The included rule tags `/dev/uinput` for `uaccess` and also sets group `input`
with mode `0660`. On systems where logind does not apply `uaccess` to `uinput`,
add your user to the `input` group instead of loosening permissions further.
Membership in `input` also allows reading other input devices, so prefer
`uaccess` where it works. Do not run the driver as root.

## Verified report format

Every input report is 13 bytes: report ID `0x01`, two button bytes, X/Y as
little-endian `i16`, then Z/Rx as `i16` and Ry/Rz as `u8`. X is negative to the
left and positive to the right; Y is negative up and positive down. The A
button is HID usage 13. L3 is usage 7 and is only expected on `0483:5751`.

The HID report descriptor exposed by the tested firmware matches the 13-byte
reports. See [`docs/PROTOCOL.md`](docs/PROTOCOL.md) for the descriptor bytes and
the evidence.

## Roadmap

1. Verify the remaining native Linux acceptance items: Steam/SDL detection,
   replug/reconnect, and idle CPU use
2. Snap-76, once its angular semantics are specified and tested
3. Verify the 0483:5751 model and its L3 button

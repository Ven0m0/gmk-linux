# gmk-linux

Native Linux userspace driver for Gaming Mod Kits joystick devices. The full implementation requirements, observed USB protocol, architecture, and acceptance criteria are in [`PLAN.md`](PLAN.md).

## Target

CachyOS / Arch Linux, Rust stable. Initial hardware support targets GMK Joystick (`0483:5750`) and GMK Joystick with L3 (`0483:5751`).

## System dependencies

```bash
sudo pacman -S --needed base-devel rustup libusb
rustup default stable
```

The application is intended to run as the logged-in user, not through `sudo`. udev and `/dev/uinput` setup will be documented as part of implementation.

## Development

```bash
cargo check
cargo test
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

Hardware support is not yet implemented or verified. Follow `PLAN.md` in stages; do not assume the reference USB report layout without inspecting the connected hardware.

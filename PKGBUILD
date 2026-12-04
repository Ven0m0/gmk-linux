#!/usr/bin/env bash
# Maintainer: ven0m0.wastaken@gmail.com
# shell: bash
# shellcheck disable=SC2034,SC2154
pkgname=gmk-linux
pkgver=0.1.1 # x-release-please-version
pkgrel=1
pkgdesc="Userspace Linux driver for GMK game controllers"
arch=('x86_64')
url="https://github.com/Ven0m0/gmk-linux"
license=('MIT')
depends=('gcc-libs' 'glibc' 'libusb' 'systemd')
makedepends=('rust')
source=(
  "$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz"
)
# Update this when creating a release.
sha256sums=('SKIP')

_archive_dir="$pkgname-$pkgver"
_rust_target="$CARCH-unknown-linux-gnu"

# NOTE: $srcdir is only populated when makepkg invokes the build functions, not
# while the PKGBUILD is sourced. Deriving CARGO_HOME/CARGO_TARGET_DIR at parse
# time would expand to /cargo-home and /target, which the unprivileged build
# user cannot write to. Reference $srcdir inside the functions instead.

_resolve_archive_dir() {
  local candidate
  for candidate in \
    "$srcdir/$_archive_dir" \
    "$srcdir/$pkgname-$pkgver"
  do
    if [[ -d "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done

  printf 'Missing extracted source directory in %s\n' "$srcdir" >&2
  return 1
}

prepare() {
  cd "$(_resolve_archive_dir)" || return 1
  export CARGO_HOME="$srcdir/cargo-home"
  cargo fetch --locked --target "$_rust_target"
}

build() {
  cd "$(_resolve_archive_dir)" || return 1
  export CARGO_HOME="$srcdir/cargo-home"
  export CARGO_TARGET_DIR="$srcdir/target"
  # RUSTFLAGS overrides the default target CPU; CI sets this for the generic x86-64 build.
  if [[ -n "${GMK_TARGET_CPU:-}" ]]; then
    export RUSTFLAGS="-Ctarget-cpu=$GMK_TARGET_CPU"
  fi
  cargo build --release --frozen --bin gmk-linux
}

check() {
  cd "$(_resolve_archive_dir)" || return 1
  export CARGO_HOME="$srcdir/cargo-home"
  export CARGO_TARGET_DIR="$srcdir/target"
  cargo test --frozen
}

package() {
  cd "$(_resolve_archive_dir)" || return 1
  install -Dm755 "$srcdir/target/release/gmk-linux" "$pkgdir/usr/bin/gmk-linux"
  install -Dm644 udev/70-gmk-linux.rules "$pkgdir/usr/lib/udev/rules.d/70-gmk-linux.rules"
  install -Dm644 systemd/gmk-linux.service "$pkgdir/usr/lib/systemd/user/gmk-linux.service"
  install -Dm644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"
  install -Dm644 config.example.toml "$pkgdir/usr/share/doc/$pkgname/config.example.toml"
  install -Dm644 docs/PROTOCOL.md "$pkgdir/usr/share/doc/$pkgname/PROTOCOL.md"
  if [[ -f LICENSE ]]; then
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  fi
}

#!/usr/bin/env bash
# Build and install gmk-linux as an Arch package through PKGBUILD.
#
# By default the package is built from this checkout's working tree (including
# uncommitted changes). With --release, makepkg downloads the tagged release
# tarball named in PKGBUILD instead.
set -Eeuo pipefail

usage() {
  cat <<'EOF'
Usage: ./install.sh [options]

Build gmk-linux with makepkg and install it with pacman.

Options:
  --release     Build the tagged release from GitHub instead of this checkout
  --nocheck     Skip the PKGBUILD check() step (cargo test)
  --keep        Keep the temporary build directory
  --no-enable   Do not reload udev rules, load uinput, or restart the service
  -h, --help    Show this help
EOF
}

die() {
  printf 'install.sh: %s\n' "$*" >&2
  exit 1
}

info() {
  printf '==> %s\n' "$*"
}

release=0
nocheck=0
keep=0
enable=1
while (($#)); do
  case $1 in
    --release) release=1 ;;
    --nocheck) nocheck=1 ;;
    --keep) keep=1 ;;
    --no-enable) enable=0 ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      die "unknown option: $1"
      ;;
  esac
  shift
done

# makepkg refuses to run as root, and the driver must not run as root either.
((EUID != 0)) || die "run as your normal user; sudo is requested when needed"

for cmd in makepkg pacman sudo tar; do
  command -v "$cmd" >/dev/null || die "missing required command: $cmd"
done

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
[[ -f $repo/PKGBUILD ]] || die "PKGBUILD not found in $repo"

pkgname=gmk-linux
pkgver=$(sed -n 's/^pkgver=\([^ #]*\).*/\1/p' "$repo/PKGBUILD" | head -n1)
[[ -n $pkgver ]] || die "could not read pkgver from PKGBUILD"

# Build outside the checkout: inside it, makepkg would use the repository's
# own src/ directory as its build directory.
builddir=$(mktemp -d "${TMPDIR:-/tmp}/$pkgname-build.XXXXXX")
cleanup() {
  if ((keep)); then
    info "Build directory kept: $builddir"
  else
    rm -rf -- "$builddir"
  fi
}
trap cleanup EXIT

cp -- "$repo/PKGBUILD" "$builddir/"

if ((release)); then
  info "Building release v$pkgver from GitHub"
else
  # makepkg uses an existing source file of the expected name instead of
  # downloading it, so a tarball of the working tree replaces the release.
  info "Packaging working tree as $pkgname-$pkgver"
  tar -C "$repo" \
    --exclude-vcs --exclude=./target --exclude=./pkg \
    --exclude=./.codegraph --exclude=./.ruff_cache \
    --exclude='*.pkg.tar.zst' --exclude="$pkgname-*.tar.gz" \
    --transform "s,^\.,$pkgname-$pkgver," \
    -czf "$builddir/$pkgname-$pkgver.tar.gz" .
fi

makepkg_args=(--syncdeps --clean --force --noconfirm)
((nocheck)) && makepkg_args+=(--nocheck)

info "Running makepkg"
(cd -- "$builddir" && makepkg "${makepkg_args[@]}")

shopt -s nullglob
packages=("$builddir/$pkgname-$pkgver"-*.pkg.tar.zst)
shopt -u nullglob
((${#packages[@]} == 1)) || die "expected one built package, found ${#packages[@]}"

# One sudo call, so the password is asked for at most once.
info "Installing ${packages[0]##*/}"
if ((enable)); then
  sudo sh -c '
    set -e
    pacman -U --noconfirm "$1"
    modprobe uinput
    udevadm control --reload-rules
    udevadm trigger --subsystem-match=usb --subsystem-match=input --subsystem-match=misc
  ' sh "${packages[0]}"

  systemctl --user daemon-reload
  if systemctl --user is-active --quiet "$pkgname.service"; then
    info "Restarting the running $pkgname user service"
    systemctl --user restart "$pkgname.service"
  fi
else
  sudo pacman -U --noconfirm "${packages[0]}"
fi

info "Installed $pkgname $pkgver"
cat <<EOF
Replug the controller: the udev rule grants access and starts the
$pkgname user service. Check it with:
  systemctl --user status $pkgname
EOF

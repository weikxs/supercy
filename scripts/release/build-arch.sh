#!/usr/bin/env bash
# Builds the Arch Linux package of a release from packaging/arch/PKGBUILD, as
# <out>/supercy_<version>_linux_amd64.pkg.tar.zst. Release and Full workflows only, as root in an
# archlinux:base-devel container: makepkg refuses root, so it runs as a throwaway user.
#
# usage: scripts/release/build-arch.sh <version> <out>
#   e.g. build-arch.sh 0.1.0 dist
set -euo pipefail

version=${1:?usage: build-arch.sh <version> <out>}
out=${2:?usage: build-arch.sh <version> <out>}

fail() {
  echo "build-arch: $*" >&2
  exit 1
}
[[ $(id -u) = 0 ]] || fail "runs as root in an Arch Linux container (CI only)"
[[ -f /etc/arch-release ]] || fail "runs on Arch Linux"

cd "$(dirname "$0")/../.."
root=$(pwd)
pkgver=$(sed -n 's/^pkgver=//p' packaging/arch/PKGBUILD)
[[ $pkgver = "${version%%-*}" ]] || fail "packaging/arch/PKGBUILD has pkgver=$pkgver, not ${version%%-*}"

pacman -Syu --noconfirm --needed git rustup gtk4 dbus
export RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
rustup toolchain install
id builder >/dev/null 2>&1 || useradd --create-home builder
mkdir -p "$RUSTUP_HOME" "$CARGO_HOME"
chmod -R a+rwX "$RUSTUP_HOME" "$CARGO_HOME"
chown -R builder: "$root"
su builder -c "cd '$root/packaging/arch' && RUSTUP_HOME='$RUSTUP_HOME' CARGO_HOME='$CARGO_HOME' PATH='$CARGO_HOME/bin:$PATH' makepkg --noconfirm --cleanbuild"

built=("$root"/packaging/arch/supercy-"$pkgver"-*-x86_64.pkg.tar.zst)
[[ ${#built[@]} = 1 && -f ${built[0]} ]] || fail "makepkg did not leave one package: ${built[*]}"
mkdir -p "$out"
name="supercy_${version}_linux_amd64.pkg.tar.zst"
mv "${built[0]}" "$out/$name"
echo "build-arch: $out/$name"

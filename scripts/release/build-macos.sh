#!/bin/sh
# Builds the Apple silicon Supercy.app in the Release configuration and packages it as the release's
# disk image, <out>/supercy_<version>_darwin_arm64.dmg. The Rust core is built for aarch64-apple-darwin
# and the Xcode project for arm64 with that library. The app keeps the ad-hoc signature of the Xcode
# project: it is not signed with an Apple Developer ID or notarized.
#
# Release and Full workflows only, on an Apple silicon runner. Developers build the app with
# make macos-app.
#
# usage: scripts/release/build-macos.sh <version> <out>
#   e.g. build-macos.sh 0.1.0 dist
set -eu

version=${1:?usage: build-macos.sh <version> <out>}
out=${2:?usage: build-macos.sh <version> <out>}

say() { echo "build-macos: $*"; }
fail() {
	echo "build-macos: $*" >&2
	exit 1
}

[ "$(uname -s)" = Darwin ] || fail "the macOS app is built on macOS"
[ "${CI:-}" = true ] || fail "runs in CI only (the release and full workflows); use make macos-app on a Mac"

cd "$(dirname "$0")/../.."
root=$(pwd)
readonly ARCH=arm64
readonly RUST_TARGET=aarch64-apple-darwin
readonly CORE_LIB="$root/target/$RUST_TARGET/release/libcy_ffi.a"
# System frameworks the Rust core needs; keep in step with RUST_FRAMEWORKS in
# apps/macos/tools/generate_project.py.
readonly RUST_FRAMEWORKS="-framework SystemConfiguration"

app_version=$(scripts/release/app-version.sh)
[ "$app_version" = "${version%%-*}" ] || fail "the app's version is $app_version, not ${version%%-*}"

mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

[ "$(uname -m)" = "$ARCH" ] || fail "build it on an Apple silicon Mac, not $(uname -m)"

# 1. The Rust core.
say "building the Rust core for $RUST_TARGET"
cargo build -p cy-ffi --release --locked --target "$RUST_TARGET"

# 2. The app, linked against it.
say "building Supercy.app"
(cd apps/macos && xcodebuild build -project Supercy.xcodeproj -scheme Supercy -configuration Release \
	-destination 'generic/platform=macOS' -derivedDataPath "$work/DerivedData" \
	ARCHS="$ARCH" ONLY_ACTIVE_ARCH=NO OTHER_LDFLAGS="$CORE_LIB $RUST_FRAMEWORKS" -quiet)
app="$work/DerivedData/Build/Products/Release/Supercy.app"
[ -x "$app/Contents/MacOS/Supercy" ] || fail "$app was not built"
archs=$(lipo -archs "$app/Contents/MacOS/Supercy")
[ "$archs" = "$ARCH" ] || fail "Supercy.app is built for $archs, expected $ARCH"
built=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$app/Contents/Info.plist")
[ "$built" = "$app_version" ] || fail "Supercy.app says version $built, expected $app_version"
codesign --verify --deep --strict "$app" || fail "the app's ad-hoc signature does not verify"

# 3. The disk image: the app and a link to Applications.
mkdir -p "$work/dmg"
ditto "$app" "$work/dmg/Supercy.app"
ln -s /Applications "$work/dmg/Applications"
name="supercy_${version}_darwin_arm64.dmg"
hdiutil create -quiet -volname Supercy -srcfolder "$work/dmg" -ov -format UDZO "$out/$name"
say "$out/$name ($archs, version $built)"

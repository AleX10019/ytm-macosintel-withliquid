#!/bin/sh
# Build ytm-rs (Liquid Glass Edition) for macOS Intel (x86_64-apple-darwin)
# and package ytm-rs.app, .dmg installer, and portable .zip in ./out/
#
# Usage on macOS (Intel or Apple Silicon):
#   sh build-macos-intel.sh

set -e

here=$(cd "$(dirname "$0")" && pwd)
cd "$here"

if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: Rust/Cargo is not installed. Install it via:"
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    exit 1
fi

TARGET="x86_64-apple-darwin"
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

echo "=== 1. Ensuring Rust target $TARGET is installed ==="
rustup target add "$TARGET"

echo "=== 2. Building release binary for macOS Intel ($TARGET) ==="
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
cargo build --release --target "$TARGET"

BIN="target/$TARGET/release/ytm-rs"
if [ ! -f "$BIN" ]; then
    echo "Error: Build finished but $BIN was not found."
    exit 1
fi

echo "=== 3. Bundling ytm-rs.app and .dmg installer ==="
STAGE="out/dmg-x86_64"
DMG="out/ytm-rs-setup-${VERSION}-macos-x86_64.dmg"
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"

sh macos/bundle.sh "$BIN" "$VERSION" "$STAGE"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "YT Music" -srcfolder "$STAGE" -ov -format UDZO "$DMG"

echo "=== 4. Creating portable .zip ==="
PORTABLE_DIR="ytm-rs-portable-${VERSION}-macos-x86_64"
rm -rf "out/$PORTABLE_DIR" "out/${PORTABLE_DIR}.zip"
mkdir -p "out/$PORTABLE_DIR"
sh macos/bundle.sh "$BIN" "$VERSION" "out/$PORTABLE_DIR" portable
cp README.md LICENSE "out/$PORTABLE_DIR/"
ditto -c -k --norsrc --keepParent "out/$PORTABLE_DIR" "out/${PORTABLE_DIR}.zip"

echo ""
echo "Done! macOS Intel outputs:"
echo "  Installer DMG : $here/$DMG"
echo "  Portable ZIP  : $here/out/${PORTABLE_DIR}.zip"
echo "  App Bundle    : $here/$STAGE/ytm-rs.app"

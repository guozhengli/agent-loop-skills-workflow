#!/bin/bash

set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
APP_NAME="AI Loop Dev Workbench"
TARGET="aarch64-apple-darwin"
VERSION=${1:-0.1.0}
OUTPUT_DIR="$ROOT_DIR/dist/macos"
APP_PATH="$OUTPUT_DIR/$APP_NAME.app"
DMG_PATH="$OUTPUT_DIR/AI-Loop-Dev-Workbench-$VERSION-arm64.dmg"
WEB_APP_DIR="$ROOT_DIR/apps/workbench-web"
API_MANIFEST="$ROOT_DIR/apps/workbench-api/Cargo.toml"
LAUNCHER_TEMPLATE="$ROOT_DIR/packaging/macos/launcher.sh"
PLIST_TEMPLATE="$ROOT_DIR/packaging/macos/Info.plist"
BUILD_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/ai-loop-macos-build.XXXXXX")

cleanup() {
  rm -rf "$BUILD_ROOT"
}
trap cleanup EXIT HUP INT TERM

case "$VERSION" in
  ''|*[!0-9.]*)
    printf 'Version must contain only digits and dots: %s\n' "$VERSION" >&2
    exit 2
    ;;
esac

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
  printf 'This build script requires Apple Silicon macOS.\n' >&2
  exit 2
fi

for command_name in npm cargo plutil codesign hdiutil file; do
  command -v "$command_name" >/dev/null 2>&1 || {
    printf 'Missing required command: %s\n' "$command_name" >&2
    exit 2
  }
done

printf 'Building frontend...\n'
(
  cd "$WEB_APP_DIR"
  npm ci
  npm run build
)

printf 'Building Rust API for %s...\n' "$TARGET"
cargo build \
  --manifest-path "$API_MANIFEST" \
  --locked \
  --release \
  --target "$TARGET" \
  --target-dir "$BUILD_ROOT/cargo"

API_BIN="$BUILD_ROOT/cargo/$TARGET/release/workbench-api"
WEB_DIST="$WEB_APP_DIR/dist"

[ -x "$API_BIN" ] || {
  printf 'Rust binary was not produced: %s\n' "$API_BIN" >&2
  exit 1
}
[ -f "$WEB_DIST/index.html" ] || {
  printf 'Frontend build was not produced: %s\n' "$WEB_DIST/index.html" >&2
  exit 1
}
file "$API_BIN" | grep -q 'arm64' || {
  printf 'Rust binary is not arm64: %s\n' "$API_BIN" >&2
  exit 1
}

rm -rf "$APP_PATH" "$DMG_PATH"
mkdir -p "$APP_PATH/Contents/MacOS" "$APP_PATH/Contents/Resources/web"
cp "$LAUNCHER_TEMPLATE" "$APP_PATH/Contents/MacOS/$APP_NAME"
cp "$API_BIN" "$APP_PATH/Contents/MacOS/workbench-api"
cp "$PLIST_TEMPLATE" "$APP_PATH/Contents/Info.plist"
cp -R "$WEB_DIST/." "$APP_PATH/Contents/Resources/web/"
chmod 755 "$APP_PATH/Contents/MacOS/$APP_NAME" "$APP_PATH/Contents/MacOS/workbench-api"

plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP_PATH/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$VERSION" "$APP_PATH/Contents/Info.plist"
plutil -lint "$APP_PATH/Contents/Info.plist"

printf 'Applying ad-hoc signature...\n'
codesign --force --deep --sign - --timestamp=none "$APP_PATH"
codesign --verify --deep --strict "$APP_PATH"

DMG_ROOT="$BUILD_ROOT/dmg"
mkdir -p "$DMG_ROOT"
cp -R "$APP_PATH" "$DMG_ROOT/"
ln -s /Applications "$DMG_ROOT/Applications"

printf 'Creating DMG...\n'
hdiutil create \
  -volname "$APP_NAME" \
  -srcfolder "$DMG_ROOT" \
  -format UDZO \
  -ov \
  "$DMG_PATH"

printf 'Created:\n  %s\n  %s\n' "$APP_PATH" "$DMG_PATH"

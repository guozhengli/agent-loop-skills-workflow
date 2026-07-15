#!/bin/bash

set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
APP_NAME="AI Loop Dev Workbench"
APP_PATH=${1:-"$ROOT_DIR/dist/macos/$APP_NAME.app"}
DMG_PATH=${2:-}
TEST_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/ai-loop-macos-test.XXXXXX")
TEST_HOME="$TEST_ROOT/home"
SUPPORT_DIR="$TEST_HOME/Library/Application Support/$APP_NAME"
PID_FILE="$SUPPORT_DIR/run/workbench.pid"
DATABASE_PATH="$SUPPORT_DIR/data/workbench.db"
MOUNT_POINT=""
TEST_PORT=$((50000 + ($$ % 10000)))
WEB_ORIGIN="http://127.0.0.1:$TEST_PORT"

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

cleanup() {
  if [ -f "$PID_FILE" ]; then
    pid=$(sed -n '1p' "$PID_FILE" 2>/dev/null || true)
    case "$pid" in
      ''|*[!0-9]*) ;;
      *)
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        ;;
    esac
  fi
  if [ -n "$MOUNT_POINT" ]; then
    hdiutil detach "$MOUNT_POINT" >/dev/null 2>&1 || hdiutil detach -force "$MOUNT_POINT" >/dev/null 2>&1 || true
  fi
  rm -rf "$TEST_ROOT"
}
trap cleanup EXIT HUP INT TERM

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
  fail "tests require Apple Silicon macOS"
fi

for command_name in curl file codesign hdiutil shasum; do
  command -v "$command_name" >/dev/null 2>&1 || fail "missing command: $command_name"
done

[ -d "$APP_PATH" ] || fail "app bundle not found: $APP_PATH"
if [ -z "$DMG_PATH" ]; then
  DMG_PATH=$(find "$ROOT_DIR/dist/macos" -maxdepth 1 -name 'AI-Loop-Dev-Workbench-*-arm64.dmg' -print | sort | tail -n 1)
fi
[ -f "$DMG_PATH" ] || fail "DMG not found: $DMG_PATH"

LAUNCHER="$APP_PATH/Contents/MacOS/$APP_NAME"
API_BIN="$APP_PATH/Contents/MacOS/workbench-api"
INDEX_FILE="$APP_PATH/Contents/Resources/web/index.html"

[ -x "$LAUNCHER" ] || fail "launcher is missing or not executable"
[ -x "$API_BIN" ] || fail "API binary is missing or not executable"
[ -f "$INDEX_FILE" ] || fail "bundled index.html is missing"

file "$API_BIN" | grep -q 'Mach-O 64-bit executable arm64' || fail "API binary is not an arm64 Mach-O executable"
codesign --verify --deep --strict "$APP_PATH" || fail "codesign verification failed"

mkdir -p "$TEST_HOME"
HOME="$TEST_HOME" \
WORKBENCH_APP_SUPPORT_DIR="$SUPPORT_DIR" \
WORKBENCH_BIND_ADDR="127.0.0.1:$TEST_PORT" \
WORKBENCH_WEB_ORIGIN="$WEB_ORIGIN" \
WORKBENCH_NO_OPEN=1 \
WORKBENCH_STARTUP_WAIT_ATTEMPTS=120 \
  "$LAUNCHER" &
first_launcher_pid=$!
HOME="$TEST_HOME" \
WORKBENCH_APP_SUPPORT_DIR="$SUPPORT_DIR" \
WORKBENCH_BIND_ADDR="127.0.0.1:$TEST_PORT" \
WORKBENCH_WEB_ORIGIN="$WEB_ORIGIN" \
WORKBENCH_NO_OPEN=1 \
WORKBENCH_STARTUP_WAIT_ATTEMPTS=120 \
  "$LAUNCHER" &
second_launcher_pid=$!
wait "$first_launcher_pid"
wait "$second_launcher_pid"

[ -f "$PID_FILE" ] || fail "launcher did not create the pid file"
first_pid=$(sed -n '1p' "$PID_FILE")
case "$first_pid" in
  ''|*[!0-9]*) fail "pid file is invalid" ;;
esac
kill -0 "$first_pid" 2>/dev/null || fail "packaged API is not running"

curl --silent --show-error --fail "$WEB_ORIGIN/api/health" | grep -q 'ok' || fail "health endpoint did not report ok"
curl --silent --show-error --fail "$WEB_ORIGIN/" | grep -Eqi '<!doctype|<html' || fail "same-origin frontend index was not served"
[ -f "$DATABASE_PATH" ] || fail "database was not created in Application Support"
case "$DATABASE_PATH" in
  "$APP_PATH"/*) fail "database was written inside the app bundle" ;;
esac

HOME="$TEST_HOME" \
WORKBENCH_APP_SUPPORT_DIR="$SUPPORT_DIR" \
WORKBENCH_BIND_ADDR="127.0.0.1:$TEST_PORT" \
WORKBENCH_WEB_ORIGIN="$WEB_ORIGIN" \
WORKBENCH_NO_OPEN=1 \
WORKBENCH_STARTUP_WAIT_ATTEMPTS=120 \
  "$LAUNCHER"

second_pid=$(sed -n '1p' "$PID_FILE")
[ "$first_pid" = "$second_pid" ] || fail "single instance check started a second API process"
kill -0 "$second_pid" 2>/dev/null || fail "single instance pid is no longer running"
curl --silent --show-error --fail "$WEB_ORIGIN/api/health" | grep -q 'ok' || fail "single instance health check failed"

attach_output=$(hdiutil attach -nobrowse -readonly "$DMG_PATH") || fail "DMG mount failed"
MOUNT_POINT=$(printf '%s\n' "$attach_output" | sed -n 's|^.*\(/Volumes/.*\)$|\1|p' | tail -n 1)
[ -n "$MOUNT_POINT" ] || fail "could not determine the DMG mount point"
[ -d "$MOUNT_POINT/$APP_NAME.app" ] || fail "mounted DMG does not contain the app"
[ -L "$MOUNT_POINT/Applications" ] || fail "mounted DMG does not contain the Applications symlink"

app_size=$(du -sh "$APP_PATH" | awk '{print $1}')
dmg_size=$(du -sh "$DMG_PATH" | awk '{print $1}')
dmg_sha=$(shasum -a 256 "$DMG_PATH" | awk '{print $1}')

printf 'PASS: macOS app smoke test\n'
printf '  App: %s (%s)\n' "$APP_PATH" "$app_size"
printf '  DMG: %s (%s)\n' "$DMG_PATH" "$dmg_size"
printf '  SHA-256: %s\n' "$dmg_sha"

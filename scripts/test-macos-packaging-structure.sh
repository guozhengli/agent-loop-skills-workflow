#!/bin/bash

set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

assert_file() {
  [ -f "$ROOT_DIR/$1" ] || fail "missing $1"
}

assert_executable() {
  [ -x "$ROOT_DIR/$1" ] || fail "$1 is not executable"
}

assert_contains() {
  file=$1
  pattern=$2
  description=$3
  LC_ALL=C grep -Eq "$pattern" "$ROOT_DIR/$file" || fail "$file does not cover $description"
}

assert_file packaging/macos/launcher.sh
assert_file packaging/macos/Info.plist
assert_file scripts/build-macos-app.sh
assert_file scripts/test-macos-app.sh
assert_file docs/guides/TEST_MACOS_APP.md

assert_executable packaging/macos/launcher.sh
assert_executable scripts/build-macos-app.sh
assert_executable scripts/test-macos-app.sh

assert_contains packaging/macos/Info.plist '__APP_VERSION__' 'build-time version replacement'
assert_contains packaging/macos/Info.plist '<string>arm64</string>' 'Apple Silicon architecture declaration'
assert_contains packaging/macos/Info.plist 'AI Loop Dev Workbench' 'bundle display name'

assert_contains packaging/macos/launcher.sh 'Application Support' 'Application Support state directory'
assert_contains packaging/macos/launcher.sh 'AI Loop Dev Workbench' 'Application Support application name'
assert_contains packaging/macos/launcher.sh 'workbench\.pid' 'pid-file single-instance control'
assert_contains packaging/macos/launcher.sh 'launch\.lock' 'atomic concurrent-launch control'
assert_contains packaging/macos/launcher.sh 'workbench\.log' 'persistent launcher logging'
assert_contains packaging/macos/launcher.sh 'startup-url' 'startup URL handoff'
assert_contains packaging/macos/launcher.sh '/api/health' 'health readiness wait'
assert_contains packaging/macos/launcher.sh 'open' 'default browser launch'
assert_contains packaging/macos/launcher.sh 'WORKBENCH_NO_OPEN' 'browser suppression for automated tests'
assert_contains packaging/macos/launcher.sh '/Applications/ChatGPT\.app/Contents/Resources' 'Finder-safe ChatGPT resource PATH'
assert_contains packaging/macos/launcher.sh '\$HOME/\.local/bin' 'Finder-safe local bin PATH'
assert_contains packaging/macos/launcher.sh '\$HOME/\.cargo/bin' 'Finder-safe Cargo bin PATH'
assert_contains packaging/macos/launcher.sh '/opt/homebrew/bin' 'Finder-safe Homebrew PATH'
assert_contains packaging/macos/launcher.sh '/usr/local/bin' 'Finder-safe local system PATH'
assert_contains packaging/macos/launcher.sh '/usr/bin' 'Finder-safe system PATH'

assert_contains scripts/build-macos-app.sh 'npm ci' 'reproducible frontend install'
assert_contains scripts/build-macos-app.sh 'npm run build' 'frontend production build'
assert_contains scripts/build-macos-app.sh 'aarch64-apple-darwin' 'arm64 Rust release target'
assert_contains scripts/build-macos-app.sh 'Resources/web' 'bundled frontend resources'
assert_contains scripts/build-macos-app.sh 'codesign' 'ad-hoc code signing'
assert_contains scripts/build-macos-app.sh 'hdiutil' 'DMG creation'
assert_contains scripts/build-macos-app.sh 'Applications' 'Applications symlink in DMG'
assert_contains scripts/build-macos-app.sh 'dist/macos' 'packaging output directory'

assert_contains scripts/test-macos-app.sh 'file' 'binary architecture verification'
assert_contains scripts/test-macos-app.sh 'codesign --verify' 'signature verification'
assert_contains scripts/test-macos-app.sh '/api/health' 'health verification'
assert_contains scripts/test-macos-app.sh 'index\.html|<!doctype' 'frontend index verification'
assert_contains scripts/test-macos-app.sh 'workbench\.db' 'Application Support database verification'
assert_contains scripts/test-macos-app.sh 'single' 'single-instance verification'
assert_contains scripts/test-macos-app.sh 'hdiutil attach' 'DMG mount verification'
assert_contains scripts/test-macos-app.sh 'trap' 'reliable cleanup'

assert_contains docs/guides/TEST_MACOS_APP.md 'Gatekeeper' 'unnotarized Gatekeeper guidance'
assert_contains docs/guides/TEST_MACOS_APP.md '未公证' 'notarization limitation'
assert_contains docs/guides/TEST_MACOS_APP.md 'Finder' 'Finder launch PATH guidance'

printf 'PASS: macOS packaging structure is complete\n'

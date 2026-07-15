#!/bin/bash

set -eu

APP_NAME="AI Loop Dev Workbench"
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CONTENTS_DIR=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
API_BIN="$SCRIPT_DIR/workbench-api"
WEB_DIR="$CONTENTS_DIR/Resources/web"
SUPPORT_DIR=${WORKBENCH_APP_SUPPORT_DIR:-"$HOME/Library/Application Support/$APP_NAME"}
DATA_DIR="$SUPPORT_DIR/data"
LOG_DIR="$SUPPORT_DIR/logs"
RUN_DIR="$SUPPORT_DIR/run"
DATABASE_PATH="$DATA_DIR/workbench.db"
LOG_FILE="$LOG_DIR/workbench.log"
PID_FILE="$RUN_DIR/workbench.pid"
STARTUP_URL_FILE="$RUN_DIR/startup-url"
LAUNCH_LOCK_DIR="$RUN_DIR/launch.lock"
BIND_ADDR=${WORKBENCH_BIND_ADDR:-127.0.0.1:4317}
WEB_ORIGIN=${WORKBENCH_WEB_ORIGIN:-"http://$BIND_ADDR"}
HEALTH_URL="$WEB_ORIGIN/api/health"
STARTUP_WAIT_ATTEMPTS=${WORKBENCH_STARTUP_WAIT_ATTEMPTS:-120}

# Finder launches apps with a minimal environment. Keep a fixed executable search
# path for Codex CLI and common local tool installations without loading shell files.
PATH="/Applications/ChatGPT.app/Contents/Resources:$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export PATH

umask 077
mkdir -p "$DATA_DIR" "$LOG_DIR" "$RUN_DIR"
chmod 700 "$SUPPORT_DIR" "$DATA_DIR" "$LOG_DIR" "$RUN_DIR"
touch "$LOG_FILE"
chmod 600 "$LOG_FILE"

acquire_launch_lock() {
  attempt=0
  while ! mkdir "$LAUNCH_LOCK_DIR" 2>/dev/null; do
    attempt=$((attempt + 1))
    if [ "$attempt" -ge "$STARTUP_WAIT_ATTEMPTS" ]; then
      log "timed out waiting for launch lock"
      return 1
    fi
    sleep 0.25
  done
}

release_launch_lock() {
  rmdir "$LAUNCH_LOCK_DIR" 2>/dev/null || true
}

log() {
  printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$1" >>"$LOG_FILE"
}

read_pid() {
  if [ ! -f "$PID_FILE" ]; then
    return 1
  fi

  pid=$(sed -n '1p' "$PID_FILE" 2>/dev/null || true)
  case "$pid" in
    ''|*[!0-9]*) return 1 ;;
  esac
  printf '%s\n' "$pid"
}

process_is_packaged_api() {
  pid=$1
  kill -0 "$pid" 2>/dev/null || return 1
  command_line=$(ps -p "$pid" -o command= 2>/dev/null || true)
  case "$command_line" in
    *"$API_BIN"*) return 0 ;;
    *) return 1 ;;
  esac
}

health_is_ready() {
  /usr/bin/curl --silent --show-error --fail --max-time 1 "$HEALTH_URL" >/dev/null 2>&1
}

open_startup_url() {
  [ -s "$STARTUP_URL_FILE" ] || return 1
  startup_url=$(sed -n '1p' "$STARTUP_URL_FILE")
  case "$startup_url" in
    "$WEB_ORIGIN"*) ;;
    *)
      log "refusing unexpected startup URL"
      return 1
      ;;
  esac

  if [ "${WORKBENCH_NO_OPEN:-0}" != "1" ]; then
    /usr/bin/open "$startup_url"
  fi
}

wait_for_existing_instance() {
  pid=$1
  attempt=0
  while [ "$attempt" -lt "$STARTUP_WAIT_ATTEMPTS" ]; do
    if ! process_is_packaged_api "$pid"; then
      return 1
    fi
    if health_is_ready && open_startup_url; then
      return 0
    fi
    attempt=$((attempt + 1))
    sleep 0.25
  done
  return 1
}

acquire_launch_lock || exit 1
trap release_launch_lock EXIT HUP INT TERM

if existing_pid=$(read_pid); then
  if process_is_packaged_api "$existing_pid"; then
    log "existing instance detected"
    if wait_for_existing_instance "$existing_pid"; then
      exit 0
    fi
    log "existing instance did not become ready"
    exit 1
  fi
fi

rm -f "$PID_FILE" "$STARTUP_URL_FILE"

if health_is_ready; then
  log "port $BIND_ADDR is already serving another healthy process"
  exit 1
fi

[ -x "$API_BIN" ] || {
  log "missing executable: $API_BIN"
  exit 1
}
[ -f "$WEB_DIR/index.html" ] || {
  log "missing web bundle: $WEB_DIR/index.html"
  exit 1
}

log "starting packaged workbench"
WORKBENCH_BIND_ADDR="$BIND_ADDR" \
WORKBENCH_DATABASE_PATH="$DATABASE_PATH" \
WORKBENCH_WEB_ORIGIN="$WEB_ORIGIN" \
WORKBENCH_STATIC_WEB_DIR="$WEB_DIR" \
WORKBENCH_STARTUP_URL_FILE="$STARTUP_URL_FILE" \
  "$API_BIN" >>"$LOG_FILE" 2>&1 &
api_pid=$!
printf '%s\n' "$api_pid" >"$PID_FILE"
chmod 600 "$PID_FILE"

if wait_for_existing_instance "$api_pid"; then
  log "workbench is ready"
  exit 0
fi

log "workbench failed to become ready"
kill "$api_pid" 2>/dev/null || true
wait "$api_pid" 2>/dev/null || true
rm -f "$PID_FILE" "$STARTUP_URL_FILE"
exit 1

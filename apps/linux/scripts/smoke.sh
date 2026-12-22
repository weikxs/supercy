#!/usr/bin/env bash
# Headless smoke test of the Linux shell, run by CI's `linux` job (never on a developer's machine:
# it starts an X server and a keyring of its own). Everything lives in a throwaway home under
# /tmp/supercy-smoke.*; no real clipboard, keyring or history is touched.
#
# 1. Without a Secret Service the history does not open: the app says so and writes no key.
# 2. With an unlocked GNOME Keyring under Xvfb, text and an image copied with xclip reach the
#    history, the shortcut opens it, Enter puts the chosen item back on the clipboard (which is
#    not recorded again), and the store opens again later with the key from the keyring.
#
# Usage: apps/linux/scripts/smoke.sh <supercy-linux built with --features test-hooks>
set -euo pipefail

readonly DISPLAY_NUMBER=99
# Seconds to wait for each step (the loops below are bounded by it).
readonly STEP_SECONDS=30
readonly PASSWORD="smoke-test-only"

root=$(cd "$(dirname "$0")/../../.." && pwd)

fail() {
  echo "smoke: $*" >&2
  for file in "$work"/*.log "$work"/*.err; do
    [[ -f "$file" ]] && { echo "--- $file" >&2; cat "$file" >&2; }
  done
  exit 1
}

# Waits until `$1` holds a line equal to `$2` (or matching it with -E when `$3` is "regex").
wait_for_line() {
  local file=$1 line=$2 mode=${3:-exact} i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    if [[ -f "$file" ]]; then
      if [[ "$mode" == regex ]] && grep -Eq -- "$line" "$file"; then return 0; fi
      if [[ "$mode" == exact ]] && grep -Fxq -- "$line" "$file"; then return 0; fi
    fi
    sleep 0.1
  done
  fail "timed out waiting for '$line' in $(basename "$file")"
}

# Waits until `$1` holds at least `$3` lines equal to `$2`.
wait_for_count() {
  local file=$1 line=$2 count=$3 i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    if [[ -f "$file" ]] && (($(grep -Fxc -- "$line" "$file" || true) >= count)); then return 0; fi
    sleep 0.1
  done
  fail "timed out waiting for $count x '$line' in $(basename "$file")"
}

if [[ "${1:-}" != --inner ]]; then
  bin=$(realpath "${1:?usage: $0 <supercy-linux>}")
  work=$(mktemp -d /tmp/supercy-smoke.XXXXXX)
  export SMOKE_WORK="$work"
  export HOME="$work/home"
  export XDG_RUNTIME_DIR="$work/run"
  export XDG_DATA_HOME="$HOME/.local/share"
  export XDG_CONFIG_HOME="$HOME/.config"
  mkdir -p "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  unset WAYLAND_DISPLAY XDG_SESSION_TYPE DBUS_SESSION_BUS_ADDRESS
  export DISPLAY=":$DISPLAY_NUMBER" GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1
  Xvfb ":$DISPLAY_NUMBER" -screen 0 1280x800x24 -nolisten tcp >"$work/xvfb.log" 2>&1 &
  xvfb=$!
  trap 'kill "$xvfb" 2>/dev/null || true' EXIT
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    [[ -S "/tmp/.X11-unix/X$DISPLAY_NUMBER" ]] && break
    sleep 0.1
  done
  [[ -S "/tmp/.X11-unix/X$DISPLAY_NUMBER" ]] || fail "Xvfb did not start"

  # 1. A session bus without any Secret Service (and without activating one).
  cat >"$work/bare-bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=$work/run</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
  bus=$(dbus-daemon --config-file="$work/bare-bus.conf" --fork --print-address=1 --print-pid=1)
  bus_address=$(sed -n 1p <<<"$bus")
  bus_pid=$(sed -n 2p <<<"$bus")
  if DBUS_SESSION_BUS_ADDRESS="$bus_address" "$bin" --dump-history >"$work/no-keyring.out" 2>"$work/no-keyring.err"; then
    fail "the history opened without a Secret Service"
  fi
  grep -q "the history did not open" "$work/no-keyring.err" || fail "no clear message without a Secret Service"
  DBUS_SESSION_BUS_ADDRESS="$bus_address" SUPERCY_TEST_LOG="$work/no-keyring.log" \
    "$bin" >"$work/no-keyring-app.err" 2>&1 &
  app=$!
  wait_for_line "$work/no-keyring.log" "failed"
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
  grep -q "Secret Service" "$work/no-keyring-app.err" || fail "the app did not name the Secret Service"
  kill "$bus_pid" 2>/dev/null || true
  echo "smoke: without a Secret Service the app refuses to start, as it should"

  # 2. A normal session bus with an unlocked keyring.
  dbus-run-session -- "$0" --inner "$bin"
  exit 0
fi

bin=$2
work=$SMOKE_WORK
log="$work/events.log"

# The login keyring, created with a password and unlocked, as at a desktop login.
mkdir -p "$XDG_DATA_HOME/keyrings"
printf 'login' >"$XDG_DATA_HOME/keyrings/default"
printf '%s' "$PASSWORD" | gnome-keyring-daemon --unlock --daemonize --components=secrets >"$work/keyring.out"
has_secrets() {
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null | grep -q "boolean true"
}
for ((i = 0; i < STEP_SECONDS * 10; i++)); do
  has_secrets && break
  sleep 0.1
done
has_secrets || fail "the keyring did not start"

SUPERCY_TEST_LOG="$log" "$bin" >"$work/app.err" 2>&1 &
app=$!
trap 'kill "$app" 2>/dev/null || true' EXIT
wait_for_line "$log" "ready"
wait_for_line "$log" "^shortcut " regex
echo "smoke: started ($(grep '^shortcut ' "$log"))"

text="smoke text $RANDOM"
printf '%s' "$text" | xclip -selection clipboard -i
wait_for_count "$log" "recorded stored" 1
xclip -selection clipboard -t image/png -i "$root/apps/linux/assets/supercy.png"
wait_for_count "$log" "recorded stored" 2
echo "smoke: text and image recorded"

# The default shortcut, Super+Shift+V (Ctrl+Alt+V if the server refused it).
if grep -Fxq "shortcut Shift+Super+V" "$log"; then keys=super+shift+v; else keys=ctrl+alt+v; fi
xdotool key "$keys"
wait_for_line "$log" "opened"
window=$(xdotool search --sync --onlyvisible --name '^Supercy$' | head -n 1)
[[ -n "$window" ]] || fail "the history window is not on screen"
xdotool windowfocus --sync "$window"
# The image is the newest row; the text is the second.
xdotool key Down Return
wait_for_line "$log" "used"
wait_for_line "$log" "recorded own"
pasted=$(xclip -selection clipboard -o)
[[ "$pasted" == "$text" ]] || fail "the clipboard holds '$pasted', not the chosen text"
echo "smoke: the history opened and put the chosen text back on the clipboard"

kill "$app"
wait "$app" 2>/dev/null || true
trap - EXIT
"$bin" --dump-history >"$work/history.out" 2>"$work/dump.err" || fail "the history did not open again"
grep -Fq "$text" "$work/history.out" || fail "the text is not in the history"
grep -q "^Image" "$work/history.out" || fail "the image is not in the history"
[[ $(wc -l <"$work/history.out") -eq 2 ]] || fail "the history holds $(wc -l <"$work/history.out") items, not 2"
echo "smoke: the history opens again with the key from the keyring; all passed"

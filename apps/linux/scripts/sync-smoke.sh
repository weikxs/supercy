#!/usr/bin/env bash
# Two Linux instances pair and sync over the container's network, run by CI's `linux` job (never
# on a developer's machine: it starts X servers and keyrings of its own). Each instance has its
# own home, X display, D-Bus session and unlocked GNOME Keyring under /tmp/supercy-sync.*; no
# real clipboard, keyring or history is touched.
#
# 1. Instance A opens a pairing window and hands its QR text to instance B (test hooks only),
#    which joins with it; both answer the same check code and switch sync on.
# 2. Both find each other on the approved network (mDNS) and connect.
# 3. Text copied on A's display arrives on B, is written to B's clipboard, and B does not record
#    that write again (Supercy's write-back marker).
#
# Usage: apps/linux/scripts/sync-smoke.sh <supercy-linux built with --features test-hooks>
set -euo pipefail

readonly DISPLAY_A=97
readonly DISPLAY_B=98
# Seconds to wait for each step (the loops below are bounded by it).
readonly STEP_SECONDS=120
readonly PASSWORD="smoke-test-only"

fail() {
  echo "sync-smoke: $*" >&2
  for file in "$SMOKE_WORK"/*/*.log "$SMOKE_WORK"/*/*.err; do
    [[ -f "$file" ]] && { echo "--- $file" >&2; cat "$file" >&2; }
  done
  echo "--- /proc/net/route" >&2
  cat /proc/net/route >&2
  echo "--- /proc/net/arp" >&2
  cat /proc/net/arp >&2
  exit 1
}

# Waits until `$1` holds a line matching the extended regular expression `$2`.
wait_for() {
  local file=$1 pattern=$2 i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    if [[ -f "$file" ]] && grep -Eq -- "$pattern" "$file"; then return 0; fi
    sleep 0.1
  done
  fail "timed out waiting for '$pattern' in $file"
}

# One instance, inside its own D-Bus session: its keyring, then the app.
if [[ "${1:-}" == --instance ]]; then
  name=$2 bin=$3 role=$4
  dir="$SMOKE_WORK/$name"
  export HOME="$dir/home"
  export XDG_RUNTIME_DIR="$dir/run"
  export XDG_DATA_HOME="$HOME/.local/share"
  export XDG_CONFIG_HOME="$HOME/.config"
  mkdir -p "$XDG_DATA_HOME/keyrings" "$XDG_CONFIG_HOME"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  printf 'login' >"$XDG_DATA_HOME/keyrings/default"
  printf '%s' "$PASSWORD" | gnome-keyring-daemon --unlock --daemonize --components=secrets >"$dir/keyring.out"
  for ((i = 0; i < 300; i++)); do
    if dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
      org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null | grep -q "boolean true"; then
      break
    fi
    sleep 0.1
  done
  echo $$ >"$dir/pid"
  exec env SUPERCY_TEST_LOG="$dir/events.log" SUPERCY_TEST_SYNC="$role" "$bin" >"$dir/app.err" 2>&1
fi

bin=$(realpath "${1:?usage: $0 <supercy-linux>}")
SMOKE_WORK=$(mktemp -d /tmp/supercy-sync.XXXXXX)
export SMOKE_WORK
unset WAYLAND_DISPLAY XDG_SESSION_TYPE DBUS_SESSION_BUS_ADDRESS
export GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1
mkdir -p "$SMOKE_WORK/a" "$SMOKE_WORK/b"

pids=()
cleanup() {
  for name in a b; do
    [[ -f "$SMOKE_WORK/$name/pid" ]] && kill "$(cat "$SMOKE_WORK/$name/pid")" 2>/dev/null || true
  done
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
}
trap cleanup EXIT

for number in "$DISPLAY_A" "$DISPLAY_B"; do
  Xvfb ":$number" -screen 0 1280x800x24 -nolisten tcp >"$SMOKE_WORK/xvfb-$number.err" 2>&1 &
  pids+=($!)
  for ((i = 0; i < 300; i++)); do
    [[ -S "/tmp/.X11-unix/X$number" ]] && break
    sleep 0.1
  done
  [[ -S "/tmp/.X11-unix/X$number" ]] || fail "Xvfb :$number did not start"
done

# A network in use has its gateway in the ARP table; make sure this one does before the
# instances look (an empty datagram to the discard port makes the kernel resolve it).
gateway_hex=$(awk '$2 == "00000000" && $8 == "00000000" { print $3; exit }' /proc/net/route)
[[ -n "$gateway_hex" ]] || fail "the container has no default route"
gateway=$(printf '%d.%d.%d.%d' "0x${gateway_hex:6:2}" "0x${gateway_hex:4:2}" "0x${gateway_hex:2:2}" "0x${gateway_hex:0:2}")
for ((i = 0; i < 50; i++)); do
  if awk -v gateway="$gateway" '$1 == gateway && $3 == "0x2" { found = 1 } END { exit !found }' /proc/net/arp; then
    break
  fi
  (printf '' >"/dev/udp/$gateway/9") 2>/dev/null || true
  sleep 0.1
done
echo "sync-smoke: gateway $gateway is in the ARP table"

DISPLAY=":$DISPLAY_A" dbus-run-session -- "$0" --instance a "$bin" "add:$SMOKE_WORK/invite" &
pids+=($!)
DISPLAY=":$DISPLAY_B" dbus-run-session -- "$0" --instance b "$bin" "join:$SMOKE_WORK/invite" &
pids+=($!)
log_a="$SMOKE_WORK/a/events.log"
log_b="$SMOKE_WORK/b/events.log"

wait_for "$log_a" "^ready$"
wait_for "$log_b" "^ready$"
wait_for "$log_a" "^networks [0-9]+ [1-9]"
wait_for "$log_b" "^networks [0-9]+ [1-9]"
wait_for "$log_a" "^invite$"
wait_for "$log_a" "^paired$"
wait_for "$log_b" "^paired$"
check_a=$(grep -m1 '^check ' "$log_a")
check_b=$(grep -m1 '^check ' "$log_b")
[[ "$check_a" == "$check_b" ]] || fail "the check codes differ: '$check_a' and '$check_b'"
echo "sync-smoke: paired with the same check code"

wait_for "$log_a" "^sync Running [1-9]"
wait_for "$log_b" "^sync Running [1-9]"
echo "sync-smoke: both instances are connected"

text="sync smoke $RANDOM"
printf '%s' "$text" | DISPLAY=":$DISPLAY_A" xclip -selection clipboard -i
wait_for "$log_a" "^recorded stored$"
wait_for "$log_b" "^received [1-9]"
wait_for "$log_b" "^wrote received$"
wait_for "$log_b" "^recorded own$"
pasted=$(DISPLAY=":$DISPLAY_B" xclip -selection clipboard -o)
[[ "$pasted" == "$text" ]] || fail "B's clipboard holds '$pasted', not the text copied on A"
echo "sync-smoke: the text copied on A arrived on B's clipboard and was not recorded again"
if grep -q "^recorded stored$" "$log_b"; then
  fail "B recorded the received item again"
fi
echo "sync-smoke: all passed"
